// Octahedral unit vectors. Zero is reserved for an undefined normal.
fn fold_oct(p: vec2f) -> vec2f {
    return (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
}

fn pack_normal(n: vec3f) -> u32 {
    let v = n.xy / max(dot(abs(n), vec3f(1.0)), 1e-20);
    return max(1u, pack2x16unorm(0.5 * select(v, fold_oct(v), n.z < 0.0) + 0.5));
}

fn unpack_normal(packed: u32) -> vec3f {
    let p = unpack2x16unorm(packed) * 2.0 - 1.0;
    let z = 1.0 - abs(p.x) - abs(p.y);
    return select(vec3f(0.0), normalize(vec3f(select(p, fold_oct(p), z < 0.0), z)), packed != 0u);
}

fn shading_normal(n: vec3f, facet: vec3f) -> vec3f {
    return select(facet, n * inverseSqrt(max(1e-12, dot(n,n))), dot(n, facet) > 1e-5);
}
