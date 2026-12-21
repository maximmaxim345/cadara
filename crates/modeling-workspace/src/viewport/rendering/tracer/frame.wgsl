// size.xy is the offset of the viewport, size.zw its extent in physical pixels.
// Pixel height in world space is -eye.w in an orthographic view or eye.w * distance.
struct Frame {
    size: vec4u,
    sequence: vec4u, // sequence index, sampling stride, path length, clip plane count
    mode: vec4u, // history (none, stationary, moving), adaptive, reference, still frame
    eye: vec4f,
    front: vec4f,
    right: vec4f, // half width of the image plane, horizontal lens shift
    up: vec4f, // half height, vertical lens shift
    ground: vec4f, // center of the base in the studio's directions, model diagonal or zero without a studio
    previous_eye: vec4f,
    previous_front: vec4f,
    previous_matrix: mat4x4f,
    planes: array<vec4f, 6>,
    // From the scene's directions to the studio's, whose floor lies below along its z.
    studio: mat4x4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;

// `w` of the scene in the studio's directions, and back.
fn to_studio(w: vec3f) -> vec3f {
    return (frame.studio * vec4f(w, 0.0)).xyz;
}

fn from_studio(w: vec3f) -> vec3f {
    return (transpose(frame.studio) * vec4f(w, 0.0)).xyz;
}

const FLOOR = 0xfffffffeu;
fn luminance(rgb: vec3f) -> f32 {
    return dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
}

fn toward_eye(eye: vec4f, front: vec3f, p: vec3f) -> vec3f {
    return select(-front, normalize(eye.xyz - p), eye.w > 0.0);
}

fn pixel_height(eye: vec4f, distance: f32) -> f32 {
    return max(1e-7, max(-eye.w, eye.w * distance));
}

// A truncated variance drifts downwards every frame. Keep a rounded half
// alongside an 8-bit octahedral reprojection normal. Shading uses the full normal.
fn pack_stats(normal: u32, variance: f32, distance: f32, body: u32) -> vec4u {
    let n = pack4x8unorm(vec4f(unpack2x16unorm(normal), 0.0, 0.0));
    let state = max(1u, n) | (pack2x16float(vec2f(0.0, min(variance, 65504.0))) & 0xffff0000u);
    let depth = (bitcast<u32>(distance) & 0xffffff00u) | (body & 255u);
    return vec4u(state, depth, 0u, 0u);
}

fn history_normal(bits: u32) -> u32 {
    return pack2x16unorm(unpack4x8unorm(bits).xy);
}

fn distance_of(bits: u32) -> f32 {
    return bitcast<f32>(bits & 0xffffff00u);
}

fn variance_of(bits: u32) -> f32 {
    return unpack2x16float(bits).y;
}

fn sample_pixel(cell: vec2u) -> vec2u {
    let stride = frame.sequence.y;
    let n = frame.sequence.x;
    let offset = vec2u(n % stride, (n / stride) % stride);
    return frame.size.xy + min(cell * stride + offset, frame.size.zw - 1u);
}
