struct CameraUniform {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct ColorUniform {
    color: vec4<f32>,
}

@group(1) @binding(0)
var<uniform> flat_color: ColorUniform;

struct StrokeUniform {
    // Logical pixels, the unit of stroke widths.
    viewport: vec2<f32>,
    // z -= x * (w - z) + y * w, a small shift toward the camera.
    depth_offset: vec2<f32>,
}

@group(0) @binding(1)
var<uniform> stroke: StrokeUniform;

struct Segment {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) width: f32,
}

@vertex
fn vs_stroke(@builtin(vertex_index) index: u32, segment: Segment) -> @builtin(position) vec4<f32> {
    let clip_a = camera.view_proj * vec4<f32>(segment.a, 1.0);
    let clip_b = camera.view_proj * vec4<f32>(segment.b, 1.0);
    let screen = (clip_b.xy / clip_b.w - clip_a.xy / clip_a.w) * stroke.viewport;
    var dir = vec2<f32>(1.0, 0.0);
    if (length(screen) > 1e-6) {
        dir = normalize(screen);
    }
    let normal = vec2<f32>(-dir.y, dir.x);

    // Two triangles: x picks the endpoint, y the side of the line.
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, -1.0),
    );
    let corner = corners[index];
    var clip = select(clip_a, clip_b, corner.x > 0.5);

    // Square caps extend each end by half the width so polylines join.
    let half = segment.width * 0.5;
    let offset_px = (normal * corner.y + dir * (corner.x * 2.0 - 1.0)) * half;
    clip.x += offset_px.x * 2.0 / stroke.viewport.x * clip.w;
    clip.y += offset_px.y * 2.0 / stroke.viewport.y * clip.w;
    clip.z -= stroke.depth_offset.x * (clip.w - clip.z) + stroke.depth_offset.y * clip.w;
    return clip;
}

@fragment
fn fs_stroke() -> @location(0) vec4<f32> {
    return flat_color.color;
}
