struct FaceVertexOutput {
    @builtin(position) @invariant clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    // The body of the face, a whole number every vertex of a face shares.
    @location(1) @interpolate(flat, either) body: u32,
    @location(2) normal: vec3<f32>,
}

// `vs_main` with the body each face belongs to, which picks the hatch of its cap, and its shading normal.
@vertex
fn vs_face(vertex: Vertex, @location(1) body: u32, @location(2) normal: u32) -> FaceVertexOutput {
    var out: FaceVertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.world_position = vertex.pos;
    out.body = body;
    out.normal = unpack_normal(normal);
    return out;
}

// The shading normal on the side of the face in view, the triangle's own normal `facet` where the vertices' normals vanish or face away.
fn surface_normal(in: FaceVertexOutput, front: bool, facet: vec3<f32>) -> vec3<f32> {
    return shading_normal(select(-in.normal, in.normal, front), facet);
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
        var gap = section.planes[i].w - dot(section.planes[i].xyz, world);
        if abs(gap) <= plane_slack(section.planes[i], world) {
            gap = 0.0;
        }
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

// Whether a face at `world` lies on the plane of `cap` with its body beyond, so it neither fills the cut nor bounds what is kept.
fn beyond_cap(cap: CapHit, world: vec3<f32>, outward: vec3<f32>) -> bool {
    let plane = section.planes[cap.plane];
    return abs(dot(plane.xyz, world) - plane.w) <= plane_slack(plane, world) && dot(plane.xyz, outward) < -0.5;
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
    if sectioned_face(in.world_position, normal) {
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
    let outward = outward_normal(in.world_position, front);
    let cap = cap_hit(in.world_position);
    if !cap.entry || beyond_cap(cap, in.world_position, outward) {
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

// Two texels per body in rows of `LOOKS_WIDTH`: the sRGB color with the metalness, then the
// roughness and whether the body has a material. Keep the width equal to `WIDTH` in `looks.rs`.
@group(1) @binding(3)
var looks: texture_2d<f32>;

const LOOKS_WIDTH: u32 = 2048u;

fn linear_color(encoded: vec3<f32>) -> vec3<f32> {
    return select(pow((encoded + 0.055) / 1.055, vec3<f32>(2.4)), encoded / 12.92, encoded <= vec3<f32>(0.04045));
}

fn encoded_color(color: vec3<f32>) -> vec3<f32> {
    let c = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
}

// A material under the light of the default look and a soft studio of a bright ceiling over a
// darker floor, which metals mirror. An approximation of what the ray traced view shows.
fn material_color(color: vec4<f32>, roughness: f32, n: vec3<f32>, world: vec3<f32>, diffuse: f32) -> vec3<f32> {
    let metalness = color.a;
    let base = linear_color(color.rgb);
    let toward = normalize(select(section.eye.xyz, section.eye.xyz - world, section.eye.w > 0.5));
    let facing = max(dot(n, toward), 0.0);
    let mirrored = reflect(-toward, n);
    // A rough face gathers the studio around its normal rather than around the mirrored ray.
    let up = dot(mix(mirrored, n, roughness), section.up.xyz);
    let studio = mix(0.45, 1.0, smoothstep(-0.8, 0.9, up)) * (0.55 + 0.45 * diffuse);
    let alpha = max(roughness * roughness, 0.03);
    let light = normalize(section.light.xyz);
    let half_cos = max(dot(n, normalize(light + toward)), 0.0);
    let spread = half_cos * half_cos * (alpha * alpha - 1.0) + 1.0;
    let gloss = min(0.08 * alpha * alpha / (spread * spread), 0.7) * max(dot(n, light), 0.0);
    // A rough face without metal mirrors less, else the white studio washes out a strong color.
    let f0 = mix(vec3<f32>(0.04 * (1.0 - roughness)), base, metalness);
    let fresnel = f0 + (1.0 - f0) * pow(max(1.0 - facing, 0.0), 5.0) * (1.0 - roughness) * 0.6;
    let lit = base * (1.0 - metalness) * pow(diffuse, 2.2) + fresnel * (studio + gloss);
    let shown = encoded_color(lit);
    // A near black body keeps enough light to tell its faces, its dark edges and its tints apart.
    // A material with a bright channel needs none, which would only pale it.
    let brightness = dot(shown, vec3<f32>(0.2126, 0.7152, 0.0722));
    let dark = 1.0 - smoothstep(0.2, 0.9, max(color.r, max(color.g, color.b)));
    return shown + dark * (sqrt(brightness * brightness + 0.06) - brightness);
}

@fragment
fn fs_main(in: FaceVertexOutput, @builtin(front_facing) front: bool) -> FaceOutput {
    return face_fragment(in, front);
}

fn face_fragment(in: FaceVertexOutput, front: bool) -> FaceOutput {
    let facet = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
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
    let outward = select(-facet, facet, front);
    let filling = !front && section.style.x > 0.0 && cap.entry && !beyond_cap(cap, in.world_position, outward)
        && textureLoad(behind_cut, vec2<i32>(in.clip_position.xy), 0).y == 1u;
    if sectioned_face(in.world_position, outward) && !filling {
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
        let touching = dot(vec3<f32>(axes) / 511.5 - 1.0, facet) > 0.98;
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

    // Blue-gray metal with a diffuse term from the light of the frame the scene is set in.
    let light = normalize(section.light.xyz);
    let normal = surface_normal(in, front, facet);
    let diffuse = 0.45 + 0.55 * max(dot(normal, light), 0.0);
    let base = vec3<f32>(0.72, 0.76, 0.88);

    out.color = vec4<f32>(base * diffuse, 1.0);
    let bodies = LOOKS_WIDTH / 2u;
    let texel = vec2<u32>(2u * (in.body % bodies), in.body / bodies);
    // A face outside every solid has no body and lies past the last row.
    if texel.y < textureDimensions(looks).y {
        let look = textureLoad(looks, texel + vec2<u32>(1u, 0u), 0);
        if look.g > 0.5 {
            let color = textureLoad(looks, texel, 0);
            out.color = vec4<f32>(material_color(color, look.r, normal, in.world_position, diffuse), 1.0);
        }
    }
    return out;
}

// The assembly around a part edited in place: the faces' shading faded toward the paper, cut by the section planes without caps.
@fragment
fn fs_backdrop(in: FaceVertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let facet = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
    if sectioned_face(in.world_position, select(-facet, facet, front)) {
        discard;
    }
    let light = normalize(section.light.xyz);
    let diffuse = 0.45 + 0.55 * max(dot(surface_normal(in, front, facet), light), 0.0);
    let shaded = vec3<f32>(0.72, 0.76, 0.88) * diffuse;
    return vec4<f32>(mix(shaded, BACKDROP_PAPER, BACKDROP_FADE), 1.0);
}

const BACKDROP_PAPER: vec3<f32> = vec3<f32>(0.95, 0.94, 0.92);
const BACKDROP_FADE: f32 = 0.6;

// White caps with ink hatching, apart from the blue-gray faces.
const CAP_COLOR: vec4<f32> = vec4<f32>(0.985, 0.98, 0.97, 1.0);
const CAP_INK: vec4<f32> = vec4<f32>(0.10, 0.10, 0.12, 1.0);
const SLAB_COLOR: vec4<f32> = vec4<f32>(0.96, 0.95, 0.93, 1.0);
const SLAB_HATCH_COLOR: vec4<f32> = vec4<f32>(0.55, 0.53, 0.50, 1.0);
