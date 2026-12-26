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
    // depth -= x * (1 - depth) + y, a small shift toward the camera.
    depth_offset: vec2<f32>,
}

@group(0) @binding(1)
var<uniform> stroke: StrokeUniform;

// Keeps points with `dot(plane.xyz, p) <= plane.w` for every plane, a zero normal keeps everything.
// Keep the length equal to `MAX_CLIP_PLANES` in `section.rs`.
struct SectionUniform {
    planes: array<vec4<f32>, 6>,
    // x is 1 while a plane cuts, y is 1 when it is the sketch plane.
    style: vec4<f32>,
    // The camera position with w 1, or the direction toward an orthographic camera with w 0.
    eye: vec4<f32>,
}

@group(0) @binding(2)
var<uniform> section: SectionUniform;

// How far off `plane` rounding may leave a point on it at `p`.
// Keep equal to `ClipPlane::slack` in `clip.rs`.
fn plane_slack(plane: vec4<f32>, p: vec3<f32>) -> f32 {
    return min(1e-4 + 1e-6 * (abs(plane.w) + dot(abs(plane.xyz), abs(p))), 5e-4);
}

// A stroke on a plane stays, those of what the plane removes are left out before they draw.
fn sectioned(world: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = section.planes[i];
        if dot(plane.xyz, world) - plane.w > plane_slack(plane, world) {
            return true;
        }
    }
    return false;
}

struct Segment {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) width: f32,
}

struct StrokeOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    // Logical pixels from the stroke's center line, signed by side.
    @location(1) across: f32,
    @location(2) @interpolate(flat) half_width: f32,
}

// Logical pixels the quad reaches past each side for the anti-aliased fringe.
const FRINGE: f32 = 1.0;

@vertex
fn vs_stroke(@builtin(vertex_index) index: u32, segment: Segment) -> StrokeOutput {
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
    let offset_px = normal * corner.y * (half + FRINGE) + dir * (corner.x * 2.0 - 1.0) * half;
    clip.x += offset_px.x * 2.0 / stroke.viewport.x * clip.w;
    clip.y += offset_px.y * 2.0 / stroke.viewport.y * clip.w;
    var out: StrokeOutput;
    out.clip_position = clip;
    out.world_position = select(segment.a, segment.b, corner.x > 0.5);
    out.across = corner.y * (half + FRINGE);
    out.half_width = half;
    return out;
}

// The share of the pixel the stroke covers across its width.
fn coverage(in: StrokeOutput) -> f32 {
    return clamp((in.half_width - abs(in.across)) / max(fwidth(in.across), 1e-4) + 0.5, 0.0, 1.0);
}

// Where a stroke at `depth` is tested, so faces meeting the stroked edge do not cover its outer half.
// Only the test moves: the near plane cuts strokes where they are, and this stops at it.
fn toward_camera(depth: f32) -> f32 {
    return max(depth - stroke.depth_offset.x * (1.0 - depth) - stroke.depth_offset.y, 0.0);
}

struct TestedStroke {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// The stroke's color at the pixel, faded over its edge.
fn painted(in: StrokeOutput) -> vec4<f32> {
    let covered = coverage(in);
    if sectioned(in.world_position) {
        discard;
    }
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * covered);
}

// Drawn over everything, whatever its depth.
@fragment
fn fs_stroke(in: StrokeOutput) -> @location(0) vec4<f32> {
    return painted(in);
}

@fragment
fn fs_stroke_tested(in: StrokeOutput) -> TestedStroke {
    return TestedStroke(painted(in), toward_camera(in.clip_position.z));
}

// Opacity of strokes drawn where the model hides them.
// Keep equal to `HIDDEN_ALPHA` in `overlay.wgsl`, the shaders are separate modules.
const HIDDEN_ALPHA: f32 = 0.45;

@fragment
fn fs_stroke_hidden(in: StrokeOutput) -> TestedStroke {
    let color = painted(in);
    return TestedStroke(vec4<f32>(color.rgb, color.a * HIDDEN_ALPHA), toward_camera(in.clip_position.z));
}
