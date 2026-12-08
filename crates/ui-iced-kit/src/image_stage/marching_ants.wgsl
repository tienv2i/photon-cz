struct Uniforms {
    origin_size: vec4<f32>,
    orientation_phase: vec4<f32>,
    viewport_size: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) distance_px: f32,
};

fn stage_position(uv: vec2<f32>) -> vec2<f32> {
    let offset = (uv - vec2<f32>(0.5)) * u.origin_size.zw * vec2<f32>(u.orientation_phase.z, 1.0);
    let c = u.orientation_phase.x;
    let s = u.orientation_phase.y;
    return u.origin_size.xy + vec2<f32>(offset.x * c - offset.y * s, offset.x * s + offset.y * c);
}

@vertex
fn vertex(@builtin(vertex_index) i: u32, @location(0) start: vec2<f32>, @location(1) end: vec2<f32>) -> Vertex {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let shift = u.viewport_size.zw;
    let a = stage_position(start + shift);
    let b = stage_position(end + shift);
    let d = b - a;
    let len = length(d);
    let corner = corners[i];
    let perpendicular = vec2<f32>(-d.y, d.x) / max(len, 0.001);
    let point = mix(a, b, corner.x) + perpendicular * corner.y * 0.75;
    let ndc = point / u.viewport_size.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let offset = dot(start, u.origin_size.zw);
    return Vertex(vec4<f32>(ndc, 0.0, 1.0), offset + corner.x * len);
}

@fragment
fn fragment(in: Vertex) -> @location(0) vec4<f32> {
    let step = fract((in.distance_px - u.orientation_phase.w) / 10.0);
    let value = select(0.025, 1.0, step < 0.5);
    return vec4<f32>(value, value, value, 0.96);
}
