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

// How far off `plane` rounding may leave a point on it at `p`.
// Keep equal to `ClipPlane::slack` in `clip.rs`.
fn plane_slack(plane: vec4<f32>, p: vec3<f32>) -> f32 {
    return min(1e-4 + 1e-6 * (abs(plane.w) + dot(abs(plane.xyz), abs(p))), 5e-4);
}

// Whether a plane removes a face at `world`, `outward` being the way out of its body. One lying on a plane goes with
// its body, so of two bodies touching there only the kept one's shows.
fn sectioned_face(world: vec3<f32>, outward: vec3<f32>) -> bool {
    if section.style.x == 0.0 {
        return false;
    }
    for (var i = 0u; i < 6u; i++) {
        let plane = section.planes[i];
        let side = dot(plane.xyz, world) - plane.w;
        // Other faces end just short of the plane, where the outline around a kept body covers it.
        let kept_there = dot(plane.xyz, outward) > 0.5;
        if side > select(-1.0, 1.0, kept_there) * plane_slack(plane, world) {
            return true;
        }
    }
    return false;
}

// The way out of the body of a triangle, from its fragments' positions `world`.
fn outward_normal(world: vec3<f32>, front: bool) -> vec3<f32> {
    let facet = normalize(cross(dpdy(world), dpdx(world)));
    return select(-facet, facet, front);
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
