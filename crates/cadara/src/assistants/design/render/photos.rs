//! The reference images of a Part in its picture, and where a pixel of it lies on them.
use super::super::{inspect, problem, text, Error};
use design_tools::sketch_edit::frame_report;
use desktop_mcp::policy::render::{Images, Mode, Render};
use glam::{DMat3, DVec3};
use image::codecs::png::CompressionType;
use model_cache::ModelCache;
use modeling_module::{
    operation::ModelingOperation,
    persistent_data::{BuiltModel, PlacedImage},
    ModelingModule,
};
use modeling_workspace::viewport::reference_images::KeptImages;
use nalgebra::{Point3, Vector3};
use project::{Attachment, DataId, ProjectView};
use serde_json::{json, Value};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;
use workspace_kit::ui::thumbnail::{Layering, Level, Picture, Source};

/// The most images that decode for one picture, and that it lists. More than anybody traces from
/// at once.
const MAX_ROWS: usize = 32;

/// Some five large photos, for all assistants together.
static KEPT: KeptImages = KeptImages::new(128 * 1024 * 1024);

fn vector(v: Vector3<f64>) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}

fn point(p: Point3<f64>) -> DVec3 {
    vector(p.coords)
}

/// Its top left corner and the ways to the top right and bottom left one.
fn sides(placed: &PlacedImage) -> [DVec3; 3] {
    let [bottom_left, _, top_right, top_left] = placed.corners.map(point);
    [top_left, top_right - top_left, bottom_left - top_left]
}

/// The eye and the up direction of a view straight onto the image of `step`, from the side its
/// file reads right on.
pub(super) fn straight_onto(model: &BuiltModel, step: Uuid) -> Result<(DVec3, DVec3), Error> {
    let (_, placed) = model
        .images
        .iter()
        .find(|(id, _)| *id == step)
        .ok_or_else(|| {
            problem(untranslated(
                "There is no reference image of this step. Find it with inspect steps.",
            ))
        })?;
    let [_, right, down] = sides(placed);
    Ok((down.cross(right), -down))
}

struct Photo<'a> {
    step: Uuid,
    placed: &'a PlacedImage,
    /// Its width and height in the file.
    pixels: [u32; 2],
    /// The corner and sides in camera coordinates.
    sides: [DVec3; 3],
    /// As drawn, from 0 to 1.
    opacity: f64,
    file: Option<&'a Arc<Attachment>>,
    /// How many more images may decode.
    left: Rc<Cell<usize>>,
    /// Stops once nobody takes the picture any more, and then no further image decodes for it.
    cache: &'a ModelCache,
    /// Set once the picture needed it, to why it can't be read if so.
    read: OnceCell<Option<String>>,
}

impl Photo<'_> {
    /// How much of the plane's normal points to the eye.
    fn toward(&self, axes: DMat3) -> f64 {
        vector(self.placed.frame.normal).dot(axes.z_axis)
    }

    /// Whether the view runs along its plane, so a pixel says nothing about where on it.
    fn edge_on(&self, axes: DMat3) -> bool {
        self.toward(axes).abs() < 1e-3
    }

    fn problem(&self) -> Option<String> {
        if self.file.is_none() {
            return Some(untranslated("The image file is missing.").into());
        }
        let why = self.read.get()?.as_ref()?;
        Some(format!(
            "{} {}",
            untranslated("The image file can't be read."),
            text(why)
        ))
    }
}

impl Source for Photo<'_> {
    fn read(&self, draw: &mut dyn FnMut(&[Level<'_>])) {
        let (Some(file), Some(left)) = (self.file, self.left.get().checked_sub(1)) else {
            return;
        };
        if self.cache.stopped_builds() {
            return;
        }
        self.left.set(left);
        let image = KEPT.of(file);
        let _ = self.read.set(image.0.as_ref().err().cloned());
        if let Ok(levels) = &image.0 {
            let levels = levels.iter().map(|level| Level {
                width: level.width(),
                height: level.height(),
                rgba: level.as_raw(),
            });
            draw(&levels.collect::<Vec<_>>());
        }
    }
}

pub(super) struct Photos<'a> {
    drawn: Vec<Photo<'a>>,
    hidden: Vec<Uuid>,
    pub(super) layering: Layering,
}

impl<'a> Photos<'a> {
    pub(super) fn of(
        model: &'a BuiltModel,
        request: &Render,
        project: DMat3,
        (view, data): (&'a ProjectView, DataId),
        cache: &'a ModelCache,
    ) -> Result<Self, Error> {
        let isolate = request
            .focus
            .as_ref()
            .is_some_and(|f| f.mode == Mode::Isolate);
        let layering = match request.images {
            Images::Shown | Images::None => Layering::Depth,
            Images::Over => Layering::Over,
            Images::Outlines => Layering::Outlines,
        };
        let mut photos = Self {
            drawn: Vec::new(),
            hidden: Vec::new(),
            layering,
        };
        // A body on its own stays so unless the request asks for the images too.
        if request.images == Images::None || (isolate && request.images == Images::Shown) {
            return Ok(photos);
        }
        let part = view.open_data_by_id::<ModelingModule>(data);
        let left = Rc::new(Cell::new(MAX_ROWS));
        for (step, placed) in &model.images {
            if request.hidden_images.contains(step) {
                photos.hidden.push(*step);
                continue;
            }
            let opacity = match layering {
                Layering::Depth => placed.opacity,
                Layering::Over => placed.opacity.min(0.5),
                Layering::Outlines => 1.0,
            };
            let steps = part.iter().flat_map(|part| part.persistent.steps());
            let pixels = steps
                .filter(|s| s.id == *step)
                .find_map(|s| match &s.operation {
                    ModelingOperation::ReferenceImage(image) => Some(image.pixels),
                    _ => None,
                });
            photos.drawn.push(Photo {
                step: *step,
                placed,
                pixels: pixels.ok_or(Error::Failed)?,
                sides: sides(placed).map(|v| project * v),
                opacity,
                file: view.attachment(placed.image),
                left: Rc::clone(&left),
                cache,
                read: OnceCell::new(),
            });
        }
        Ok(photos)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.drawn.is_empty()
    }

    pub(super) fn corners(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.drawn.iter().flat_map(|photo| {
            let [corner, right, down] = photo.sides;
            [corner, corner + right, corner + down, corner + right + down]
        })
    }

    pub(super) fn pictures<'b>(&'b self) -> Vec<Picture<'b>> {
        #[allow(clippy::cast_possible_truncation, reason = "from 0 to 1")]
        let picture = |photo: &'b Photo<'a>| Picture {
            source: photo,
            top_left: photo.sides[0].to_array(),
            right: photo.sides[1].to_array(),
            down: photo.sides[2].to_array(),
            opacity: photo.opacity as f32,
        };
        self.drawn.iter().map(picture).collect()
    }

    /// Why no image shows in a picture seen along `axes` that shows nothing at all, empty when
    /// there is nothing to say.
    pub(super) fn why_none(&self, axes: DMat3) -> String {
        let mut why = Vec::new();
        if !self.hidden.is_empty() {
            why.push(String::from(untranslated(
                "The person hides a reference image here. Ask them to show it.",
            )));
        }
        let problem = self.drawn.iter().find_map(Photo::problem);
        if let Some(problem) = problem {
            let image = untranslated("A reference image doesn't show.");
            why.push(format!("{image} {problem}"));
        }
        if self.drawn.iter().any(|photo| photo.edge_on(axes)) {
            why.push(String::from(untranslated(
                "A reference image is seen from its edge. Set view to its step ID in image to look straight at it.",
            )));
        }
        if self.drawn.iter().any(|photo| photo.opacity <= 0.0) {
            why.push(String::from(untranslated(
                "A reference image is fully transparent. Set images to outlines to see it.",
            )));
        }
        why.join(" ")
    }

    /// The PNG of `rgba`. A photo hardly compresses, so one that doesn't fit the reply takes
    /// slower compression and then coarser colors, only as coarse as it needs. Says whether it did.
    pub(super) fn encode(
        &self,
        mut rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<(String, bool), Error> {
        // The rest of the reply is short.
        const FITS: usize = desktop_mcp::transport::MAX_REPLY - 32 * 1024;
        // Leaves four shades of each color, at which even noise fits. A photo stays far finer.
        const COARSEST: usize = 6;
        let mut png = inspect::png(&rgba, width, height)?;
        let mut halved = 1;
        if png.len() >= FITS && !self.drawn.is_empty() {
            let small =
                |rgba: &[u8]| inspect::png_as(CompressionType::Default, rgba, width, height);
            png = small(&rgba)?;
            // Half as many shades of three channels save about half a byte per pixel in Base64.
            let halving = (rgba.len() / 8).max(1);
            while png.len() >= FITS && halved < COARSEST {
                halved = COARSEST.min(halved + 1 + (png.len() - FITS) / halving);
                let step = 1_u8 << halved;
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    for channel in &mut pixel[..3] {
                        *channel = *channel / step * step + step / 2;
                    }
                }
                png = small(&rgba)?;
            }
        }
        if png.len() >= FITS {
            return Err(problem(untranslated(
                "The image is too large. Reduce the pixel dimensions.",
            )));
        }
        Ok((png, halved > 1))
    }

    /// What the drawn picture shows of the images, those in it first, and how many are left out
    /// after them. `None` when it has none. `center` is the middle of the picture in camera
    /// coordinates.
    pub(super) fn rows(
        &self,
        axes: DMat3,
        center: DVec3,
        mm_per_px: f64,
        size: [u32; 2],
    ) -> Option<(Value, usize)> {
        let [width, height] = size.map(f64::from);
        // The point of the camera's plane under a point of the picture.
        let under = |x: f64, y: f64| {
            let from_center = DVec3::new(x - width / 2.0, height / 2.0 - y, 0.0);
            axes * (center + from_center * mm_per_px)
        };
        let row = |photo: &Photo<'_>| {
            let placed = photo.placed;
            let mut row = json!({"step":photo.step,"opacity":placed.opacity * 100.0});
            if let Some(problem) = photo.problem() {
                row["problem"] = json!(problem);
            }
            if photo.edge_on(axes) {
                row["edge_on"] = json!(true);
                return row;
            }
            let normal = vector(placed.frame.normal);
            let origin = point(placed.frame.origin);
            let toward = photo.toward(axes);
            let hit = |x, y| {
                let start = under(x, y);
                start + axes.z_axis * (normal.dot(origin - start) / toward)
            };
            let [corner, right, down] = sides(placed);
            let pixels = photo.pixels.map(f64::from);
            let on_image = |at: DVec3| {
                let from = at - corner;
                [
                    from.dot(right) / right.length_squared() * pixels[0],
                    from.dot(down) / down.length_squared() * pixels[1],
                ]
            };
            let (x_axis, y_axis) = (vector(placed.frame.x_axis), vector(placed.frame.y_axis));
            let on_plane = |at: DVec3| [(at - origin).dot(x_axis), (at - origin).dot(y_axis)];
            let steps = |of: &dyn Fn(DVec3) -> [f64; 2]| {
                let [at, right, down] = [hit(0.0, 0.0), hit(1.0, 0.0), hit(0.0, 1.0)].map(of);
                let per = |to: [f64; 2]| [to[0] - at[0], to[1] - at[1]];
                json!({"at_top_left":at,"per_px_right":per(right),"per_px_down":per(down)})
            };
            row["frame"] = frame_report(&placed.frame);
            row["pixels"] = json!(photo.pixels);
            row["image_px"] = steps(&on_image);
            row["sketch_mm"] = steps(&on_plane);
            row
        };
        let (seen, others): (Vec<_>, Vec<_>) =
            (self.drawn.iter()).partition(|photo| photo.read.get().is_some());
        let hidden = self
            .hidden
            .iter()
            .map(|step| json!({"step":step,"hidden_by_person":true}));
        let drawn = seen.into_iter().chain(others).map(row);
        let rows: Vec<_> = drawn.chain(hidden).take(MAX_ROWS).collect();
        let left_out = self.drawn.len() + self.hidden.len() - rows.len();
        (!rows.is_empty()).then(|| (json!(rows), left_out))
    }
}
