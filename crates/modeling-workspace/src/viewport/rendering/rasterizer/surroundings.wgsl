// The lines of the assembly around a part edited in place. After `shader.wgsl`.

struct Lines {
    color: vec4<f32>,
    // depth -= x * (1 - depth) + y, a small shift toward the camera.
    depth_offset: vec2<f32>,
}

@group(1) @binding(0)
var<uniform> lines: Lines;

@vertex
fn vs_line(vertex: Vertex) -> VertexOutput {
    var clip = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    // Moved here rather than per pixel, so hidden lines are dropped before they are shaded.
    if clip.w > 0.0 {
        let depth = clip.z / clip.w;
        clip.z = max(depth - lines.depth_offset.x * (1.0 - depth) - lines.depth_offset.y, min(depth, 0.0)) * clip.w;
    }
    return VertexOutput(clip, vertex.pos);
}

@fragment
fn fs_line(in: VertexOutput) -> @location(0) vec4<f32> {
    if section.style.x > 0.0 {
        for (var i = 0u; i < 6u; i++) {
            let plane = section.planes[i];
            if dot(plane.xyz, in.world_position) - plane.w > plane_slack(plane, in.world_position) {
                discard;
            }
        }
    }
    return lines.color;
}
