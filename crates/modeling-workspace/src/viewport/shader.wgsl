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
    // The planes in clip space, which give a plane's depth at a pixel from the pixel alone.
    clip_planes: array<vec4<f32>, 6>,
    // The viewport in physical pixels: x, y, width and height.
    viewport: vec4<f32>,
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
    @builtin(position) @invariant clip_position: vec4<f32>,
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

struct FaceVertexOutput {
    @builtin(position) @invariant clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    // The body of the face, a whole number every vertex of a face shares.
    @location(1) @interpolate(flat, either) body: u32,
}

// `vs_main` with the body each face belongs to, which picks the hatch of its cap.
@vertex
fn vs_face(vertex: Vertex, @location(1) body: u32) -> FaceVertexOutput {
    var out: FaceVertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.world_position = vertex.pos;
    out.body = body;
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

// Where the ray from `world` toward the camera first leaves through a cut, which shows the inner side there.
struct CapHit {
    // `world` itself when the ray never leaves through one.
    point: vec3<f32>,
    plane: u32,
    // The ray enters what every plane keeps there, in front of `world`.
    entry: bool,
}

fn cap_hit(world: vec3<f32>) -> CapHit {
    var toward = section.eye.xyz;
    var nearest = 3.4e38;
    if section.eye.w > 0.5 {
        toward = section.eye.xyz - world;
        nearest = 1.0;
    }
    var hit = CapHit(world, 0u, false);
    // How far toward the camera the planes `world` lies beyond still remove the ray.
    var behind = 0.0;
    for (var i = 0u; i < 6u; i++) {
        let rate = dot(section.planes[i].xyz, toward);
        let gap = section.planes[i].w - dot(section.planes[i].xyz, world);
        if rate > 0.0 {
            let t = gap / rate;
            if t < nearest {
                nearest = t;
                hit = CapHit(world + t * toward, i, true);
            }
        } else if rate < 0.0 {
            behind = max(behind, gap / rate);
        } else if gap < 0.0 {
            behind = 3.4e38;
        }
    }
    hit.entry = hit.entry && nearest >= behind;
    return hit;
}

// The depth of `plane` at the framebuffer position `pixel`.
fn plane_depth(pixel: vec2<f32>, plane: u32) -> f32 {
    let at = (pixel - section.viewport.xy) / section.viewport.zw;
    let ndc = vec2<f32>(2.0 * at.x - 1.0, 1.0 - 2.0 * at.y);
    let p = section.clip_planes[plane];
    return -(p.x * ndc.x + p.y * ndc.y + p.w) / p.z;
}

// Bits of the depth of the nearest kept front face and its normal in 10 bits per axis, 1.0 where there is none.
@group(1) @binding(1)
var front_depth: texture_2d<u32>;

@fragment
fn fs_front_depth(in: VertexOutput) -> @location(0) vec2<u32> {
    let normal = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
    if sectioned(in.world_position) {
        discard;
    }
    let axes = vec3<u32>(round(normal * 511.5 + 511.5));
    return vec2<u32>(bitcast<u32>(in.clip_position.z), axes.x | (axes.y << 10u) | (axes.z << 20u));
}

// Bits of the depth of the nearest face behind where the pixel's ray enters what every plane keeps,
// and 1 when it is a back face, so the solid fills the cut there.
@group(1) @binding(2)
var behind_cut: texture_2d<u32>;

@fragment
fn fs_behind_cut(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec2<u32> {
    let cap = cap_hit(in.world_position);
    if !cap.entry {
        discard;
    }
    return vec2<u32>(bitcast<u32>(in.clip_position.z), select(1u, 0u, front));
}

struct FaceOutput {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

// Pixels of its depth slope a cap sits behind its plane, so strokes on the plane draw over it whole.
const CAP_DEPTH_SLOPES: f32 = 6.0;

// How much of the pixel at `px` the lines across `direction` every `period` pixels cover, with the index of the nearest line.
fn hatch(px: vec2<f32>, direction: vec2<f32>, period: f32, width: f32) -> vec2<f32> {
    let along = dot(px, direction) / period + 0.5;
    let distance = abs(fract(along) - 0.5) * period;
    return vec2<f32>(clamp(width * 0.5 + 0.5 - distance, 0.0, 1.0), floor(along));
}

// The ink at `px` in the hatching of `body` on the cap of `plane`, alternating angle by body, spacing every 2 and style every 8.
fn hatching(px: vec2<f32>, body: u32, plane: u32, width: f32) -> f32 {
    let direction = select(vec2<f32>(0.7071, 0.7071), vec2<f32>(0.7071, -0.7071), (body + plane) % 2u == 1u);
    let period = 8.0 * pow(1.34, f32((body / 2u + plane / 2u) % 4u));
    let style = (body / 8u) % 3u;
    if style == 1u {
        // Pairs of lines.
        let wide = period * 1.6;
        return max(hatch(px, direction, wide, width).x, hatch(px + 4.0 * direction, direction, wide, width).x);
    }
    let line = hatch(px, direction, period, width);
    if style == 2u && (i32(line.y) & 1) == 1 {
        // Every other line dashed.
        let dash = fract(dot(px, vec2<f32>(-direction.y, direction.x)) / 10.0) * 10.0;
        return line.x * clamp(min(dash, 6.0 - dash) + 0.5, 0.0, 1.0);
    }
    return line.x;
}

// A drafting cap: ink hatching on white.
fn cap_color(px: vec2<f32>, body: u32, plane: u32) -> vec4<f32> {
    let line = hatching(px, body, plane, 1.6);
    return vec4<f32>(mix(CAP_COLOR.rgb, CAP_INK.rgb, 0.8 * line), 1.0);
}

// The slab under a sketch: the caps' hatching, faint on the light slab.
fn slab_color(px: vec2<f32>, body: u32) -> vec4<f32> {
    let line = hatching(px, body, 0u, 1.0);
    return vec4<f32>(mix(SLAB_COLOR.rgb, SLAB_HATCH_COLOR.rgb, 0.35 * line), 1.0);
}

@fragment
fn fs_main(in: FaceVertexOutput, @builtin(front_facing) front: bool) -> FaceOutput {
    // Calculate the normal using dpdx and dpdy on the world position
    let dx = dpdx(in.world_position);
    let dy = dpdy(in.world_position);
    let normal = normalize(cross(dy, dx));
    var cap = CapHit(in.world_position, 0u, false);
    var slope = 0.0;
    var cap_depth = 0.0;
    var cap_slope = 0.0;
    if section.style.x > 0.0 {
        slope = fwidth(in.clip_position.z);
        cap = cap_hit(in.world_position);
        let cap_clip = camera.view_proj * vec4<f32>(cap.point, 1.0);
        // From the pixel rather than this fragment, so overlapping bodies' caps tie exactly and the first drawn wins.
        cap_depth = select(cap_clip.z / cap_clip.w, plane_depth(in.clip_position.xy, cap.plane), cap.entry);
        cap_slope = fwidth(cap_depth);
    }
    // A removed back face fills the cut in front of it when no other face lies between.
    let filling = !front && section.style.x > 0.0 && cap.entry
        && textureLoad(behind_cut, vec2<i32>(in.clip_position.xy), 0).y == 1u;
    if sectioned(in.world_position) && !filling {
        discard;
    }
    var out: FaceOutput;
    out.depth = in.clip_position.z;
    // Inner sides of the solid only show through the cut, drawn as its cap:
    // ink hatching for a section, faint hatching on a light slab under a sketch.
    if !front && section.style.x > 0.0 {
        // An inner side no kept face lies clearly in front of is seen through the cut, so its cap takes the plane's depth.
        let kept = textureLoad(front_depth, vec2<i32>(in.clip_position.xy), 0).xy;
        let hidden_at = bitcast<f32>(kept.x);
        let z = in.clip_position.z;
        // A kept face lying on this inner side, as where two bodies touch, hides it only when clearly in front.
        let axes = vec3<u32>(kept.y, kept.y >> 10u, kept.y >> 20u) & vec3<u32>(1023u);
        let touching = dot(vec3<f32>(axes) / 511.5 - 1.0, normal) > 0.98;
        if hidden_at > z - select(0.0, max(slope, 2.0 * LINE_DEPTH_OFFSET * z), touching) {
            // Ahead of the kept face behind it and the overlays biased onto it, so also short of the far plane.
            out.depth = min(cap_depth + CAP_DEPTH_SLOPES * cap_slope, hidden_at * (1.0 - 2.0 * LINE_DEPTH_OFFSET));
        }
        if section.style.y > 0.0 {
            out.color = slab_color(in.clip_position.xy, in.body);
        } else {
            out.color = cap_color(in.clip_position.xy, in.body, cap.plane);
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

// White caps with ink hatching, apart from the blue-gray faces.
const CAP_COLOR: vec4<f32> = vec4<f32>(0.985, 0.98, 0.97, 1.0);
const CAP_INK: vec4<f32> = vec4<f32>(0.10, 0.10, 0.12, 1.0);
const SLAB_COLOR: vec4<f32> = vec4<f32>(0.96, 0.95, 0.93, 1.0);
const SLAB_HATCH_COLOR: vec4<f32> = vec4<f32>(0.55, 0.53, 0.50, 1.0);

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
