# terrain_preview

Runs the planet terrain shaders from `cosmos_server/assets/cosmos/shaders/biosphere` on your GPU
and writes PNGs to `tools/terrain_preview/out/`. It compiles the shaders fresh each run, so
previews always show the current shader code. No game or server needed.

Run from this directory: `cargo run -- <command> [--key=value ...]`

## Commands

- `map`: the planet map alone, generated on the CPU by the game's `cosmos_planet_map` crate (no
  GPU needed): terrain with rivers and lakes, temperature, humidity, mountain belts and the grass
  biosphere's biomes, as equirectangular images with the poles at the top and bottom. Prints how
  long generation took and where to find a big river for `patch` or `slice`.
  - `--width=1600`: image width
Every GPU command first generates the planet's map, like the game does, and binds it the way the
game's workers do.

- `planet`: an equirectangular map plus three views of the planet's real rounded-cube shape,
  facing a face, an edge and a corner. The views are ray traced against the actual surface
  (`lp_radius == sea level + height`, with water at sea level), so silhouettes, edges and lighting
  match the game's geometry. It prints each view's silhouette radius divided by sea level: a
  sphere would give 1.0 everywhere, while a bare rounded cube gives 1.320, 1.552 and 1.473.
  - `--res=512`: samples per face side
  - `--width=2048`: map width
  - `--view-size=640`: size of each view
  - `--exaggerate=1`: terrain height scale in the views (1 = true scale, 0 = bare shape)
- `patch`: top-down close-up of one face, with hillshading and contour lines.
  - `--face=+y`: one of +x, -x, +y, -y, +z, -z
  - `--u=0`, `--v=0`: center, in face coordinates (-1 to 1)
  - `--span=2048`: width in blocks
  - `--res=1024`: pixels per side
  - `--contour=16`: blocks between contour lines (0 turns them off)
  - `--biomes=1`: colors land by the grass biosphere's biome instead of by height, and prints how
    far biomes run along rows of land before changing, and which changes are most common
  - `--patches=1`: like `--biomes=1`, but colors rare biome patches by kind, and prints how much
    of the land each kind covers
  - `--up=surface`: what counts as flat when shading. `surface` shades against the smooth
    rounded cube, so only terrain relief shows. `face` uses the planet face axis, which is "up"
    for gravity and players in-game. Near cube edges, the planet's curvature then shows as real
    slopes, with a lighting step where the face changes.

Map and close-up slopes are measured between true 3D surface positions, so they stay correct
near cube edges and corners.
- `slice`: cross-section through real voxel chunks, made with the game's two-pass pipeline.
  It shows air, water (the sea, lakes and rivers), tree trunks and leaves, the top block, dirt and stone, with faint lines at chunk borders. Each
  column follows a line straight out from the planet's center, and rows are measured the way the
  terrain is, so flat ground comes out flat even near cube edges.
  - `--face=+y`, `--u=0`, `--v=0`: where the slice is centered
  - `--width=512`: width in voxels
  - `--height=256`: height in voxels
  - `--scale=1`: LOD scale, a power of two
  - `--pixel=2`: image pixels per voxel
  - `--check=1`: compares a sample of voxels against the surface evaluated directly in each
    voxel's direction (catches lattice or interpolation bugs)

`planet` also prints where the highest point is, in a form you can pass to `patch` or `slice`.

- `top`: top-down view of real voxel chunks made with the game's pipeline: each pixel is the
  highest block in its column that isn't air (trunks, leaves, water or ground), brighter when
  higher. Shows trees, which the other views don't, and prints how many columns are topped by
  trunks and leaves.
  - `--face=+y`, `--u=0`, `--v=0`: the center
  - `--width=256`: width in voxels
  - `--scale=1`: LOD scale, a power of two (trees grow crowns at bigger scales so LODs catch them)
  - `--pixel=3`: image pixels per voxel

- `patch-check`: runs the game's `surface_patches.wesl`, which clients use to draw planets from
  afar as block columns, with buffers bound the way the client binds them. For random columns it
  evaluates the terrain directly and checks there is solid ground at each returned column height
  and air half a block above it.

## Options for every command

- `--biosphere=grass`: any file name in `biospheres/`
- `--chunks=256`: planet size in chunks (the game uses 128, 256 or 512)
- `--seed=1`: seed for both the planet terrain and the noise permutation table
- `--sea-level-percent=0.75`
- `--out=<dir>`
- `--species=N`: every grass biome with trees grows only species N (numbered as in `trees.wesl`),
  densely, to look at its shape with `slice` or `top`

## Keep in sync with the game

These values are copied from the game:

- `N_CHUNKS` and the surface lattice size, from `terrain_generation.rs`
- `GenerationParams`, from `terrain_generation.rs`
- how planet maps are packed for the GPU, from `cosmos_core/.../planet_map/gpu.rs` (`pack_map` in
  `gpu.rs` here; the tool always uses slot 0)
- the grass biosphere's biomes and their trees (`src/biomes.rs`), from `grass_biosphere.rs` and the biome files. How biomes are picked, and the elevation parameter, are shared with the game (`biome_rules.rs`)
- `TREE_ANCHOR_DIMS` (tree anchors stored after the surface lattices), from `terrain_generation.rs`
- the permutation table and gradient table, from `biosphere_generation.rs` and `terrain_generation.rs`
- the biosphere switch, from `shader_assembler.rs`
- `PATCH_NODES` and `MAX_PATCHES`, from `cosmos_client/src/structure/planet/surface/worker.rs`
