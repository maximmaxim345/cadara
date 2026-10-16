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
    // The camera position with w 1, or the direction toward an orthographic camera with w 0.
    eye: vec4<f32>,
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

// Screen directions the hatching of each plane's cap runs across, so caps that meet differ.
const HATCH_DIRECTIONS: array<vec2<f32>, 6> = array<vec2<f32>, 6>(
    vec2<f32>(0.7071, 0.7071),
    vec2<f32>(0.7071, -0.7071),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(0.9239, 0.3827),
    vec2<f32>(0.3827, -0.9239),
);

// The plane whose cut shows the inner side at `world`: the first one the ray toward the camera leaves through.
fn cap_plane(world: vec3<f32>) -> u32 {
    var toward = section.eye.xyz;
    if section.eye.w > 0.5 {
        toward = section.eye.xyz - world;
    }
    var nearest = 3.4e38;
    var plane = 0u;
    for (var i = 0u; i < 6u; i++) {
        let rate = dot(section.planes[i].xyz, toward);
        if rate > 0.0 {
            let t = (section.planes[i].w - dot(section.planes[i].xyz, world)) / rate;
            if t < nearest {
                nearest = t;
                plane = i;
            }
        }
    }
    return plane;
}

struct FaceOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// Caps sit nearer than the inner sides they are drawn on by this plus two pixels
// of their depth slope, so edges and the grid along those sides stay behind the cap.
const CAP_DEPTH_OFFSET: f32 = 8.0 * LINE_DEPTH_OFFSET;

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front: bool) -> FaceOutput {
    // Calculate the normal using dpdx and dpdy on the world position
    let dx = dpdx(in.world_position);
    let dy = dpdy(in.world_position);
    let normal = normalize(cross(dy, dx));
    let slope = fwidth(in.clip_position.z);
    if sectioned(in.world_position) {
        discard;
    }
    var out: FaceOutput;
    out.depth = in.clip_position.z;
    // Inner sides of the solid only show through the cut, drawn as its cap:
    // hatched for a section, a plain light slab under a sketch.
    if !front && section.style.x > 0.0 {
        out.depth = in.clip_position.z * (1.0 - CAP_DEPTH_OFFSET) - 2.0 * slope;
        if section.style.y > 0.0 {
            out.color = SLAB_COLOR;
        } else {
            let along = dot(in.clip_position.xy, HATCH_DIRECTIONS[cap_plane(in.world_position)]);
            let stripe = fract(along / 7.0) < 0.14;
            out.color = select(CAP_COLOR, CAP_HATCH_COLOR, stripe);
        }
        return out;
    }

    // Blue-gray metal with a fixed-direction diffuse term, per the mockups.
    let light = normalize(vec3<f32>(0.4, 0.8, 0.45));
    let diffuse = 0.45 + 0.55 * max(dot(normal, light), 0.0);
    let base = vec3<f32>(0.72, 0.76, 0.88);

    out.color = vec4<f32>(base * diffuse, 1.0);
    return out;
}

struct ColorUniform {
    color: vec4<f32>,
}

@group(1) @binding(0)
var<uniform> flat_color: ColorUniform;

// Warm paper caps with gray hatching, apart from the blue-gray faces.
const CAP_COLOR: vec4<f32> = vec4<f32>(0.93, 0.89, 0.80, 1.0);
const CAP_HATCH_COLOR: vec4<f32> = vec4<f32>(0.62, 0.58, 0.50, 1.0);
const SLAB_COLOR: vec4<f32> = vec4<f32>(0.96, 0.95, 0.93, 1.0);

// Flat-color fragment entry point shared by edge drawing and highlights,
// which leave the cut's caps alone.
@fragment
fn fs_flat(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) || (!front && section.style.x > 0.0) {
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
