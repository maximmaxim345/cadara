@group(0) @binding(1) var normals: texture_2d<u32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var color: texture_2d<f32>;
@group(0) @binding(4) var coverage: texture_2d<f32>;

// Two of the variants of `surface::Layer`, the third is the model alone.
const WHOLE: u32 = 0u;
const GROUND: u32 = 1u;

struct Screen { @builtin(position) pos: vec4f, @location(0) @interpolate(flat, either) layer: u32 }

// A triangle over the view, whose first vertex tells the layer.
@vertex
fn vs_display(@builtin(vertex_index) vertex: u32) -> Screen {
    let i = vertex % 3u;
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4f(uv * 2.0 - 1.0, 0.0, 1.0), vertex / 3u);
}

fn screen_uv(pos: vec2f) -> vec2f {
    return (pos - vec2f(frame.size.xy)) / vec2f(frame.size.zw);
}

struct Ground { @location(0) point: vec4u, @location(1) normals: vec2u }

// A shadow catcher at the bottom of the model. It has a world point for
// lighting and reprojection but leaves the depth buffer completely untouched.
@fragment
fn fs_floor(@builtin(position) pos: vec4f) -> Ground {
    if frame.ground.w <= 0.0 { discard; }
    let ndc = screen_uv(pos.xy) * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    let offset = frame.right.xyz * (ndc.x - frame.right.w) + frame.up.xyz * (ndc.y - frame.up.w);
    let perspective = frame.eye.w > 0.0;
    let origin = to_studio(select(frame.eye.xyz + offset, frame.eye.xyz, perspective));
    let direction = to_studio(select(frame.front.xyz, frame.front.xyz + offset, perspective));
    if direction.z >= -1e-5 || origin.z <= frame.ground.z { discard; }
    let t = (frame.ground.z - origin.z) / direction.z;
    let p = vec3f(origin.xy + direction.xy * t, frame.ground.z);
    if distance(p.xy, frame.ground.xy) > 1.5 * frame.ground.w { discard; }
    let n = pack_normal(from_studio(vec3f(0.0, 0.0, 1.0)));
    return Ground(vec4u(bitcast<vec3u>(from_studio(p)), FLOOR), vec2u(n));
}

struct Display { @location(0) rgb: vec4f, @builtin(frag_depth) depth: f32 }
override srgb: bool = true;

fn backdrop(uv: vec2f) -> vec3f {
    let center = (uv - vec2f(0.45, 0.58)) * vec2f(1.05, 0.81);
    let wall = mix(vec3f(0.205, 0.195, 0.185), vec3f(0.80, 0.79, 0.77), smoothstep(0.27, 0.75, uv.y));
    return wall * (0.78 + 0.28 * exp(-4.2 * dot(center, center)));
}

fn surface_color(at: vec2i) -> vec3f {
    // A soft shoulder preserves the color of a bright metal reflection.
    let light = max(vec3f(0.0), textureLoad(color, at, 0).rgb) * 1.35;
    return light * (0.47 + 0.90 * light) / (0.52 + light * (0.70 + 0.90 * light));
}

fn studio_color(at: vec2i, uv: vec2f) -> vec3f {
    let floor = textureLoad(normals, at, 0).x != 0u;
    let shadow = select(0.0, textureLoad(color, at, 0).x, floor);
    return backdrop(uv) * (1.0 - shadow * vec3f(0.84, 0.82, 0.78));
}

// At a partially covered pixel use the nearest sample of the missing side.
// The center depth always wins for the current tool and selection.
fn opposite(at: vec2i, model: bool) -> vec2i {
    let lo = vec2i(frame.size.xy);
    let hi = lo + vec2i(frame.size.zw);
    let offsets = array<vec2i, 8>(
        vec2i(1,0), vec2i(-1,0), vec2i(0,1), vec2i(0,-1),
        vec2i(1,1), vec2i(-1,1), vec2i(1,-1), vec2i(-1,-1));
    for (var i = 0u; i < 8u; i++) {
        let q = at + offsets[i];
        if any(q < lo) || any(q >= hi) { continue; }
        if (textureLoad(depth, q, 0) < 1.0) != model { return q; }
    }
    return at;
}

// The studio behind the model, also where the model covers it.
fn ground_color(at: vec2i, uv: vec2f) -> vec3f {
    if textureLoad(depth, at, 0) == 1.0 { return studio_color(at, uv); }
    let beside = opposite(at, true);
    if all(beside == at) { return backdrop(uv); }
    return studio_color(beside, uv);
}

fn encoded(rgb: vec3f) -> vec3f {
    if srgb { return rgb; }
    return select(1.055 * pow(rgb, vec3f(1.0 / 2.4)) - 0.055, 12.92 * rgb, rgb < vec3f(0.0031308));
}

@fragment
fn fs_display(in: Screen) -> Display {
    let pos = in.pos;
    let at = vec2i(pos.xy);
    if in.layer == GROUND {
        if frame.ground.w <= 0.0 { discard; }
        return Display(vec4f(encoded(ground_color(at, screen_uv(pos.xy))), 1.0), 1.0);
    }
    let packed = textureLoad(normals, at, 0).xy;
    let z = textureLoad(depth, at, 0);
    if packed.x == 0u && packed.y != 0u { return Display(unpack4x8unorm(packed.y), z); }
    let model = z < 1.0;
    let studio = frame.ground.w > 0.0 && in.layer == WHOLE;
    let uv = screen_uv(pos.xy);
    let mask = textureLoad(coverage, at, 0).x;
    var alpha = 1.0;
    var rgb: vec3f;
    if frame.sequence.w == 0u && mask > 0.0 && mask < 1.0 {
        let other = opposite(at, model);
        if all(other == at) {
            if model { rgb = surface_color(at); }
            else if studio { rgb = studio_color(at, uv); }
            else { discard; }
        } else {
            rgb = surface_color(select(other, at, model));
            if studio { rgb = mix(studio_color(select(at, other, model), uv), rgb, mask); }
            else { alpha = mask; }
        }
    } else if model { rgb = surface_color(at); }
    else if studio { rgb = studio_color(at, uv); }
    else { discard; }
    return Display(vec4f(encoded(rgb), alpha), z);
}
