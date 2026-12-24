// Draws one side of the flight HUD's arcs: a thin, partly filled arc around the middle of the node.

import bevy_ui_render::ui_vertex_output::UiVertexOutput;

@group(1) @binding(0)
var<uniform> fill_color: vec4<f32>;
@group(1) @binding(1)
var<uniform> track_color: vec4<f32>;
// x: side (-1 = left, 1 = right), y: how full [0, 1], z: radius (px), w: thickness (px)
@group(1) @binding(2)
var<uniform> params: vec4<f32>;
// x: half of the arc's angle (radians) - it spans this far above and below the horizontal
@group(1) @binding(3)
var<uniform> extra: vec4<f32>;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let side = params.x;
    let fill = params.y;
    let radius = params.z;
    let half_thickness = params.w * 0.5;
    let half_span = extra.x;

    // Pixels from the node's middle, y pointing down
    let p = (in.uv - vec2<f32>(0.5)) * in.size;

    // The angle above the horizontal, on this arc's side
    let angle = atan2(-p.y, p.x * side);
    let clamped = clamp(angle, -half_span, half_span);

    // The closest point on the arc - outside its span this is an end, which rounds the ends off
    let nearest = vec2<f32>(cos(clamped) * side, -sin(clamped)) * radius;
    let coverage = clamp(half_thickness - distance(p, nearest) + 0.5, 0.0, 1.0);

    if coverage <= 0.0 {
        discard;
    }

    // Fills from the bottom up
    let fill_angle = -half_span + fill * 2.0 * half_span;
    var color = track_color;
    if fill > 0.0 && clamped <= fill_angle {
        color = fill_color;
    }

    return vec4<f32>(color.rgb, color.a * coverage);
}
