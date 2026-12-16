@group(0) @binding(5) var acceleration: acceleration_structure;

fn intersect(origin: vec3f, direction: vec3f, t_min: f32, t_max: f32, any_hit: bool) -> Hit {
    var query: ray_query;
    let ray = RayDesc(select(1u, 5u, any_hit), 255u, t_min, t_max, origin, direction);
    rayQueryInitialize(&query, acceleration, ray);
    rayQueryProceed(&query);
    let result = rayQueryGetCommittedIntersection(&query);
    if result.kind == 1u {
        return Hit(result.t, result.instance_index, result.primitive_index, result.barycentrics);
    }
    return Hit(t_max, 0xffffffffu, 0u, vec2f(0.0));
}
