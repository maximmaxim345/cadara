@group(0) @binding(6) var points: texture_2d<u32>;
@group(0) @binding(7) var normals: texture_2d<u32>;
@group(0) @binding(8) var previous: texture_2d<f32>;
@group(0) @binding(9) var stats: texture_2d<u32>;
@group(0) @binding(10) var lighting: texture_storage_2d<rgba16float, write>;

fn hash(x: u32) -> u32 {
    let state = x * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn samples(seed: u32, index: u32, depth: u32) -> vec3f {
    // Randomly rotate a three dimensional low discrepancy sequence per pixel.
    // Later bounces also scramble the index, avoiding correlation between vertices.
    let key = hash(seed + depth * 81361u + select(0u, index * 2053u, depth > 0u));
    let offset = vec3u(key, hash(key), hash(key + 1u)) >> vec3u(8u);
    return fract(vec3f(offset) * (1.0 / 16777216.0) +
        f32(index & 65535u) * vec3f(0.81917251, 0.67104361, 0.54970048));
}

struct SurfacePoint {
    p: vec3f,
    normal: vec3f,
    facet: vec3f,
    material: u32,
}

fn next_surface(ray: Hit, origin: vec3f, direction: vec3f) -> SurfacePoint {
    let instance = instances[ray.instance];
    let triangle = triangles[instance.info.x + ray.primitive];
    let a = vertices[triangle.indices.x];
    let b = vertices[triangle.indices.y];
    let c = vertices[triangle.indices.z];
    let local = cross(b.position - a.position, c.position - a.position);
    let shading = (1.0 - ray.bary.x - ray.bary.y) * unpack_normal(a.normal) +
        ray.bary.x * unpack_normal(b.normal) + ray.bary.y * unpack_normal(c.normal);
    let facet = normalize(rotate(instance.rotation, local));
    let normal = shading_normal(rotate(instance.rotation, shading), facet);
    let side = select(1.0, -1.0, dot(direction, facet) > 0.0);
    let material = select(instance.info.y + triangle.body + 1u, 0u, triangle.body == 0xffffffffu);
    return SurfacePoint(origin + ray.t * direction, side * normal, side * facet, material);
}

// How far off `plane` rounding may leave a point on it at `p`.
// Keep equal to `ClipPlane::slack` in `clip.rs`.
fn plane_slack(plane: vec4f, p: vec3f) -> f32 {
    return min(1e-4 + 1e-6 * (abs(plane.w) + dot(abs(plane.xyz), abs(p))), 5e-4);
}

// A path starts inside the convex intersection of the section half spaces.
// Once it leaves that volume no triangle beyond the cut can block the light,
// nor one on the cut, whose body lies beyond.
fn clip_distance(origin: vec3f, direction: vec3f) -> f32 {
    var limit = 1e16;
    for (var i = 0u; i < frame.sequence.w; i++) {
        let plane = frame.planes[i];
        let rate = dot(direction, plane.xyz);
        if rate > 0.0 {
            limit = min(limit, (plane.w - plane_slack(plane, origin) - dot(origin, plane.xyz)) / rate);
        }
    }
    return limit;
}

// Estimate the fraction of the broad key and sky that a floor point cannot
// see. The floor may lie outside a section, so clip both ends of this ray,
// short of the faces on a plane, whose body may lie beyond.
fn shadow(p: vec3f, u: vec3f) -> f32 {
    let phi = 2.0 * PI * u.y;
    let key = basis(KEY) * azimuth(1.0 - u.x * (1.0 - KEY_COS), phi);
    let direction = from_studio(select(azimuth(sqrt(u.x), phi), key, u.z < 0.64));
    var near = 0.000002 * frame.ground.w;
    var far = 3.0 * frame.ground.w;
    for (var i = 0u; i < frame.sequence.w; i++) {
        let plane = frame.planes[i];
        let rate = dot(direction, plane.xyz);
        let gap = plane.w - dot(p, plane.xyz);
        let inside = gap - plane_slack(plane, p);
        if rate < 0.0 { near = max(near, inside / rate); }
        else if rate > 0.0 { far = min(far, inside / rate); }
        else if gap < 0.0 { return 0.0; }
    }
    if near >= far { return 0.0; }
    let blocker = intersect(p, direction, near, far, true);
    let radius = distance(to_studio(p).xy, frame.ground.xy) / frame.ground.w;
    return select(1.0 - smoothstep(0.9, 1.5, radius), 0.0, blocker.instance == 0xffffffffu);
}

// A metal face can also see the floor and the shadow under nearby parts.
// Towards the horizon the floor blends back into the lighting rig.
fn environment(p: vec3f, wi: vec3f, u: vec3f) -> vec3f {
    let toward = to_studio(wi);
    let light = studio(toward);
    if frame.ground.w <= 0.0 || toward.z >= -0.01 { return light; }
    let at = to_studio(p);
    let table = at + toward * ((frame.ground.z - at.z) / toward.z);
    let extent = distance(table.xy, frame.ground.xy) / frame.ground.w;
    if extent > 1.5 { return light; }
    let reflectance = vec3f(0.49, 0.50, 0.51) * (1.0 - 0.82 * shadow(from_studio(table), u));
    let amount = smoothstep(0.01, 0.45, -toward.z) * (1.0 - smoothstep(0.9, 1.5, extent));
    return mix(light, reflectance, amount);
}

// Resampled importance sampling at the first bounce. Evaluate four cheap
// lighting proposals but trace only the winner. The positive floor keeps
// paths through dark parts of the studio eligible for indirect illumination.
fn first_bounce(n: vec3f, wo: vec3f, material: Material, seed: u32) -> Bounce {
    let index = frame.sequence.x;
    let jitter = hash((seed ^ 0x94d049bbu) + index * 8219u);
    var chosen: Bounce;
    var total = 0.0;
    var selected = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let key = select(hash(seed + k), seed, k == 0u);
        let b = scatter(n, wo, material, samples(key, index, 0u));
        let score = 0.03 + luminance(b.weight * (0.12 + studio(to_studio(b.direction))));
        total += score;
        let random = f32(hash(jitter + k) >> 8u) * (1.0 / 16777216.0);
        if k == 0u || random * total < score {
            chosen = b;
            selected = score;
        }
    }
    chosen.weight *= total / (4.0 * selected);
    return chosen;
}

fn path(first: SurfacePoint, incoming: vec3f, seed: u32) -> vec3f {
    var surface = first;
    var wo = incoming;
    var throughput = vec3f(1.0);
    for (var depth = 0u; depth < frame.sequence.z; depth++) {
        let n = select(surface.facet, surface.normal, dot(surface.normal, wo) > 0.0);
        let material = materials[surface.material];
        var sample: Bounce;
        if depth == 0u && frame.mode.z == 0u {
            sample = first_bounce(n, wo, material, seed);
        } else {
            sample = scatter(n, wo, material, samples(seed, frame.sequence.x, depth));
        }
        let wi = sample.direction;
        throughput *= sample.weight;
        if dot(wi, surface.facet) <= 0.0 || all(throughput == vec3f(0.0)) {
            break;
        }
        let magnitude = abs(surface.p);
        let scale = max(max(magnitude.x, magnitude.y), magnitude.z);
        let bias = max(1e-6, 2e-6 * max(scale, 0.125 * distance(surface.p, frame.eye.xyz)));
        let origin = surface.p + bias * surface.facet;
        let limit = clip_distance(origin, wi);
        let last = depth + 1u == frame.sequence.z;
        var ray = Hit(limit, 0xffffffffu, 0u, vec2f(0.0));
        if limit > bias { ray = intersect(origin, wi, 0.25 * bias, limit, last); }
        if ray.instance == 0xffffffffu {
            return throughput * environment(origin, wi, samples(seed, frame.sequence.x, depth + 1u));
        }
        if last { break; }
        surface = next_surface(ray, origin, wi);
        wo = -wi;
    }
    return vec3f(0.0);
}

@compute @workgroup_size(8, 8, 1)
fn trace(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy * frame.sequence.y >= frame.size.zw) { return; }
    let pixel = sample_pixel(id.xy);
    let packed = textureLoad(normals, pixel, 0).xy;
    if packed.x == 0u {
        textureStore(lighting, id.xy, vec4f(0.0));
        return;
    }
    // A separate sequence lets reference images expose correlated error.
    let seed = hash(pixel.x + 65537u * pixel.y + select(0u, 88532792u, frame.mode.z != 0u));
    // Revisit even converged pixels periodically in case a rare reflection was missed.
    if frame.mode.y != 0u && frame.mode.x == 1u && frame.mode.w > 12u &&
       ((frame.sequence.x + seed) & 7u) != 0u {
        let history = textureLoad(previous, pixel, 0);
        let variance = variance_of(textureLoad(stats, pixel, 0).x);
        let tolerance = 0.006 * (0.25 + luminance(history.rgb));
        if history.a >= 12.0 && variance < tolerance * tolerance * history.a {
            textureStore(lighting, id.xy, vec4f(0.0, 0.0, 0.0, -1.0));
            return;
        }
    }
    let point = textureLoad(points, pixel, 0);
    let p = bitcast<vec3f>(point.xyz);
    if point.w == FLOOR {
        let occlusion = shadow(p, samples(seed, frame.sequence.x, 0u));
        textureStore(lighting, id.xy, vec4f(vec3f(occlusion), 1.0));
        return;
    }
    let wo = toward_eye(frame.eye, frame.front.xyz, p);
    let first = SurfacePoint(p, unpack_normal(packed.y), unpack_normal(packed.x), point.w + 1u);
    let rgb = path(first, wo, seed);
    textureStore(lighting, id.xy, vec4f(min(rgb, vec3f(65504.0)), 1.0));
}
