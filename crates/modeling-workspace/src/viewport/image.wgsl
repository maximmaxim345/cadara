struct CameraUniform {
    view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var image: texture_2d<f32>;

@group(1) @binding(1)
var image_sampler: sampler;

struct ImageVertex {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) opacity: f32,
}

struct ImageOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) opacity: f32,
}

@vertex
fn vs_image(vertex: ImageVertex) -> ImageOutput {
    var out: ImageOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.uv = vertex.uv;
    out.opacity = vertex.opacity;
    return out;
}

@fragment
fn fs_image(in: ImageOutput) -> @location(0) vec4<f32> {
    let color = textureSample(image, image_sampler, in.uv);
    return vec4<f32>(color.rgb, color.a * in.opacity);
}
