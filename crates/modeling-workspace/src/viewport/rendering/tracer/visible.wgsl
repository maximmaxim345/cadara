struct VisibleVertex {
    @builtin(position) @invariant clip_position: vec4f,
    @location(0) world_position: vec3f,
    @location(1) @interpolate(flat, either) body: u32,
    @location(2) normal: vec3f,
}

@vertex
fn vs_visible(vertex: Vertex, @location(1) body: u32, @location(2) normal: u32) -> VisibleVertex {
    let clip = camera.view_proj * vec4f(vertex.pos, 1.0);
    return VisibleVertex(clip, vertex.pos, body, unpack_normal(normal));
}

struct Visible {
    @location(0) point: vec4u,
    @location(1) normals: vec2u,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fs_visible(in: VisibleVertex, @builtin(front_facing) front: bool) -> Visible {
    let facet = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
    let face = face_fragment(FaceVertexOutput(in.clip_position, in.world_position, in.body), front);
    let position = bitcast<vec4u>(vec4f(in.world_position, 0.0));
    let point = vec4u(position.xyz, in.body);
    // Keep hatching in screen space. A cap has a color but no geometry to illuminate.
    if !front && section.style.x > 0.0 {
        return Visible(point, vec2u(0u, pack4x8unorm(face.color)), face.depth);
    }
    let n = shading_normal(select(-in.normal, in.normal, front), facet);
    return Visible(point, vec2u(pack_normal(facet), pack_normal(n)), face.depth);
}

// The mask resolves to the fraction of a pixel covered by opaque triangles.
// Lighting and overlay depth still sample the original pixel center.
@fragment
fn fs_coverage() -> @location(0) f32 { return 1.0; }
