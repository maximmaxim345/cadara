struct CameraUniform {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

// Keeps points with `dot(plane.xyz, p) <= plane.w` for every plane, a zero normal keeps everything.
// Keep the length equal to `MAX_CLIP_PLANES` in `section.rs`.
struct SectionUniform {
    planes: array<vec4<f32>, 6>,
    // x is 1 while a plane cuts, y is 1 when it is the sketch plane.
    style: vec4<f32>,
    // The camera position with w 1, or the direction toward an orthographic camera with w 0.
    eye: vec4<f32>,
    // The planes in clip space, which give a plane's depth at a pixel from the pixel alone.
    clip_planes: array<vec4<f32>, 6>,
    // The viewport in physical pixels: x, y, width and height.
    viewport: vec4<f32>,
    // Toward the light faces are shaded by, in the scene's coordinates.
    light: vec4<f32>,
    // Up from the floor of the frame the light is set in, in the scene's coordinates.
    up: vec4<f32>,
}

@group(0) @binding(1)
var<uniform> section: SectionUniform;

fn sectioned(world: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        if dot(section.planes[i].xyz, world) > section.planes[i].w {
            return true;
        }
    }
    return false;
}

struct VertexOutput {
    @builtin(position) @invariant clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
};

struct Vertex {
    @location(0) pos: vec3<f32>,
}

@vertex
fn vs_main(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;

    // Transform the vertex position to world space
    let world_pos = vertex.pos;

    // Transform the world position to clip space
    out.clip_position = camera.view_proj * vec4<f32>(world_pos, 1.0);

    // Pass the world position to the fragment shader
    out.world_position = world_pos;

    return out;
}

// Relative depth step, about the bias a constant of 2 gives on `Depth32Float`. The grid moves back
// by it and the caps of a cut stay ahead of kept faces by twice it.
const LINE_DEPTH_OFFSET: f32 = 2.384e-7;
