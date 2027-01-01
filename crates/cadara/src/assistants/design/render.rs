//! Draw a disposable mesh of the approved model. All coordinates, including
//! crops and cuts of placed parts, refer to the document's world frame.
use super::{problem, Answer, Error};
use desktop_mcp::policy::render::{Focus, Mode, Render, Standard, Tile, View};
use desktop_mcp::policy::Limit;
use glam::{DMat3, DVec3};
use model_cache::ModelCache;
use modeling_module::{occurrence::Occurrence, persistent_data::BuiltModel};
use nalgebra::{Isometry3, Point3};
use occara::shape::Shape;
use project::{DataId, ProjectView};
use serde_json::json;
use texts::untranslated;
use uuid::Uuid;
use workspace_kit::ui::thumbnail::{self, Frame, Hatch, OverBudget, Pictures};

mod photos;
use photos::Photos;

const MAX_TRIANGLES: usize = 1_000_000;

fn axes(view: View, model: &BuiltModel) -> Result<DMat3, Error> {
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    let (eye, up) = match view {
        View::Standard(standard) => match standard {
            Standard::Isometric => (x - y + z, z),
            Standard::Front => (-y, z),
            Standard::Back => (y, z),
            Standard::Left => (-x, z),
            Standard::Right => (x, z),
            Standard::Top => (z, y),
            Standard::Bottom => (-z, -y),
        },
        View::Camera { eye, up } => (eye.into(), up.into()),
        View::Image { image } => photos::straight_onto(model, image)?,
    };
    let eye = eye.normalize();
    let right = up.cross(eye).normalize();
    Ok(DMat3::from_cols(right, eye.cross(right), eye))
}

fn no_focus() -> Error {
    problem(untranslated(
        "Choose a visible placement or a unique body step. Check items and geometry bodies again.",
    ))
}

#[derive(Default)]
struct Mesh {
    projected: Vec<[f64; 3]>,
    indices: Vec<usize>,
    selected: Vec<bool>,
    // Empty for ordinary images and single-body Parts.
    hatches: Vec<Hatch>,
    // The color of each triangle, empty when nothing has one.
    colors: Vec<[f32; 3]>,
    mapped_faces: usize,
}

/// How the bodies of a part draw.
struct Paint<'a> {
    /// The number of its first body, where a cut hatches them.
    first_body: Option<usize>,
    /// The color of each, `None` when nothing in the image has one.
    colors: Option<&'a [[f32; 3]]>,
}

impl Mesh {
    fn add(
        &mut self,
        part: &BuiltModel,
        placement: &Isometry3<f64>,
        path: &[Uuid],
        focus: Option<&Focus>,
        project: DMat3,
        Paint { first_body, colors }: Paint<'_>,
    ) -> Result<(), Error> {
        let placed = focus.is_some_and(|f| path.starts_with(&f.path));
        let isolate = focus.is_some_and(|f| f.mode == Mode::Isolate);
        if (!placed && isolate) || part.shape.is_null() {
            return Ok(());
        }
        // Only match a body in the exact leaf requested. A generating step can
        // own several pieces after a split, so never guess between matches.
        let body = if let Some(step) = focus.filter(|f| f.path == path).and_then(|f| f.body_step) {
            let mut candidates = part
                .shape_bodies()
                .iter()
                .enumerate()
                .filter(|(_, b)| b.id.step == step);
            let (index, _) = candidates.next().ok_or_else(no_focus)?;
            if candidates.next().is_some() {
                return Err(no_focus());
            }
            Some(index)
        } else {
            None
        };
        let whole = placed && focus.is_some_and(|f| f.body_step.is_none());
        let mesh = part
            .shape
            .mesh_mapped(modeling_module::VIEW_DEFLECTION)
            .map_err(|_| Error::Failed)?;
        if self.projected.len() + mesh.vertices().len() > 2_000_000
            || self.indices.len() + mesh.indices().len() > 3 * MAX_TRIANGLES
        {
            let triangles = (self.indices.len() + mesh.indices().len()) / 3;
            let what = untranslated("Triangles of all bodies in one picture");
            return Err(Limit::new(what, MAX_TRIANGLES as u64, triangles as u64).into());
        }
        let base = self.projected.len();
        self.projected.extend(mesh.vertices().iter().map(|&v| {
            let world = placement * Point3::from(v);
            (project * DVec3::new(world.x, world.y, world.z)).to_array()
        }));
        let mut add =
            |indices: &[usize], selected, hatch: Option<Hatch>, color: Option<[f32; 3]>| {
                if selected || !isolate {
                    self.indices.extend(indices.iter().map(|i| base + i));
                    self.selected
                        .extend(std::iter::repeat_n(selected, indices.len() / 3));
                    if let Some(hatch) = hatch {
                        self.hatches
                            .extend(std::iter::repeat_n(hatch, indices.len() / 3));
                    }
                    if let Some(color) = color {
                        self.colors
                            .extend(std::iter::repeat_n(color, indices.len() / 3));
                    }
                }
            };
        let placement_hatch = first_body.map(Hatch::for_body);
        // A face no body owns has no material, as in the viewport.
        let color_of = |body| colors.map(|c| c.get(body).copied().unwrap_or(thumbnail::BASE));
        let by_body = (first_body.is_some() || colors.is_some()) && part.shape_bodies().len() > 1;
        if body.is_some() || by_body {
            // Like the viewport mesh, use face ownership, not the order
            // of solids, which can change when a body splits.
            let mut faces = std::collections::HashMap::new();
            for (index, solid) in part.shape_bodies().iter().enumerate() {
                if !by_body && body != Some(index) {
                    continue;
                }
                let hatch = first_body.map(|first| Hatch::for_body(first + index));
                for face in solid.shape.faces() {
                    // Bound this walk separately, even for unmeshed faces.
                    self.mapped_faces += 1;
                    if self.mapped_faces > MAX_TRIANGLES {
                        let what = untranslated("Faces of all bodies in one picture");
                        return Err(Limit::over(what, MAX_TRIANGLES as u64).into());
                    }
                    let key = Shape::from_face(&face).identity_hash();
                    // A shared face keeps its first owner's hatch and color
                    // even when the other owner is selected.
                    let color = color_of(index);
                    let (_, _, selected) = faces.entry(key).or_insert((hatch, color, false));
                    *selected |= body == Some(index);
                }
            }
            for (span, face) in mesh.face_spans().iter().zip(part.shape.faces()) {
                let key = Shape::from_face(&face).identity_hash();
                let (hatch, color, selected) = faces.get(&key).copied().unwrap_or_else(|| {
                    let loose = if by_body { usize::MAX } else { 0 };
                    (placement_hatch, color_of(loose), false)
                });
                add(
                    &mesh.indices()[span.start..span.start + span.count],
                    whole || selected,
                    hatch,
                    color,
                );
            }
        } else {
            add(mesh.indices(), whole, placement_hatch, color_of(0));
        }
        Ok(())
    }

    fn of(
        model: &BuiltModel,
        placements: &[Occurrence],
        focus: Option<&Focus>,
        project: DMat3,
        hatch: bool,
        colors: &[[f32; 3]],
    ) -> Result<Self, Error> {
        // Nothing has a color beside a highlight, which would get lost next to brass.
        let plain = focus.is_some_and(|f| f.mode != Mode::Isolate)
            || colors.iter().all(|color| *color == thumbnail::BASE);
        let colors = (!plain).then_some(colors);
        let mut mesh = Self::default();
        if placements.is_empty() {
            mesh.add(
                model,
                &Isometry3::identity(),
                &[],
                focus,
                project,
                Paint {
                    first_body: (hatch && model.shape_bodies().len() > 1).then_some(0),
                    colors,
                },
            )?;
        } else {
            // Count each occurrence separately, even when it places the
            // same Part. Filtering or cropping must never renumber bodies.
            let mut first = 0;
            let mut next = 0;
            for leaf in placements.iter().flat_map(Occurrence::leaves) {
                let bodies = next..next + leaf.occurrence().source.shape_bodies().len();
                next = bodies.end;
                if leaf.shown {
                    mesh.add(
                        leaf.occurrence().shown_source(),
                        &leaf.placement,
                        &leaf.ids(),
                        focus,
                        project,
                        Paint {
                            first_body: hatch.then_some(first),
                            colors: colors.map(|c| c.get(bodies).unwrap_or(&[])),
                        },
                    )?;
                }
                if hatch {
                    first += leaf.occurrence().shown_source().shape_bodies().len().max(1);
                }
            }
        }
        if focus.is_some() && !mesh.selected.contains(&true) {
            return Err(no_focus());
        }
        Ok(mesh)
    }

    fn fit(&self, width: u32, height: u32, focus: bool, photos: &Photos<'_>) -> (DVec3, f64) {
        let mut min = DVec3::splat(f64::MAX);
        let mut max = DVec3::splat(f64::MIN);
        for (i, &index) in self.indices.iter().enumerate() {
            if !focus || self.selected[i / 3] {
                let p = DVec3::from(self.projected[index]);
                min = min.min(p);
                max = max.max(p);
            }
        }
        if !focus {
            for p in photos.corners() {
                min = min.min(p);
                max = max.max(p);
            }
        }
        let span = max - min;
        let mm_per_px = (span.x / f64::from(width)).max(span.y / f64::from(height)) / 0.9;
        ((min + max) * 0.5, mm_per_px.max(1e-12))
    }
}

/// Why a picture is empty: what is known of its images, or else `usual`.
fn nothing_shows(usual: &'static str, images: &str) -> Error {
    if images.is_empty() {
        return problem(usual);
    }
    let nothing = untranslated("Nothing shows in this picture.");
    Error::Design(format!("{nothing} {images}"))
}

/// What to change when a picture takes too much work to draw.
fn over_budget(over: OverBudget) -> Error {
    problem(match over {
        OverBudget::Bodies => untranslated(
            "Too many projected triangles. Reduce the image size or isolate a placement.",
        ),
        OverBudget::Pictures => untranslated(
            "The reference images cover too much of the picture. Set images to none to leave them out, or reduce the image size.",
        ),
    })
}

/// The plane to cut along in camera coordinates.
fn cut(request: &Render, project: DMat3) -> Option<thumbnail::Cut> {
    request.section.map(|c| {
        let sign = if c.flip { -1.0 } else { 1.0 };
        thumbnail::Cut {
            normal: (project * DVec3::from(c.normal).normalize() * sign).to_array(),
            distance: c.offset_mm * sign,
            hatch: c.hatch,
        }
    })
}

/// The middle of the whole picture in camera coordinates and the size of its pixels.
fn framing(
    request: &Render,
    mesh: &Mesh,
    photos: &Photos<'_>,
    project: DMat3,
    tile: Tile,
) -> (DVec3, f64) {
    let (width, height) = (tile.full_width_px, tile.full_height_px);
    request.crop.map_or_else(
        || {
            let focus = request.focus.as_ref();
            mesh.fit(
                width,
                height,
                focus.is_some_and(|f| f.mode == Mode::Fit),
                photos,
            )
        },
        |crop| {
            let center = project * DVec3::from(crop.center_mm);
            (center, crop.width_mm / f64::from(width))
        },
    )
}

/// `colors` has the color of each body, in the order the viewport numbers them, and `source` the
/// steps and files of the reference images. Those decode until `cache` stops.
pub(super) fn image(
    model: &BuiltModel,
    placements: &[Occurrence],
    colors: &[[f32; 3]],
    request: &Render,
    source: (&ProjectView, DataId),
    cache: &ModelCache,
) -> Answer {
    let axes = axes(request.view, model)?;
    let project = axes.transpose();
    let photos = Photos::of(model, request, project, source, cache)?;
    let cut = cut(request, project);
    let hatch = cut.is_some_and(|plane| plane.hatch && plane.normal[2] > 0.0);
    let mesh = Mesh::of(
        model,
        placements,
        request.focus.as_ref(),
        project,
        hatch,
        colors,
    )?;
    if mesh.indices.is_empty() && photos.is_empty() {
        return Err(nothing_shows(
            untranslated("There are no visible surfaces. Inspect steps or items first."),
            &photos.why_none(axes),
        ));
    }
    let (width, height) = (request.width_px, request.height_px);
    let tile = request.tile.unwrap_or(Tile {
        full_width_px: width,
        full_height_px: height,
        x_px: 0,
        y_px: 0,
    });
    let (center, mm_per_px) = framing(request, &mesh, &photos, project, tile);
    if request.section.is_some() && !model.shape.is_closed_solid() {
        return Err(problem(untranslated(
            "A section requires closed solids. Render without section to inspect open surfaces.",
        )));
    }
    let frame = Frame {
        width: tile.full_width_px,
        height: tile.full_height_px,
        center: [center.x, center.y],
        pixels_per_unit: mm_per_px.recip(),
        cut,
    };
    let highlight = request
        .focus
        .as_ref()
        .is_some_and(|f| f.mode != Mode::Isolate);
    let base = |i: usize| {
        if highlight && mesh.selected[i] {
            [255., 122., 40.]
        } else {
            mesh.colors.get(i).copied().unwrap_or(thumbnail::BASE)
        }
    };
    let region = [tile.x_px..tile.x_px + width, tile.y_px..tile.y_px + height];
    let pictures = Pictures {
        list: &photos.pictures(),
        layering: photos.layering,
    };
    let rgba = frame
        .render_scene_tile(
            region,
            (&mesh.projected, &mesh.indices, &mesh.hatches),
            base,
            pictures,
            96_000_000,
        )
        .map_err(over_budget)?;
    if request.tile.is_none() && !rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
        return Err(nothing_shows(
            untranslated("No surfaces visible in this view. Check the crop and section direction."),
            &photos.why_none(axes),
        ));
    }
    let (png, colors_reduced) = photos.encode(rgba, width, height)?;
    // center_mm always locates the returned PNG. Pixel rows run against up.
    let offset = DVec3::new(
        f64::from(tile.x_px) - f64::from(frame.width - width) / 2.0,
        f64::from(frame.height - height) / 2.0 - f64::from(tile.y_px),
        0.0,
    );
    let center = center + offset * mm_per_px;
    let mut result = json!({
        "image_png":png, "width_px":width,"height_px":height,
        "projection":"orthographic","view":request.view,
        "right":axes.x_axis.to_array(),"up":axes.y_axis.to_array(),"eye":axes.z_axis.to_array(),
        "center_mm":(axes*center).to_array(),"mm_per_px":mm_per_px,
        "focus":request.focus,"section":request.section,
    });
    if let Some(id) = request.explosion {
        result["explosion"] = json!(id);
    }
    if let Some((rows, left_out)) = photos.rows(axes, center, mm_per_px, [width, height]) {
        result["images"] = rows;
        if left_out > 0 {
            result["images_left_out"] = json!(left_out);
        }
    }
    if colors_reduced {
        result["colors_reduced"] = json!(true);
    }
    if request.tile.is_some() {
        result["tile"] = json!(tile);
    }
    Ok(result)
}
