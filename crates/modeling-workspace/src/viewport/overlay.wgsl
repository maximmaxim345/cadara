@vertex
fn vs_edge(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.clip_position.z *= 1.0 - LINE_DEPTH_OFFSET;
    out.world_position = vertex.pos;
    return out;
}

struct ColorUniform {
    color: vec4<f32>,
}

@group(1) @binding(0)
var<uniform> flat_color: ColorUniform;

// Flat-color fragment entry point shared by edge drawing and highlights,
// which leave the cut's caps alone.
@fragment
fn fs_flat(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) || (!front && section.style.x > 0.0) {
        discard;
    }
    return flat_color.color;
}

// Opacity of geometry drawn where the model hides it.
// Keep equal to `HIDDEN_ALPHA` in `stroke.wgsl`, the shaders are separate modules.
const HIDDEN_ALPHA: f32 = 0.45;

// `fs_flat` where the model hides it.
@fragment
fn fs_flat_hidden(in: VertexOutput) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) {
        discard;
    }
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * HIDDEN_ALPHA);
}

// Translucent preview volume, lit so its shape reads through the tint.
fn lit_ghost(world: vec3<f32>) -> vec4<f32> {
    let normal = normalize(cross(dpdy(world), dpdx(world)));
    let light = normalize(vec3<f32>(0.4, 0.8, 0.45));
    let diffuse = 0.6 + 0.4 * abs(dot(normal, light));
    return vec4<f32>(flat_color.color.rgb * diffuse, flat_color.color.a);
}

@fragment
fn fs_ghost(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = lit_ghost(in.world_position);
    if sectioned(in.world_position) {
        discard;
    }
    return color;
}

// `fs_ghost` where the model hides it.
@fragment
fn fs_ghost_hidden(in: VertexOutput) -> @location(0) vec4<f32> {
    let color = lit_ghost(in.world_position);
    if sectioned(in.world_position) {
        discard;
    }
    return vec4<f32>(color.rgb, color.a * HIDDEN_ALPHA);
}

struct ColorVertex {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) fade: vec3<f32>,
}

struct ColorOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_xy: vec2<f32>,
    @location(2) fade: vec3<f32>,
}

@vertex
fn vs_color(vertex: ColorVertex) -> ColorOutput {
    var out: ColorOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.color = vertex.color;
    out.world_xy = vertex.pos.xy;
    out.fade = vertex.fade;
    return out;
}

@vertex
fn vs_grid(vertex: ColorVertex) -> ColorOutput {
    var out: ColorOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.clip_position.z *= 1.0 + LINE_DEPTH_OFFSET;
    out.color = vertex.color;
    out.world_xy = vertex.pos.xy;
    out.fade = vertex.fade;
    return out;
}

@fragment
fn fs_color(in: ColorOutput) -> @location(0) vec4<f32> {
    var alpha = in.color.a;
    if in.fade.z > 0.0 {
        alpha *= 1.0 - smoothstep(0.3 * in.fade.z, in.fade.z, distance(in.world_xy, in.fade.xy));
    }
    return vec4<f32>(in.color.rgb, alpha);
}
