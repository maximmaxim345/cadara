// Nearest matching surface for a reprojected pixel. On camera motion only
// the previous frame is eligible. A different mesh, cut or finish starts over.
@group(0) @binding(1) var points: texture_2d<u32>;
@group(0) @binding(2) var normals: texture_2d<u32>;
@group(0) @binding(3) var lighting: texture_2d<f32>;
@group(0) @binding(4) var previous: texture_2d<f32>;
@group(0) @binding(5) var stats: texture_2d<u32>;
@group(0) @binding(6) var output: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var next_stats: texture_storage_2d<rg32uint, write>;
@group(0) @binding(8) var<storage, read> materials: array<Material>;

struct Material { base: vec4f, finish: vec4f }
struct History { color: vec3f, count: f32, variance: f32 }

fn read_history(pixel: vec2u, p: vec3f, n: vec3f, body: u32) -> History {
    let empty = History(vec3f(0.0), 0.0, 0.0);
    if frame.mode.x == 0u { return empty; }
    var at = pixel;
    if frame.mode.x == 2u {
        let clip = frame.previous_matrix * vec4f(p, 1.0);
        let uv = (clip.xy / clip.w) * vec2f(0.5, -0.5) + 0.5;
        if clip.w <= 0.0 || any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0)) {
            return empty;
        }
        at = frame.size.xy + vec2u(uv * vec2f(frame.size.zw));
    }
    let old = textureLoad(stats, at, 0).xy;
    let color = textureLoad(previous, at, 0);
    var count = color.w;
    if frame.mode.x == 2u {
        let projected = dot(frame.previous_front.xyz, p - frame.previous_eye.xyz);
        let pixel_size = pixel_height(frame.previous_eye, projected);
        if (old.y & 255u) != (body & 255u) || dot(n, unpack_normal(history_normal(old.x))) < 0.97 ||
           abs(distance_of(old.y) - projected) > 2.0 * pixel_size + abs(projected) * 0.00003 {
            return empty;
        }
        // A reflection moves across a face even when the same point stays in
        // view. Limit its history by the change of angle relative to the GGX
        // lobe width. A floor shadow is independent of the viewing direction.
        var limit = 5.0;
        if body != FLOOR {
            let previous_dir = toward_eye(frame.previous_eye, frame.previous_front.xyz, p);
            let current_dir = toward_eye(frame.eye, frame.front.xyz, p);
            let roughness = materials[body + 1u].finish.x;
            let width = max(0.018, roughness * roughness);
            limit /= 1.0 + 25.0 * distance(previous_dir, current_dir) / width;
        }
        count = min(count, limit);
    }
    if frame.mode.z != 0u {
        let residual = vec3f(unpack2x16float(old.x), unpack2x16float(old.y).x);
        return History(color.rgb + residual, count, 0.0);
    }
    return History(color.rgb, count, variance_of(old.x));
}

// Joint bilateral upsampling keeps small chamfers, separate bodies and
// silhouettes sharp even when there is less than one path per pixel.
fn reconstruct(local: vec2u, point: vec4u, n: vec3f, scale: f32) -> vec4f {
    let stride = frame.sequence.y;
    if stride == 1u { return textureLoad(lighting, local, 0); }
    var sum = vec4f(0.0);
    if point.w == FLOOR {
        // The entire floor is coplanar. Interpolate only among the four floor
        // samples around the pixel, skipping any covered by the model.
        let offset = sample_pixel(vec2u(0u)) - frame.size.xy;
        let grid = (vec2f(local) - vec2f(offset)) / f32(stride);
        for (var i = 0u; i < 4u; i++) {
            let cell = vec2u(vec2i(floor(grid)) + vec2i(vec2u(i & 1u, i >> 1u)));
            if any(cell * stride >= frame.size.zw) { continue; }
            if textureLoad(points, sample_pixel(cell), 0).w != FLOOR { continue; }
            let w = 1.0 - abs(vec2f(cell) - grid);
            sum += w.x * w.y * textureLoad(lighting, cell, 0);
        }
        return vec4f(sum.xyz / max(0.0001, sum.w), 1.0);
    }
    let p = bitcast<vec3f>(point.xyz);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = vec2u(vec2i(local / stride) + vec2i(x, y));
            if any(cell * stride >= frame.size.zw) { continue; }
            let at = sample_pixel(cell);
            let surface = textureLoad(points, at, 0);
            let packed = textureLoad(normals, at, 0).xy;
            if surface.w != point.w || packed.x == 0u { continue; }
            let other = unpack_normal(packed.y);
            let delta = bitcast<vec3f>(surface.xyz) - p;
            let gap = abs(dot(n, delta)) / scale;
            let offset = (vec2f(at) - vec2f(local + frame.size.xy)) / f32(stride);
            let weight = exp2(-2.0 * dot(offset, offset) - gap * gap - 48.0 * max(0.0, 1.0 - dot(n, other)));
            sum += weight * textureLoad(lighting, cell, 0);
        }
    }
    if sum.w > 0.0001 { return vec4f(sum.xyz / sum.w, 1.0); }
    // A subpixel face without a single compatible path still covers this
    // pixel. Give it a studio estimate until its own first full-size sample.
    let base = materials[point.w + 1u].base.rgb;
    return vec4f(base * (0.50 + 0.26 * to_studio(n).z), 1.0);
}

@compute @workgroup_size(8, 8, 1)
fn accumulate(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= frame.size.zw) { return; }
    let at = id.xy + frame.size.xy;
    let packed = textureLoad(normals, at, 0).xy;
    if packed.x == 0u {
        textureStore(output, at, vec4f(0.0));
        textureStore(next_stats, at, vec4u(0u));
        return;
    }
    let point = textureLoad(points, at, 0);
    let p = bitcast<vec3f>(point.xyz);
    let n = unpack_normal(packed.y);
    let depth = dot(p - frame.eye.xyz, frame.front.xyz);
    let old = read_history(at, p, n, point.w);
    let sample = reconstruct(id.xy, point, n, pixel_height(frame.eye, depth));
    var color = old.color;
    var count = old.count;
    var variance = old.variance;
    if sample.a > 0.0 {
        count += 1.0;
        let delta = luminance(sample.rgb - color);
        color += (sample.rgb - color) / count;
        variance += (delta * luminance(sample.rgb - color) - variance) / count;
    }
    let rounded = quantizeToF16(color);
    textureStore(output, at, vec4f(rounded, count));
    var state = pack_stats(packed.y, max(0.0, variance), depth, point.w);
    if frame.mode.z != 0u {
        // The unfiltered reference never reprojects. Use its spare history for
        // the rounding error so tiny updates still count after hundreds of rays.
        let error = vec4f(color - rounded, 0.0);
        state = vec4u(pack2x16float(error.xy), pack2x16float(error.zw), 0u, 0u);
    }
    textureStore(next_stats, at, state);
}
