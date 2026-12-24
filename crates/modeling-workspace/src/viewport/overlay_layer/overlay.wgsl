// A corner of the quad that draws a line one physical pixel wide.
struct LineCorner {
    clip_position: vec4<f32>,
    // Share of the way along the line.
    along: f32,
    // Pixels from the line, across it.
    offset: vec2<f32>,
    // The line in pixels of the view: its normal and its distance from the corner of the view.
    line: vec3<f32>,
}

fn view_pixel(clip: vec4<f32>) -> vec2<f32> {
    return (clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5) * section.viewport.zw;
}

fn line_corner(index: u32, start: vec3<f32>, end: vec3<f32>) -> LineCorner {
    var out: LineCorner;
    var a = camera.view_proj * vec4<f32>(start, 1.0);
    var b = camera.view_proj * vec4<f32>(end, 1.0);
    // Points before the near plane have no place on the screen.
    if a.z < 0.0 && b.z < 0.0 {
        out.clip_position = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    var ends = vec2<f32>(0.0, 1.0);
    if a.z < 0.0 {
        ends.x = a.z / (a.z - b.z);
    } else if b.z < 0.0 {
        ends.y = a.z / (a.z - b.z);
    }
    let first = mix(a, b, ends.x);
    let last = mix(a, b, ends.y);

    let place = view_pixel(first);
    let across = view_pixel(last) - place;
    var dir = vec2<f32>(1.0, 0.0);
    if length(across) > 1e-6 {
        dir = normalize(across);
    }
    let normal = vec2<f32>(-dir.y, dir.x);
    // A line along the pixels fills one row or column of them, the first when it lies between two.
    var shift = vec2<f32>(0.0);
    if abs(across.y) < 0.02 {
        shift.y = ceil(place.y - 0.01) - 0.5 - place.y;
    } else if abs(across.x) < 0.02 {
        shift.x = ceil(place.x - 0.01) - 0.5 - place.x;
    }

    // Two triangles: x picks the end, y the side of the line.
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, -1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, -1.0),
    );
    let corner = corners[index];
    out.offset = normal * corner.y + shift;
    out.along = mix(ends.x, ends.y, corner.x);
    out.line = vec3<f32>(normal, dot(normal, place + shift));
    var clip = mix(first, last, corner.x);
    clip.x += out.offset.x * 2.0 / section.viewport.z * clip.w;
    clip.y -= out.offset.y * 2.0 / section.viewport.w * clip.w;
    out.clip_position = clip;
    return out;
}

// The share of the pixel at `position` a line covers. A slanted line is thinner than a pixel, so
// it lays one pixel of ink on every row or column it crosses, whatever its slope.
fn line_coverage(position: vec4<f32>, line: vec3<f32>) -> f32 {
    let width = max(abs(line.x), abs(line.y));
    let distance = abs(dot(position.xy - section.viewport.xy, line.xy) - line.z);
    return clamp((width + 1.0) * 0.5 - distance, 0.0, width);
}

// The clip depth of a point after it moves `pixels` toward the camera.
fn nearer(clip: vec4<f32>, pixels: f32) -> f32 {
    // The rows of the matrix hold the scales of height, depth and perspective.
    let rows = transpose(camera.view_proj);
    let step = pixels * 2.0 * clip.w / (length(rows[1].xyz) * section.viewport.w);
    return (clip.z - step * length(rows[2].xyz)) * clip.w / (clip.w - step * length(rows[3].xyz));
}

struct LineOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) @interpolate(flat) line: vec3<f32>,
}

// Physical pixels lines and preview volumes move toward the camera, so faces they lie on do not
// cover parts of them.
const TOWARD_CAMERA_PX: f32 = 3.0;

@vertex
fn vs_line(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec3<f32>,
    @location(1) end: vec3<f32>,
) -> LineOutput {
    let corner = line_corner(index, start, end);
    var clip = corner.clip_position;
    clip.z = nearer(clip, TOWARD_CAMERA_PX);
    var out: LineOutput;
    out.clip_position = clip;
    out.world_position = mix(start, end, corner.along);
    out.line = corner.line;
    return out;
}

struct ColorUniform {
    color: vec4<f32>,
}

@group(1) @binding(0)
var<uniform> flat_color: ColorUniform;

fn sectioned(world: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = section.planes[i];
        if dot(plane.xyz, world) - plane.w > plane_slack(plane, world) {
            return true;
        }
    }
    return false;
}

// Flat-color fragment entry point of highlights, which leave the cut's caps alone.
@fragment
fn fs_flat(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let outward = outward_normal(in.world_position, front);
    if sectioned_face(in.world_position, outward) || (!front && section.style.x > 0.0) {
        discard;
    }
    return flat_color.color;
}

// Opacity of geometry drawn where the model hides it.
// Keep equal to `HIDDEN_ALPHA` in `stroke.wgsl`, the shaders are separate modules.
const HIDDEN_ALPHA: f32 = 0.45;

// `fs_flat` where the model hides it.
@fragment
fn fs_flat_hidden(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let outward = outward_normal(in.world_position, front);
    if sectioned_face(in.world_position, outward) {
        discard;
    }
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * HIDDEN_ALPHA);
}

@fragment
fn fs_line(in: LineOutput) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) {
        discard;
    }
    let covered = line_coverage(in.clip_position, in.line);
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * covered);
}

// `fs_line` where the model hides it.
@fragment
fn fs_line_hidden(in: LineOutput) -> @location(0) vec4<f32> {
    if sectioned(in.world_position) {
        discard;
    }
    let covered = line_coverage(in.clip_position, in.line);
    return vec4<f32>(flat_color.color.rgb, flat_color.color.a * HIDDEN_ALPHA * covered);
}

// A preview volume has triangles of its own on the faces it shares with the model, whose depth
// rounds another way than the model's.
@vertex
fn vs_ghost(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.clip_position.z = nearer(out.clip_position, TOWARD_CAMERA_PX);
    out.world_position = vertex.pos;
    return out;
}

// Translucent preview volume, lit so its shape reads through the tint.
fn lit_ghost(world: vec3<f32>) -> vec4<f32> {
    let normal = normalize(cross(dpdy(world), dpdx(world)));
    let light = normalize(vec3<f32>(0.4, 0.8, 0.45));
    let diffuse = 0.6 + 0.4 * abs(dot(normal, light));
    return vec4<f32>(flat_color.color.rgb * diffuse, flat_color.color.a);
}

@fragment
fn fs_ghost(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let outward = outward_normal(in.world_position, front);
    let color = lit_ghost(in.world_position);
    if sectioned_face(in.world_position, outward) {
        discard;
    }
    return color;
}

// `fs_ghost` where the model hides it.
@fragment
fn fs_ghost_hidden(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let outward = outward_normal(in.world_position, front);
    let color = lit_ghost(in.world_position);
    if sectioned_face(in.world_position, outward) {
        discard;
    }
    return vec4<f32>(color.rgb, color.a * HIDDEN_ALPHA);
}

struct ColorVertex {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) edges: vec4<f32>,
}

struct ColorOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Distances to the edges of the shape, positive inside. x and y face each other, z and w too.
    @location(1) edges: vec4<f32>,
}

@vertex
fn vs_color(vertex: ColorVertex) -> ColorOutput {
    var out: ColorOutput;
    out.clip_position = camera.view_proj * vec4<f32>(vertex.pos, 1.0);
    out.color = vertex.color;
    out.edges = vertex.edges;
    return out;
}

// Slope up to which the edges of a rectangle turn sharp, all of the way where they run along the
// pixels.
const SHARP_SLOPE: f32 = 0.01;
// Length in widths from which a sharp bar is as wide wherever it lies between the pixels.
const LONG_BAR: f32 = 10.0;

// The share of the pixel the shape covers.
@fragment
fn fs_color(in: ColorOutput) -> @location(0) vec4<f32> {
    let dx = dpdx(in.edges);
    let dy = dpdy(in.edges);
    var distance = in.edges / max(sqrt(dx * dx + dy * dy), vec4<f32>(1e-6));
    let steep = max(abs(dx), abs(dy));
    // Only the four edges of a rectangle all have a distance that changes.
    if all(steep > vec4<f32>(1e-6)) {
        let soft = clamp(min(abs(dx), abs(dy)) / (steep * SHARP_SLOPE), vec4<f32>(0.01),
            vec4<f32>(1.0));
        // A pixel whose center lies on an edge belongs to the shape right of it or below it.
        distance += 0.01 * sign(dx + dy);
        let width = distance.z + distance.w;
        if distance.x + distance.y > LONG_BAR * width {
            let whole = ceil(width - 0.05) - floor(distance.z) - 0.5;
            distance.w = mix(whole, distance.w, soft.w);
        }
        distance /= soft;
    }
    let inside = clamp(distance + 0.5, vec4<f32>(0.0), vec4<f32>(1.0));
    let covered = max(inside.xz + inside.yw - 1.0, vec2<f32>(0.0));
    return vec4<f32>(in.color.rgb, in.color.a * covered.x * covered.y);
}

struct GridLine {
    @location(0) start: vec3<f32>,
    @location(1) end: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) fade: vec3<f32>,
}

struct GridOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world_xy: vec2<f32>,
    @location(2) @interpolate(flat) fade: vec3<f32>,
    @location(3) @interpolate(flat) line: vec3<f32>,
}

// How much depth the XY plane gains `offset` pixels further on the screen.
fn ground_rise(offset: vec2<f32>) -> f32 {
    let x = camera.view_proj[0];
    let y = camera.view_proj[1];
    let origin = camera.view_proj[3];
    // Depth on the plane is linear on the screen, solved from the plane's axes and origin.
    let area = dot(x.xyw, cross(y.xyw, origin.xyw));
    if area == 0.0 {
        return 0.0;
    }
    let slope = (x.z * cross(y.xyw, origin.xyw) + y.z * cross(origin.xyw, x.xyw)
        + origin.z * cross(x.xyw, y.xyw)) / area;
    return dot(slope.xy, offset * vec2<f32>(2.0, -2.0) / section.viewport.zw);
}

// Pixels toward or away from the camera the ground rises at most, where it is seen edge-on.
const GROUND_RISE_PX: f32 = 20.0;

@vertex
fn vs_grid(@builtin(vertex_index) index: u32, grid: GridLine) -> GridOutput {
    let corner = line_corner(index, grid.start, grid.end);
    let world = mix(grid.start, grid.end, corner.along);
    var clip = corner.clip_position;
    // The sides take the depth of the ground there, so a face on it covers the whole line.
    let limit = clip.z - nearer(clip, GROUND_RISE_PX);
    clip.z += clamp(ground_rise(corner.offset) * clip.w, -limit, limit);
    clip.z *= 1.0 + LINE_DEPTH_OFFSET;
    var out: GridOutput;
    out.clip_position = clip;
    out.color = grid.color;
    out.world_xy = world.xy;
    out.fade = grid.fade;
    out.line = corner.line;
    return out;
}

@fragment
fn fs_grid(in: GridOutput) -> @location(0) vec4<f32> {
    let covered = line_coverage(in.clip_position, in.line);
    let far = smoothstep(0.3 * in.fade.z, in.fade.z, distance(in.world_xy, in.fade.xy));
    return vec4<f32>(in.color.rgb, in.color.a * covered * (1.0 - far));
}
