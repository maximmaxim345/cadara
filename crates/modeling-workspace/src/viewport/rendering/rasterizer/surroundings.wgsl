// The lines of the assembly around a part edited in place. After `shader.wgsl`.

struct Lines {
    color: vec4<f32>,
    // depth -= x * (1 - depth) + y, a small shift toward the camera.
    depth_offset: vec2<f32>,
    // How far in front of the part a line on its surface may be off, in the scene's units.
    slack: f32,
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

fn sectioned_line(world: vec3<f32>) -> bool {
    if section.style.x > 0.0 {
        for (var i = 0u; i < 6u; i++) {
            let plane = section.planes[i];
            if dot(plane.xyz, world) - plane.w > plane_slack(plane, world) {
                return true;
            }
        }
    }
    return false;
}

@fragment
fn fs_line(in: VertexOutput) -> @location(0) vec4<f32> {
    if sectioned_line(in.world_position) {
        discard;
    }
    return lines.color;
}

struct HiddenOutput {
    // The same in both passes, so each line covers the same pixels in them.
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) clip: vec4<f32>,
    // Counts the lines from 1.
    @location(2) @interpolate(flat) number: u32,
}

@vertex
fn vs_hidden(vertex: Vertex, @builtin(vertex_index) index: u32) -> HiddenOutput {
    let toward_eye = normalize(section.eye.xyz - vertex.pos * section.eye.w);
    let clip = camera.view_proj * vec4<f32>(vertex.pos + toward_eye * lines.slack, 1.0);
    return HiddenOutput(clip, vertex.pos, clip, index / 2u + 1u);
}

@group(1) @binding(1)
var part: texture_2d<f32>;

fn part_depth(pixel: vec2<i32>) -> f32 {
    return textureLoad(part, pixel, 0).x;
}

// The change of the part's depth to the next pixel along `axis`, on the side where the surface goes on.
fn part_slope(pixel: vec2<i32>, depth: f32, axis: vec2<i32>) -> f32 {
    let before = depth - part_depth(max(pixel - axis, vec2<i32>(0)));
    let after = part_depth(min(pixel + axis, vec2<i32>(textureDimensions(part)) - 1)) - depth;
    return select(after, before, abs(before) < abs(after));
}

// Claims the pixel for the line where the part does not hide it. A pixel holds the part's depth at
// its center, which a line crosses up to half a pixel away. On a tilted face that is far off, so this
// compares with the depth the face has at the line. Any shift that made up for it would pull hidden
// lines through.
@fragment
fn fs_claim(in: HiddenOutput) -> @location(0) u32 {
    let pixel = vec2<i32>(in.position.xy);
    let depth = part_depth(pixel);
    if depth < 1.0 {
        let slope = vec2<f32>(
            part_slope(pixel, depth, vec2<i32>(1, 0)),
            part_slope(pixel, depth, vec2<i32>(0, 1)),
        );
        let ndc = in.clip.xyz / in.clip.w;
        let at = section.viewport.xy + (vec2<f32>(ndc.x, -ndc.y) * 0.5 + 0.5) * section.viewport.zw;
        // Corners snap to a fraction of a pixel when they are drawn.
        let snap = 0.02 * (abs(slope.x) + abs(slope.y));
        if ndc.z > depth + dot(slope, at - in.position.xy) + snap {
            discard;
        }
    }
    if sectioned_line(in.world_position) {
        discard;
    }
    return in.number;
}

@group(1) @binding(1)
var claimed: texture_2d<u32>;

// Colors the pixels the line claimed last, so each pixel once.
@fragment
fn fs_hidden(in: HiddenOutput) -> @location(0) vec4<f32> {
    if textureLoad(claimed, vec2<i32>(in.position.xy), 0).x != in.number {
        discard;
    }
    return lines.color;
}
