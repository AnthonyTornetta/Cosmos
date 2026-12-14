import package::cosmos::shaders::biosphere::default_generation::{
    default_generate_surface,
};

import package::cosmos::shaders::biosphere::generation_utils::{
    GenerationParams,
};

import package::cosmos::shaders::biosphere::surface_lattice::{
    SurfaceNode,
};

/// Evaluates this biosphere's terrain surface in the direction of `surface_point`,
/// a point on the planet's sea-level surface.
fn generate_surface(
    param: GenerationParams,
    surface_point: vec3<f32>
) -> SurfaceNode {
    return default_generate_surface(param, surface_point);
}
