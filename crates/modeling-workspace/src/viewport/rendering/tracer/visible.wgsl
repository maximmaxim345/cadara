struct Visible {
    @location(0) point: vec4u,
    @location(1) normals: vec2u,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_visible(in: FaceVertexOutput, @builtin(front_facing) front: bool) -> Visible {
    let slope = fwidth(in.clip_position.z);
    let facet = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
    let face = face_fragment(in, front);
    let position = bitcast<vec4u>(vec4f(in.world_position, 0.0));
    let point = vec4u(position.xyz, in.body);
    // Keep hatching in screen space. A cap has a color but no geometry to illuminate.
    if !front && section.style.x > 0.0 {
        return Visible(point, vec2u(0u, pack4x8unorm(face.color)), face.depth);
    }
    // A hidden side ties with the face in front along their edge, and paths from it would start inside the solid.
    let depth = select(face.depth + slope, face.depth, front);
    return Visible(point, vec2u(pack_normal(facet), pack_normal(surface_normal(in, front, facet))), depth);
}

// The mask resolves to the fraction of a pixel covered by opaque triangles.
// Lighting and overlay depth still sample the original pixel center.
@fragment
fn fs_coverage() -> @location(0) f32 { return 1.0; }
