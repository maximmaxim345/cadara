// A variance-guided à trous filter. The unfiltered estimate stays in history.
@group(0) @binding(1) var points: texture_2d<u32>;
@group(0) @binding(2) var stats: texture_2d<u32>;
@group(0) @binding(3) var input: texture_2d<f32>;
@group(0) @binding(4) var output: texture_storage_2d<rgba16float, write>;

fn denoise(local: vec2u, step: i32) {
    if any(local >= frame.size.zw) { return; }
    let at = frame.size.xy + local;
    let state = textureLoad(stats, at, 0).xy;
    if state.x == 0u { return; }
    let center = textureLoad(input, at, 0);
    let point = textureLoad(points, at, 0);
    let p = bitcast<vec3f>(point.xyz);
    let n = unpack_normal(history_normal(state.x));
    let depth = distance_of(state.y);
    let footprint = max(0.000001 * depth, pixel_height(frame.eye, depth));
    let variance = variance_of(state.x);
    let floor = point.w == FLOOR;
    let noise = sqrt(variance / max(1.0, center.w));
    let early = 1.0 - smoothstep(1.0, 8.0, center.w);
    // A pixel that has missed a bright reflection can have zero variance.
    // Keep the near taps and use both pixels' noise to preserve highlights.
    var strength = 1.0;
    if step >= 4 {
        let age = f32(frame.mode.w);
        let shadow = select(1.0 - smoothstep(4.0, 12.0, age), 1.0 - smoothstep(1.0, 5.0, age), step == 8);
        let face = select(0.0, 0.6 * (1.0 - smoothstep(1.0, 5.0, center.w)), step == 4);
        strength = select(face, shadow, floor);
    }
    if strength == 0.0 {
        textureStore(output, at, center);
        return;
    }
    var sum = center.rgb;
    var weights = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if x == 0 && y == 0 { continue; }
            let next = vec2u(vec2i(local) + step * vec2i(x,y));
            if any(next >= frame.size.zw) { continue; }
            let other = frame.size.xy + next;
            let neighbor = textureLoad(stats, other, 0).xy;
            let q = textureLoad(points, other, 0);
            if neighbor.x == 0u || point.w != q.w { continue; }
            let color = textureLoad(input, other, 0);
            let d = f32(abs(x) + abs(y));
            if floor {
                // A zero variance floor pixel may simply have missed the penumbra.
                let sigma = 0.045 + 2.0 * inverseSqrt(max(1.0, center.w));
                let weight = exp2(-0.65 * d - abs(center.x - color.x) / sigma);
                sum += weight * color.rgb;
                weights += weight;
                continue;
            }
            let delta = bitcast<vec3f>(q.xyz) - p;
            let normal_error = 1.0 - clamp(dot(unpack_normal(history_normal(neighbor.x)), n), 0.0, 1.0);
            let gap = abs(dot(delta, n)) / (footprint * (0.6 + 0.25 * f32(step)));
            let sigma = 0.01 + noise + sqrt(variance_of(neighbor.x) / max(color.a, 1.0));
            let range = select((1.0 - early) / sigma, 1.0 / (0.08 + 0.22 * luminance(center.rgb)), step >= 4);
            let diff = abs(luminance(center.rgb - color.rgb)) * range;
            let weight = exp2(-0.62 * d - 72.0 * normal_error - gap * gap - diff);
            sum += weight * color.rgb;
            weights += weight;
        }
    }
    textureStore(output, at, vec4f(mix(center.rgb, sum / weights, strength), center.a));
}

@compute @workgroup_size(8, 8, 1)
fn step_one(@builtin(global_invocation_id) id: vec3u) { denoise(id.xy, 1); }
@compute @workgroup_size(8, 8, 1)
fn step_two(@builtin(global_invocation_id) id: vec3u) { denoise(id.xy, 2); }
@compute @workgroup_size(8, 8, 1)
fn step_four(@builtin(global_invocation_id) id: vec3u) { denoise(id.xy, 4); }
@compute @workgroup_size(8, 8, 1)
fn step_eight(@builtin(global_invocation_id) id: vec3u) { denoise(id.xy, 8); }
