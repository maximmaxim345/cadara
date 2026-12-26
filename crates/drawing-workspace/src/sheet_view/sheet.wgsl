struct Layer {
    // Physical pixels from the top left corner of the view to the zero of the strokes.
    origin: vec2<f32>,
    viewport: vec2<f32>,
    // Physical pixels of a millimeter of paper and of a logical pixel.
    paper: f32,
    screen: f32,
    // Millimeters of paper of two dashes of a hidden line, each with the space after it.
    dashes: vec4<f32>,
    // Those of a chain line.
    chain: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> layer: Layer;

struct Stroke {
    // Millimeters of paper, Y up.
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) color: vec4<f32>,
    // Millimeters of paper, or logical pixels below zero.
    @location(3) width: f32,
    // 1 ends square at the ends of the stroke, 0 round past them.
    @location(4) square: f32,
    // Millimeters of paper from where the dashes last started over to `a`, below zero for a solid
    // line.
    @location(5) run: f32,
    // 1 for a chain line, 0 for a dashed one.
    @location(6) chain: f32,
}

struct StrokeOutput {
    @builtin(position) clip_position: vec4<f32>,
    // Physical pixels along the stroke from its middle, and across it.
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) half_length: f32,
    @location(2) @interpolate(flat) half_width: f32,
    @location(3) @interpolate(flat) square: f32,
    @location(4) @interpolate(flat) color: vec4<f32>,
    // Physical pixels from where the dashes start over to the middle of the stroke, and of two
    // dashes, each with the space after it, all zero for a solid line.
    @location(5) @interpolate(flat) run: f32,
    @location(6) @interpolate(flat) dashes: vec4<f32>,
}

@vertex
fn vs_stroke(@builtin(vertex_index) index: u32, stroke: Stroke) -> StrokeOutput {
    let flip = vec2<f32>(1.0, -1.0);
    let a = layer.origin + stroke.a * flip * layer.paper;
    let b = layer.origin + stroke.b * flip * layer.paper;
    let along = b - a;
    let length_px = length(along);
    var dir = vec2<f32>(1.0, 0.0);
    if (length_px > 1e-6) {
        dir = along / length_px;
    }
    let normal = vec2<f32>(-dir.y, dir.x);
    let wide = select(stroke.width * layer.paper, -stroke.width * layer.screen, stroke.width < 0.0);
    // No line is thinner than a pixel, so none breaks up from afar.
    let half_width = max(wide, 1.0) * 0.5;
    let half_length = length_px * 0.5;

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, -1.0),
    );
    // One pixel more on each side for the soft edge.
    let at = corners[index] * vec2<f32>(half_length + half_width + 1.0, half_width + 1.0);
    let position = (a + b) * 0.5 + dir * at.x + normal * at.y;

    var out: StrokeOutput;
    out.clip_position = vec4<f32>(
        position.x / layer.viewport.x * 2.0 - 1.0,
        1.0 - position.y / layer.viewport.y * 2.0,
        0.0,
        1.0,
    );
    out.at = at;
    out.half_length = half_length;
    out.half_width = half_width;
    out.square = stroke.square;
    out.color = stroke.color;
    out.run = stroke.run * layer.paper + half_length;
    let dashes = select(layer.dashes, layer.chain, stroke.chain > 0.5);
    out.dashes = select(vec4<f32>(0.0), dashes * layer.paper, stroke.run >= 0.0);
    return out;
}

// How much of a dashed line is drawn from where its dashes start over up to `along`.
fn drawn(along: f32, dashes: vec4<f32>) -> f32 {
    let period = dashes.x + dashes.y + dashes.z + dashes.w;
    let whole = floor(along / period);
    let at = along - whole * period;
    let second = clamp(at - dashes.x - dashes.y, 0.0, dashes.z);
    return whole * (dashes.x + dashes.z) + min(at, dashes.x) + second;
}

@fragment
fn fs_stroke(in: StrokeOutput) -> @location(0) vec4<f32> {
    let past = abs(in.at.x) - in.half_length;
    let round = length(vec2<f32>(max(past, 0.0), in.at.y)) - in.half_width;
    let square = max(past, abs(in.at.y) - in.half_width);
    let outside = select(round, square, in.square > 0.5);
    var covered = clamp(0.5 - outside, 0.0, 1.0);
    if (in.dashes.y > 0.0) {
        // The share of the pixel the dashes take, which stays even from afar.
        let period = in.dashes.x + in.dashes.y + in.dashes.z + in.dashes.w;
        let along = in.run + in.at.x;
        let at = along - floor(along / period) * period;
        covered *= drawn(at + 0.5, in.dashes) - drawn(at - 0.5, in.dashes);
    }
    return vec4<f32>(in.color.rgb, in.color.a * covered);
}
