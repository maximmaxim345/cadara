//! What the overlay layer draws over the surface of a frame, and all it reads to draw it.
//!
//! The surface renderer draws the [`scene::Scene`] of a frame. The overlay layer then draws
//! over it in the same pass, testing against the depth the surface renderer wrote by the
//! convention of [`scene::depth`]. Of the scene it reads the [`scene::View`] and the
//! [`scene::Clip`] (an [`OverlayInput`]). Of the renderer that drew the surface it reads only
//! whether a traced image shows, through the tab's
//! [`Appearance`](super::appearance::Appearance) in the view state, to leave out the model's
//! ordinary edges and the ground grid while Edges and grid is off. It shares code, not
//! state, with the surface stage: the camera and section uniforms and the shader prelude both
//! stages compile (`viewport/shader.wgsl`), so a change there reaches both.
//!
//! The camera uniform, the stroke depths and the culling of cut edges read the view. What a
//! [`scene::View`] leaves out comes from the camera of the view state it is made from, in
//! [`OverlayContent::state`]: the orbit target, which sets how large a pixel is for the grid,
//! the sketch and idle strokes, the camera's right vector, which handles and snap markers face,
//! and its yaw, pitch and roll, which turn the view cube.

use std::ops::Range;
use std::sync::Arc;

use model_mesh::rich_mesh::{PickableFace, RichMesh};
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};

use super::reference_images::ImageDrawData;
use super::sketch_overlay::SketchDrawData;
use super::state::ModelingViewportState;

/// What draws over the surface: highlights, edges, the sketch, handles, ghosts and the rest,
/// made from the view state and the mesh picking tests.
#[derive(Debug, Clone)]
pub struct OverlayContent {
    pub state: ModelingViewportState,
    /// The mesh picking tests, the world mesh of the scene, whose edges draw over the surface.
    pub mesh: Arc<RichMesh>,
    /// The model before a previewed draft whose edges its field picks, for their highlights.
    pub before_draft: Option<Arc<RichMesh>>,
    pub sketch: Arc<SketchDrawData>,
    pub images: ImageDrawData,
}

/// Everything the overlay layer draws from, besides the depth of the surface.
#[derive(Debug, Clone, Copy)]
pub struct OverlayInput<'a> {
    pub view: &'a scene::View,
    /// The planes that cut the scene, which cut the overlays on the model too.
    pub clip: &'a scene::Clip,
    pub content: &'a OverlayContent,
}

impl<'a> OverlayInput<'a> {
    /// The view and planes of `scene` with `content`.
    #[must_use]
    pub const fn of(scene: &'a scene::Scene, content: &'a OverlayContent) -> Self {
        Self {
            view: &scene.view,
            clip: &scene.clip,
            content,
        }
    }
}

/// How an outlined edge draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeLook {
    Hovered,
    Selected,
    /// A whole part the application marks.
    Outline,
}

/// What the overlay layer tints and outlines on the model: faces as ranges of the indices of
/// [`OverlayContent::mesh`], edges by their index in [`Highlights::edge_mesh`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Highlights {
    pub hovered_faces: Vec<Range<u32>>,
    pub selected_faces: Vec<Range<u32>>,
    /// The faces of the previewed step, unless preview volumes show its material.
    pub previewed_faces: Vec<Range<u32>>,
    pub preview_subtracts: bool,
    /// Every face, dimmed while a sketch is edited.
    pub dimmed_faces: Vec<Range<u32>>,
    pub edges: Vec<(usize, EdgeLook)>,
    /// The edges are those of the model before the previewed draft, so they also show faded
    /// where the preview hides them.
    pub before_draft: bool,
}

impl Highlights {
    /// The highlights of `content`'s hover, selection and tool. While a sketch is edited the
    /// model only shows what the Project tool would project.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn of(content: &OverlayContent) -> Self {
        let state = &content.state;
        let mesh = &content.mesh;
        let spans = |keep: &dyn Fn(&PickableFace) -> bool| -> Vec<Range<u32>> {
            mesh.faces
                .iter()
                .filter(|f| keep(f))
                .map(|f| f.start as u32..(f.start + f.count) as u32)
                .collect()
        };
        if content.sketch.sketch.is_some() {
            let hovered = |name: &TopoName| state.view.hovered.as_ref() == Some(name);
            return Self {
                hovered_faces: spans(&|face| hovered(&face.name)),
                dimmed_faces: std::iter::once(0..mesh.mesh.indices.len() as u32).collect(),
                edges: (mesh.edges.iter().enumerate())
                    .filter(|(_, e)| hovered(&e.name))
                    .map(|(index, _)| (index, EdgeLook::Hovered))
                    .collect(),
                ..Self::default()
            };
        }
        let in_part = |name: &TopoName, parts: &[uuid::Uuid]| {
            name.tag == NameTag::Inserted && parts.contains(&name.step)
        };
        let hovered_part = state
            .view
            .hovered
            .as_ref()
            .and_then(|name| state.part_click_target(name));
        let is_selected =
            |name: &TopoName, fingerprint: &Fingerprint| state.is_selected(name, fingerprint);
        let (selected_body, hovered_body) = (
            body_index(mesh, state.inbox.selected_body.as_ref()),
            body_index(mesh, state.inbox.hovered_body.as_ref()),
        );
        // A thread lights as a whole, except while a preview shows what a draft makes of it.
        let drafting = content.before_draft.is_some();
        let face_selected = |face: &PickableFace| {
            let of = lit_as(content, face);
            is_selected(&of.name, &of.fingerprint)
                // The preview may have cut the picked wall into several strips.
                || drafting
                    && state.view.selected.iter().any(|p| p.name == face.name)
                || selected_body.is_some_and(|body| face_body(mesh, face) == Some(body))
        };
        let boxed = state.tools.box_drag.as_ref().map(|b| &b.picks);
        let is_hovered = |name: &TopoName, fingerprint: &Fingerprint| {
            (state.hover_is(name, fingerprint) && hovered_part.is_none())
                || boxed.is_some_and(|b| {
                    b.picks
                        .iter()
                        .any(|p| &p.name == name && &p.fingerprint == fingerprint)
                })
        };
        // Preview volumes show a tool step's material, so its faces stay untinted.
        let ghosted = mesh.preview.as_ref().is_some_and(|preview| {
            !preview.added.mesh.indices.is_empty() || !preview.removed.mesh.indices.is_empty()
        });
        let (previewed_faces, preview_subtracts) =
            state
                .inbox
                .preview
                .filter(|_| !ghosted)
                .map_or((Vec::new(), false), |(step, sub)| {
                    (
                        spans(&|face| face.name.step == step && !face_selected(face)),
                        sub,
                    )
                });
        let edge_mesh = content.before_draft.as_ref().unwrap_or(mesh);
        let edges = (edge_mesh.edges.iter().enumerate())
            .filter_map(|(index, edge)| {
                // A whole part shows as its outline so its shading stays readable.
                let look = if state.inbox.named.as_ref() == Some(&edge.name) {
                    EdgeLook::Hovered
                } else if is_selected(&edge.name, &edge.fingerprint)
                    || in_part(&edge.name, &state.view.selected_parts)
                    || edge
                        .adjacency
                        .iter()
                        .any(|face| state.inbox.picked_body_faces.contains(face))
                    || state.holds(&edge.name, &edge.fingerprint)
                {
                    EdgeLook::Selected
                } else if edge.name.tag == NameTag::Inserted
                    && state.inbox.outlined_parts.contains(&edge.name.step)
                {
                    EdgeLook::Outline
                } else if is_hovered(&edge.name, &edge.fingerprint)
                    || in_part(&edge.name, hovered_part.as_slice())
                    || edge
                        .adjacency
                        .iter()
                        .any(|face| state.view.hovered_body_faces.contains(face))
                    || boxed.is_some_and(|b| b.takes(&edge.name, &edge.fingerprint))
                {
                    EdgeLook::Hovered
                } else {
                    return None;
                };
                Some((index, look))
            })
            .collect();
        Self {
            selected_faces: spans(&face_selected),
            hovered_faces: spans(&|face| {
                let of = lit_as(content, face);
                (is_hovered(&of.name, &of.fingerprint)
                    || state.inbox.step_highlight == Some(face.name.step)
                    || hovered_body.is_some_and(|body| face_body(mesh, face) == Some(body)))
                    && !face_selected(face)
            }),
            previewed_faces,
            preview_subtracts,
            dimmed_faces: Vec::new(),
            edges,
            before_draft: content.before_draft.is_some(),
        }
    }

    /// The mesh whose edges [`Highlights::edges`] counts.
    #[must_use]
    pub fn edge_mesh<'a>(&self, content: &'a OverlayContent) -> &'a RichMesh {
        content
            .before_draft
            .as_deref()
            .filter(|_| self.before_draft)
            .unwrap_or(&content.mesh)
    }
}

/// The face whose hover and selection light `face`, the strip that stands for it on a thread picked as a whole.
fn lit_as<'a>(content: &'a OverlayContent, face: &'a PickableFace) -> &'a PickableFace {
    if content.before_draft.is_some() || !content.state.picks_whole_threads() {
        face
    } else {
        content.mesh.whole(face)
    }
}

/// The index the bodies of `mesh` give `body`, `None` for a body its model does not hold and
/// for the mesh of an assembly, whose bodies count the solids it places.
fn body_index(mesh: &RichMesh, body: Option<&modeling_module::body::BodyId>) -> Option<u32> {
    let model = &mesh.model.as_ref()?.0;
    if !model.occurrences.is_empty() {
        return None;
    }
    let index = model
        .shape_bodies()
        .iter()
        .position(|b| Some(&b.id) == body)?;
    u32::try_from(index).ok()
}

/// The body of `face` among those of `mesh`, read from the first corner of its triangles.
fn face_body(mesh: &RichMesh, face: &PickableFace) -> Option<u32> {
    let corner = *mesh
        .mesh
        .indices
        .get(face.start)
        .filter(|_| face.count > 0)?;
    mesh.bodies.get(corner as usize).copied()
}
