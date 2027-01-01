//! A committed sketch in its own plane, independent of the window and camera.
use super::{edited, inspect, problem, Answer, Error, ModelCache, ProjectView};
use design_tools::sketch_edit::image::{prepare, Geometry};
use desktop_mcp::policy::render::{valid_dimensions, RenderSketch};
use modeling_module::{
    free_curve::Chain,
    operation::sketch::{Point2D, SketchEntity},
};
use modeling_workspace::viewport::sketch_mode::tessellate_entity;
use serde_json::json;
use std::sync::Arc;
use texts::untranslated;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, StrokeDash,
    Transform,
};
use uuid::Uuid;

/// Fit the visible curves and points of one sketch with positive Y upwards.
/// The returned center and scale are in the sketch's local millimeters.
///
/// # Errors
/// Rejects invalid dimensions, missing or incomplete geometry, and sketches
/// that exceed the input, raster or reply budget.
pub fn render(view: &Arc<ProjectView>, cache: &ModelCache, request: &RenderSketch) -> Answer {
    let RenderSketch {
        document,
        inline_part,
        sketch,
        width_px: width,
        height_px: height,
    } = *request;
    if document.is_nil() || !valid_dimensions(width, height) {
        return Err(Error::Invalid);
    }
    let data = edited(view, document, inline_part)?;
    let geometry = prepare(view, cache, data, sketch)?;
    let curves = curves(&geometry)?;
    let points = geometry
        .sketch
        .drawn_points()
        .map(|(id, p)| (*id, p.pos))
        .collect::<Vec<_>>();
    let frame = Frame::fit(
        [width, height],
        curves
            .iter()
            .flat_map(|curve| curve.points.iter().copied())
            .chain(points.iter().map(|(_, p)| *p)),
    )?;
    frame.check_strokes(&curves)?;
    let mut image = Pixmap::new(width, height).ok_or(Error::TooLarge)?;
    image.fill(Color::WHITE);
    for curve in curves {
        let path = curve.stroke(&frame)?;
        let ink = if curve.construction {
            [16, 133, 119]
        } else {
            color(&geometry, curve.id, false)
        };
        fill(&mut image, &path, ink);
    }
    for (id, point) in points {
        let [x, y] = frame.pixel(point)?;
        let dot = PathBuilder::from_circle(x, y, 3.0).ok_or(Error::Failed)?;
        fill(&mut image, &dot, color(&geometry, id, true));
    }
    let mut result = json!({
        "document": document, "sketch": sketch,
        "image_png": inspect::png(image.data(), width, height)?,
        "width_px": width, "height_px": height,
        "center_mm": frame.center, "mm_per_px": frame.mm_per_px,
    });
    if let Some(part) = inline_part {
        result["inline_part"] = json!(part);
    }
    if !desktop_mcp::transport::fits_reply(&result) {
        return Err(desktop_mcp::transport::reply_too_large());
    }
    Ok(result)
}

fn color(geometry: &Geometry, id: Uuid, point: bool) -> [u8; 3] {
    if geometry.projected.contains(&id) {
        return [132, 65, 172];
    }
    let Some(definition) = &geometry.definition else {
        return [81, 92, 103];
    };
    let free = if point {
        definition.free_points.binary_search(&id).is_ok()
    } else {
        !definition.defined.contains(&id)
    };
    if free {
        [31, 98, 201]
    } else {
        [30, 39, 49]
    }
}

fn fill(image: &mut Pixmap, path: &Path, [r, g, b]: [u8; 3]) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    image.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

struct Frame {
    size: [f64; 2],
    center: [f64; 2],
    mm_per_px: f64,
}

impl Frame {
    fn fit(size: [u32; 2], points: impl Iterator<Item = Point2D>) -> Result<Self, Error> {
        let [width, height] = size.map(f64::from);
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in points {
            for (i, n) in [p.x, p.y].into_iter().enumerate() {
                if !n.is_finite() {
                    return Err(Error::TooLarge);
                }
                min[i] = min[i].min(n);
                max[i] = max[i].max(n);
            }
        }
        if min[0] > max[0] {
            return Err(problem(untranslated("The sketch has no visible geometry.")));
        }
        let center = [0, 1].map(|i| min[i].midpoint(max[i]));
        let padding = (width.min(height) * 0.12).max(16.0);
        let dx = max[0] - min[0];
        let dy = max[1] - min[1];
        let mm_per_px = if dx == 0.0 && dy == 0.0 {
            // A single visible point determines the center but no extent.
            1.0
        } else {
            (dx / (width - padding)).max(dy / (height - padding))
        };
        if !mm_per_px.is_normal() || mm_per_px <= 0.0 {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            size: [width, height],
            center,
            mm_per_px,
        })
    }

    // Bound stroke expansion and dashing before allocating the raster. Each
    // segment costs its full projected length, including every overlap.
    fn check_strokes(&self, curves: &[Curve]) -> Result<(), Error> {
        let mut left = 524_288.0;
        for curve in curves {
            for pair in curve.points.windows(2) {
                left -= pair[0].distance(pair[1]) / self.mm_per_px;
                if !left.is_finite() || left < 0.0 {
                    return Err(Error::TooLarge);
                }
            }
        }
        Ok(())
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "only bounded pixel coordinates reach the rasterizer"
    )]
    fn pixel(&self, p: Point2D) -> Result<[f32; 2], Error> {
        let [width, height] = self.size;
        let x = width / 2.0 + (p.x - self.center[0]) / self.mm_per_px;
        let y = height / 2.0 - (p.y - self.center[1]) / self.mm_per_px;
        if !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y) {
            return Err(Error::TooLarge);
        }
        Ok([x as f32, y as f32])
    }
}

struct Curve {
    id: Uuid,
    construction: bool,
    points: Vec<Point2D>,
}

fn curves(geometry: &Geometry) -> Result<Vec<Curve>, Error> {
    let sketch = &geometry.sketch;
    let mut curves = Vec::new();
    let mut segments = 65_536_usize;
    let missing = || problem(untranslated("A sketch curve could not be drawn."));
    for (id, entity) in &sketch.entities {
        if matches!(entity, SketchEntity::Projected { .. }) {
            // After a successful walk, a vertex is among the visible points
            // and an edge seen end-on has no stroke. Other edges are curves.
            continue;
        }
        let points = match entity {
            SketchEntity::Spline { .. } | SketchEntity::Curve(_) => {
                // Sample the model's actual cubic pieces with a fixed budget.
                // Neither extreme control points nor a near-zero chord can
                // increase the number of samples taken per piece.
                let chain = Chain::of(sketch, entity).ok_or_else(missing)?;
                let pieces = chain.pieces();
                let count = pieces.len().checked_mul(64).ok_or(Error::TooLarge)?;
                segments = segments.checked_sub(count).ok_or(Error::TooLarge)?;
                let mut points = Vec::with_capacity(count + 1);
                points.push(pieces.first().ok_or_else(missing)?.control[0]);
                for piece in pieces {
                    points.extend((1..=64).map(|i| piece.at(f64::from(i) / 64.0)));
                }
                points
            }
            _ => {
                // The viewport uses at most 64 segments for a full turn.
                segments = segments.checked_sub(64).ok_or(Error::TooLarge)?;
                tessellate_entity(sketch, *id, &[], &[]).ok_or_else(missing)?
            }
        };
        if !points.windows(2).any(|pair| pair[0] != pair[1]) {
            return Err(missing());
        }
        curves.push(Curve {
            id: *id,
            construction: sketch.construction.contains(id),
            points,
        });
    }
    // Neither guides nor projections should obscure a coincident drawn edge.
    curves.sort_by_key(|curve| (!curve.construction, !geometry.projected.contains(&curve.id)));
    Ok(curves)
}

impl Curve {
    fn stroke(&self, frame: &Frame) -> Result<Path, Error> {
        let (first, rest) = self.points.split_first().ok_or(Error::Failed)?;
        let [x, y] = frame.pixel(*first)?;
        let mut path = PathBuilder::new();
        path.move_to(x, y);
        for &p in rest {
            let [x, y] = frame.pixel(p)?;
            path.line_to(x, y);
        }
        let mut path = path.finish().ok_or(Error::Failed)?;
        if self.construction {
            let dash = StrokeDash::new(vec![6.0, 6.0], 0.0).ok_or(Error::Failed)?;
            path = path.dash(&dash, 1.0).ok_or(Error::Failed)?;
        }
        let style = Stroke {
            width: if self.construction { 1.5 } else { 2.0 },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        path.stroke(&style, 1.0).ok_or(Error::Failed)
    }
}
