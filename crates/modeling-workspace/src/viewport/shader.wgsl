struct CameraUniform {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

// Keeps points with `dot(plane.xyz, p) <= plane.w` for every plane, a zero normal keeps everything.
// Keep the length equal to `MAX_CLIP_PLANES` in `section.rs`.
struct SectionUniform {
    planes: array<vec4<f32>, 6>,
    // x is 1 while a plane cuts, y is 1 when it is the sketch plane.
    style: vec4<f32>,
}

@group(0) @binding(1)
var<uniform> section: SectionUniform;

fn sectioned(world: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        if dot(section.planes[i].xyz, world) > section.planes[i].w {
            return true;
        }
    }
    return false;
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
};

struct Vertex {
    @location(0) pos: vec3<f32>,
}

@vertex
fn vs_main(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;

    // Transform the vertex position to world space
    let world_pos = vertex.pos;

    // Transform the world position to clip space
    out.clip_position = camera.view_proj * vec4<f32>(world_pos, 1.0);

    // Pass the world position to the fragment shader
    out.world_position = world_pos;

    return out;
}

// Relative depth offset for line pipelines, about the bias a constant of 2 gives on `Depth32Float`.
const LINE_DEPTH_OFFSET: f32 = 2.384e-7;

@vertex
fn vs_edge(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.clip_position.z *= 1.0 - LINE_DEPTH_OFFSET;
    out.world_position = vertex.pos;
    return out;
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Calculate the normal using dpdx and dpdy on the world position
    let dx = dpdx(in.world_position);
    let dy = dpdy(in.world_position);
    let normal = normalize(cross(dy, dx));
    if sectioned(in.world_position) {
        discard;
    }
    // Inner sides of the solid only show through the cut, drawn as its hatched cap.
    if !front && section.style.x > 0.0 {
        let stripe = fract((in.clip_position.x + in.clip_position.y) / 12.0) < 0.18;
        return select(CAP_COLOR, CAP_HATCH_COLOR, stripe);
    }

    // Blue-gray metal with a fixed-direction diffuse term, per the mockups.
    let light = normalize(vec3<f32>(0.4, 0.8, 0.45));
    let diffuse = 0.45 + 0.55 * max(dot(normal, light), 0.0);
    let base = vec3<f32>(0.72, 0.76, 0.88);

    return vec4<f32>(base * diffuse, 1.0);
}

struct ColorUniform {
    color: vec4<f32>,
}

@group(1) @binding(0)
var<uniform> flat_color: ColorUniform;

const CAP_COLOR: vec4<f32> = vec4<f32>(0.56, 0.60, 0.72, 1.0);
const CAP_HATCH_COLOR: vec4<f32> = vec4<f32>(0.36, 0.40, 0.52, 1.0);

// Flat-color fragment entry point shared by edge drawing and highlights.
@fragment
fn fs_flat(in: VertexOutput) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) {
        discard;
    }
    return flat_color.color;
}

// Opacity of geometry drawn where the model hides it.
// Keep equal to `HIDDEN_ALPHA` in `stroke.wgsl`, the shaders are separate modules.
const HIDDEN_ALPHA: f32 = 0.45;

// `fs_flat` where the model hides it.
@fragment
fn fs_flat_hidden(in: VertexOutput) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) {
        discard;
    }
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * HIDDEN_ALPHA);
}

// Translucent preview volume, lit so its shape reads through the tint.
fn lit_ghost(world: vec3<f32>) -> vec4<f32> {
    let normal = normalize(cross(dpdy(world), dpdx(world)));
    let light = normalize(vec3<f32>(0.4, 0.8, 0.45));
    let diffuse = 0.6 + 0.4 * abs(dot(normal, light));
    return vec4<f32>(flat_color.color.rgb * diffuse, flat_color.color.a);
}

@fragment
fn fs_ghost(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = lit_ghost(in.world_position);
    if sectioned(in.world_position) {
        discard;
    }
    return color;
}

// `fs_ghost` where the model hides it.
@fragment
fn fs_ghost_hidden(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = lit_ghost(in.world_position);
    if sectioned(in.world_position) {
        discard;
    }
    return vec4<f32>(color.rgb, color.a * HIDDEN_ALPHA);
}

struct ColorVertex {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) fade: vec3<f32>,
}

struct ColorOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_xy: vec2<f32>,
    @location(2) fade: vec3<f32>,
}

@vertex
fn vs_color(vertex: ColorVertex) -> ColorOutput {
    var out: ColorOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.color = vertex.color;
    out.world_xy = vertex.pos.xy;
    out.fade = vertex.fade;
    return out;
}

@vertex
fn vs_grid(vertex: ColorVertex) -> ColorOutput {
    var out: ColorOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.clip_position.z *= 1.0 + LINE_DEPTH_OFFSET;
    out.color = vertex.color;
    out.world_xy = vertex.pos.xy;
    out.fade = vertex.fade;
    return out;
}

@fragment
fn fs_color(in: ColorOutput) -> @location(0) vec4<f32> {
    var alpha = in.color.a;
    if in.fade.z > 0.0 {
        alpha *= 1.0 - smoothstep(0.3 * in.fade.z, in.fade.z, distance(in.world_xy, in.fade.xy));
    }
    return vec4<f32>(in.color.rgb, alpha);
}
