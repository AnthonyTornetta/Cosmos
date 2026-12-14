//! Runs the compiled shaders with wgpu, binding buffers the same way `bevy_app_compute` does.

use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::{
    planet_map::PlanetMapData,
    shaders::CompiledShaders,
};

/// Packs the map like `planet_map/gpu.rs` does (`GpuMapTexel`, `GpuRiverSegment`), for slot 0.
fn pack_map(map: &PlanetMapData) -> (Vec<[u32; 5]>, Vec<[f32; 4]>) {
    let texels = map
        .texels
        .iter()
        .map(|t| {
            [
                t.height.to_bits(),
                t.water.to_bits(),
                t.temperature as u32 | (t.humidity as u32) << 8 | (t.mountain as u32) << 16 | (t.flags as u32) << 24,
                t.rivers[0],
                t.rivers[1],
            ]
        })
        .collect();
    let mut rivers: Vec<[f32; 4]> = map
        .rivers
        .iter()
        .flat_map(|r| {
            [
                [r.start[0], r.start[1], r.start[2], r.start_level],
                [r.end[0], r.end[1], r.end[2], r.end_level],
                [r.width, r.depth, f32::from_bits(r.downstream), f32::from_bits(r.upstream)],
            ]
        })
        .collect();
    if rivers.is_empty() {
        rivers.push([0.0; 4]);
    }
    (texels, rivers)
}

/// Must match `N_CHUNKS` in `cosmos_core/src/structure/planet/generation/terrain_generation.rs`.
const N_CHUNKS: usize = 32;
const VOXELS_PER_CHUNK: usize = 32 * 32 * 32;
const DIMS: usize = VOXELS_PER_CHUNK * N_CHUNKS;
/// Must match `SURFACE_LATTICE_DIMS` in `terrain_generation.rs`.
const SURFACE_LATTICE_DIMS: usize = 72 * 72 * 6 * N_CHUNKS;
/// Must match `TREE_ANCHOR_DIMS` in `terrain_generation.rs`: tree anchors, stored after the lattices.
const TREE_ANCHOR_DIMS: usize = 42 * 42 * 6 * N_CHUNKS;
const WORKGROUP_SIZE: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
/// Mirrors `GenerationParams` in `terrain_generation.rs`.
pub struct GenerationParams {
    pub chunk_coords: [f32; 4],
    pub terrain_seed: [u32; 4],
    pub sea_level: [f32; 4],
    pub scale: [f32; 4],
    pub biosphere_id: [u32; 4],
    /// x: first map texel, y: texels per face side, z: first river segment.
    pub map: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
pub struct TerrainData {
    pub depth: i32,
    pub data: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default, Debug)]
/// Mirrors `SurfaceNode` in `surface_lattice.wesl`.
pub struct SurfaceNode {
    pub surface_radius: f32,
    pub temperature: f32,
    pub humidity: f32,
    pub elevation: f32,
    pub water_radius: f32,
    pub trees: f32,
    pub rare_patch: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PreviewParams {
    generation: GenerationParams,
    region: [f32; 4],
    target: [u32; 4],
}

/// Same as `generate_perm_table` in `biosphere_generation.rs`.
fn permutation_table(seed: u64) -> Vec<u32> {
    const N: usize = 2048;
    let mut perm = [0i64; N];
    let mut source: Vec<i64> = (0..N as i64).collect();
    let mut state = seed;
    for i in (0..N).rev() {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut random = state;
        random = (random ^ (random >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        random = (random ^ (random >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        random ^= random >> 31;
        let r = (random % (i as u64 + 1)) as usize;
        perm[i] = source[r];
        source[r] = source[i];
    }
    perm.iter().map(|&x| x as u32).collect()
}

/// Same as `GRAD_TABLE` in `terrain_generation.rs`, padded to 16 bytes per entry like a uniform array.
const GRAD_TABLE: [[f32; 4]; 24] = [
    [-11.0, 4.0, 4.0, 0.0],
    [-4.0, 11.0, 4.0, 0.0],
    [-4.0, 4.0, 11.0, 0.0],
    [11.0, 4.0, 4.0, 0.0],
    [4.0, 11.0, 4.0, 0.0],
    [4.0, 4.0, 11.0, 0.0],
    [-11.0, -4.0, 4.0, 0.0],
    [-4.0, -11.0, 4.0, 0.0],
    [-4.0, -4.0, 11.0, 0.0],
    [11.0, -4.0, 4.0, 0.0],
    [4.0, -11.0, 4.0, 0.0],
    [4.0, -4.0, 11.0, 0.0],
    [-11.0, 4.0, -4.0, 0.0],
    [-4.0, 11.0, -4.0, 0.0],
    [-4.0, 4.0, -11.0, 0.0],
    [11.0, 4.0, -4.0, 0.0],
    [4.0, 11.0, -4.0, 0.0],
    [4.0, 4.0, -11.0, 0.0],
    [-11.0, -4.0, -4.0, 0.0],
    [-4.0, -11.0, -4.0, 0.0],
    [-4.0, -4.0, -11.0, 0.0],
    [11.0, -4.0, -4.0, 0.0],
    [4.0, -11.0, -4.0, 0.0],
    [4.0, -4.0, -11.0, 0.0],
];

/// Must match `PATCH_NODES` / `MAX_PATCHES` in `surface_patches.wesl`.
pub const PATCH_NODES: usize = 34;
pub const MAX_PATCHES: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
/// Mirrors `PatchParams` in `surface_patches.wesl`.
pub struct PatchParams {
    pub generation: GenerationParams,
    /// xy: planet-local block coordinates of column (0, 0) along the face's other axes; z: column spacing in blocks.
    pub region: [f32; 4],
    pub face: [u32; 4],
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub adapter_name: String,

    permutation_table: wgpu::Buffer,
    grad_table: wgpu::Buffer,

    game_passes: Vec<(wgpu::ComputePipeline, wgpu::BindGroup, u32)>,
    game_params: wgpu::Buffer,
    game_chunk_count: wgpu::Buffer,
    game_values: wgpu::Buffer,

    preview_pipeline: wgpu::ComputePipeline,
    preview_layout: wgpu::BindGroupLayout,

    patch_pipeline: wgpu::ComputePipeline,
    patch_bind_group: wgpu::BindGroup,
    patch_params: wgpu::Buffer,
    patch_count: wgpu::Buffer,
    patch_nodes: wgpu::Buffer,

    map_texels: wgpu::Buffer,
    map_rivers: wgpu::Buffer,
}

impl Gpu {
    pub fn new(shaders: &CompiledShaders, seed: u64, map: &PlanetMapData) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("No GPU adapter found");
        let adapter_name = adapter.get_info().name;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).expect("Failed to create GPU device");
        device.on_uncaptured_error(std::sync::Arc::new(|e| panic!("wgpu error: {e}")));

        let uniform = |contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let storage = |size: usize, extra: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | extra,
                mapped_at_creation: false,
            })
        };

        let permutation_table = uniform(bytemuck::cast_slice(&permutation_table(seed)));
        let grad_table = uniform(bytemuck::cast_slice(&GRAD_TABLE));
        let game_params = uniform(&vec![0u8; size_of::<GenerationParams>() * N_CHUNKS]);
        let game_chunk_count = uniform(&[0u8; 16]);
        let game_values = storage(DIMS * size_of::<TerrainData>(), wgpu::BufferUsages::COPY_SRC);
        let columns = storage(
            (SURFACE_LATTICE_DIMS + TREE_ANCHOR_DIMS) * size_of::<SurfaceNode>(),
            wgpu::BufferUsages::empty(),
        );
        let (texels, rivers) = pack_map(map);
        let map_storage = |contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let map_texels = map_storage(bytemuck::cast_slice(&texels));
        let map_rivers = map_storage(bytemuck::cast_slice(&rivers));

        let game_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("game"),
            source: wgpu::ShaderSource::Wgsl(shaders.game.as_str().into()),
        });
        // Like bevy_app_compute: each buffer's binding is its index here, checked against the layout
        // wgpu derives from each entry point.
        let bindings = [
            &permutation_table,
            &game_params,
            &game_chunk_count,
            &game_values,
            &grad_table,
            &columns,
            &map_texels,
            &map_rivers,
        ];
        let entries: Vec<_> = bindings
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let game_passes = [
            ("generate_surface_lattice", (SURFACE_LATTICE_DIMS + TREE_ANCHOR_DIMS) / WORKGROUP_SIZE),
            ("main", DIMS / WORKGROUP_SIZE),
        ]
        .into_iter()
        .map(|(entry, groups)| {
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &game_module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            (pipeline, bind_group, groups as u32)
        })
        .collect();

        let preview_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("preview"),
            source: wgpu::ShaderSource::Wgsl(shaders.preview.as_str().into()),
        });
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let preview_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("preview"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(4, wgpu::BufferBindingType::Uniform),
                entry(6, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(7, wgpu::BufferBindingType::Storage { read_only: true }),
                entry(8, wgpu::BufferBindingType::Storage { read_only: false }),
                entry(9, wgpu::BufferBindingType::Uniform),
            ],
        });
        let preview_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("preview"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("preview"),
                bind_group_layouts: &[Some(&preview_layout)],
                immediate_size: 0,
            })),
            module: &preview_module,
            entry_point: Some("preview_surface"),
            compilation_options: Default::default(),
            cache: None,
        });

        // The game's surface patch shader, bound like `SurfacePatchWorker` binds it.
        let patch_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("patches"),
            source: wgpu::ShaderSource::Wgsl(shaders.patches.as_str().into()),
        });
        let patch_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("patches"),
            layout: None,
            module: &patch_module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let patch_params = uniform(&vec![0u8; size_of::<PatchParams>() * MAX_PATCHES]);
        let patch_count = uniform(&[0u8; 16]);
        let patch_nodes = storage(
            PATCH_NODES * PATCH_NODES * MAX_PATCHES * size_of::<SurfaceNode>(),
            wgpu::BufferUsages::COPY_SRC,
        );
        let patch_columns = storage(size_of::<SurfaceNode>(), wgpu::BufferUsages::empty());
        let patch_bindings = [
            &permutation_table,
            &patch_params,
            &patch_count,
            &patch_nodes,
            &grad_table,
            &patch_columns,
            &map_texels,
            &map_rivers,
        ];
        let patch_entries: Vec<_> = patch_bindings
            .iter()
            .enumerate()
            .map(|(i, b)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let patch_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("patches"),
            layout: &patch_pipeline.get_bind_group_layout(0),
            entries: &patch_entries,
        });

        Self {
            patch_pipeline,
            patch_bind_group,
            patch_params,
            patch_count,
            patch_nodes,
            device,
            queue,
            adapter_name,
            permutation_table,
            grad_table,
            game_passes,
            game_params,
            game_chunk_count,
            game_values,
            preview_pipeline,
            preview_layout,
            map_texels,
            map_rivers,
        }
    }

    fn read_back<T: Pod>(&self, buffer: &wgpu::Buffer, size: usize) -> Vec<T> {
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &readback, 0, Some(size as u64));
        self.queue.submit([encoder.finish()]);
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("Failed to map buffer"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = bytemuck::cast_slice(&readback.slice(..).get_mapped_range().unwrap()).to_vec();
        readback.unmap();
        data
    }

    /// Evaluates the biosphere surface for a `res` x `res` grid of directions on one face.
    ///
    /// `corner` is the face coordinate of the grid's corner and `span` its size in face coordinates.
    pub fn preview_surface(&self, params: GenerationParams, face: u32, corner: [f32; 2], span: f32, res: u32) -> Vec<SurfaceNode> {
        let count = (res * res) as usize;
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview output"),
            size: (count * size_of::<SurfaceNode>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let preview_params = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("preview params"),
            contents: bytemuck::bytes_of(&PreviewParams {
                generation: params,
                region: [corner[0], corner[1], span, 0.0],
                target: [face, res, 0, 0],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview"),
            layout: &self.preview_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.permutation_table.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.grad_table.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.map_texels.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: self.map_rivers.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: output.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: preview_params.as_entire_binding(),
                },
            ],
        });

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.preview_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(count.div_ceil(WORKGROUP_SIZE) as u32, 1, 1);
        }
        self.queue.submit([encoder.finish()]);
        self.read_back(&output, count * size_of::<SurfaceNode>())
    }

    /// Generates voxel chunks with the game's two compute passes, 32 chunks per dispatch like the game.
    ///
    /// Returns the voxels of each chunk in order (`VOXELS_PER_CHUNK` each), and the time spent in the GPU passes.
    pub fn generate_chunks(&self, params: &[GenerationParams]) -> (Vec<TerrainData>, f64) {
        let mut out = Vec::with_capacity(params.len() * VOXELS_PER_CHUNK);
        let mut gpu_ms = 0.0;
        for batch in params.chunks(N_CHUNKS) {
            let mut padded = [GenerationParams::default(); N_CHUNKS];
            padded[..batch.len()].copy_from_slice(batch);
            self.queue.write_buffer(&self.game_params, 0, bytemuck::cast_slice(&padded));
            self.queue
                .write_buffer(&self.game_chunk_count, 0, bytemuck::cast_slice(&[batch.len() as u32, 0, 0, 0]));

            let mut encoder = self.device.create_command_encoder(&Default::default());
            for (pipeline, bind_group, groups) in &self.game_passes {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bind_group, &[]);
                pass.dispatch_workgroups(*groups, 1, 1);
            }
            // Flush the buffer writes first so the timing only covers the passes.
            self.queue.submit([]);
            self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let start = Instant::now();
            self.queue.submit([encoder.finish()]);
            self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            gpu_ms += start.elapsed().as_secs_f64() * 1000.0;

            let values: Vec<TerrainData> = self.read_back(&self.game_values, batch.len() * VOXELS_PER_CHUNK * size_of::<TerrainData>());
            out.extend(values);
        }
        (out, gpu_ms)
    }

    /// Runs the game's `surface_patches.wesl` on up to `MAX_PATCHES` patches.
    pub fn game_patches(&self, patches: &[PatchParams]) -> Vec<SurfaceNode> {
        assert!(patches.len() <= MAX_PATCHES);
        let mut padded = [PatchParams::default(); MAX_PATCHES];
        padded[..patches.len()].copy_from_slice(patches);
        self.queue.write_buffer(&self.patch_params, 0, bytemuck::cast_slice(&padded));
        self.queue
            .write_buffer(&self.patch_count, 0, bytemuck::cast_slice(&[patches.len() as u32, 0, 0, 0]));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.patch_pipeline);
            pass.set_bind_group(0, &self.patch_bind_group, &[]);
            pass.dispatch_workgroups((PATCH_NODES * PATCH_NODES * MAX_PATCHES).div_ceil(WORKGROUP_SIZE) as u32, 1, 1);
        }
        self.queue.submit([encoder.finish()]);
        self.read_back(
            &self.patch_nodes,
            patches.len() * PATCH_NODES * PATCH_NODES * size_of::<SurfaceNode>(),
        )
    }
}
