// Preorder, two words per box. The low corner carries the subtree size in words.
// The high corner carries 0 for a branch, instance + 1 in the top tree, or the
// number of triangle ids in the next word in a mesh tree.
@group(0) @binding(5) var<storage, read> bvh: array<vec4u>;

fn bvh_inverse(direction: vec3f) -> vec3f {
    // Keep an axis-parallel ray's reciprocal finite even on the edge of a slab.
    return select(vec3f(-1.0), vec3f(1.0), direction >= vec3f(0.0)) / max(abs(direction), vec3f(1e-20));
}

fn bvh_overlaps(low: vec4u, high: vec4u, origin: vec3f, inverse: vec3f, t_min: f32, t_max: f32) -> bool {
    let a = (bitcast<vec3f>(low.xyz) - origin) * inverse;
    let b = (bitcast<vec3f>(high.xyz) - origin) * inverse;
    let enter = min(a, b);
    let exit = max(a, b);
    return max(max(enter.x, enter.y), max(enter.z, t_min)) <= min(min(exit.x, exit.y), min(exit.z, t_max));
}

fn intersect(origin: vec3f, direction: vec3f, t_min: f32, t_max: f32, any_hit: bool) -> Hit {
    var hit = Hit(t_max, 0xffffffffu, 0u, vec2f(0.0));
    let inverse = bvh_inverse(direction);
    var top = 0u;
    let top_end = bvh[0].w;
    while top < top_end {
        let lower = bvh[top];
        let upper = bvh[top + 1u];
        if !bvh_overlaps(lower, upper, origin, inverse, t_min, hit.t) {
            top += lower.w;
            continue;
        }
        top += 2u;
        if upper.w == 0u { continue; }

        let id = upper.w - 1u;
        let instance = instances[id];
        let local = inverse_rotate(instance.rotation, origin - instance.translation.xyz);
        let dir = inverse_rotate(instance.rotation, direction);
        let inv = bvh_inverse(dir);

        // Project along the ray as in Woop, Benthin and Wald (2013).
        // Shear along its largest component so both shear factors stay within [-1, 1].
        let d = abs(dir);
        let k = select(select(1u, 2u, d.z > d.y), 0u, d.x > max(d.y, d.z));
        let u = (k + 1u) % 3u;
        let v = (k + 2u) % 3u;
        let shear = vec3f(dir[u], dir[v], 1.0) / dir[k];

        var node = instance.info.z;
        let end = node + bvh[node].w;
        while node < end {
            let low = bvh[node];
            let high = bvh[node + 1u];
            if !bvh_overlaps(low, high, local, inv, t_min, hit.t) {
                node += low.w;
                continue;
            }
            node += 2u;
            if high.w == 0u { continue; }
            let ids = bvh[node];
            node += 1u;
            for (var i = 0u; i < high.w; i++) {
                let primitive = ids[i];
                let indices = triangles[instance.info.x + primitive].indices;
                let a = vertices[indices.x].position - local;
                let b = vertices[indices.y].position - local;
                let c = vertices[indices.z].position - local;
                let z = vec3f(a[k], b[k], c[k]);
                let x = vec3f(a[u], b[u], c[u]) - shear.x * z;
                let y = vec3f(a[v], b[v], c[v]) - shear.y * z;
                // Project each endpoint identically in both triangles sharing
                // an edge. Round cancellation in fused edge products to zero
                // so even very thin triangles agree on the sign at the seam.
                let lhs = x.yzx * y.zxy;
                let rhs = x.zxy * y.yzx;
                let tolerance = 2.4e-7 * max(abs(lhs), abs(rhs));
                let edges = select(lhs - rhs, vec3f(0.0), abs(lhs - rhs) <= tolerance);
                if any(edges < vec3f(0.0)) && any(edges > vec3f(0.0)) { continue; }
                let det = dot(edges, vec3f(1.0));
                if abs(det) < 1e-30 { continue; }
                let t = dot(z, edges) * shear.z / det;
                if t >= t_min && t < hit.t {
                    hit = Hit(t, id, primitive, edges.yz / det);
                    if any_hit { return hit; }
                }
            }
        }
    }
    return hit;
}
