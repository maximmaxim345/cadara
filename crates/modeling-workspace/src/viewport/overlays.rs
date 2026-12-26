//! What the overlay layer draws over the surface of a frame, and all it reads to draw it.
//!
//! The surface renderer draws the [`scene::Scene`] of a frame. The overlay layer then draws
//! over it in the same pass, testing against the depth the surface renderer wrote by the
//! convention of [`scene::depth`]. Of the scene it reads the [`scene::View`], the
//! [`scene::Clip`] and the material of each body (an [`OverlayInput`]). Of the renderer that drew the surface it reads only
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

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use model_mesh::rich_mesh::{PickableEdge, PickableFace, RichMesh};
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};

pub use super::others_drafts::OthersGhost;
use super::reference_images::ImageDrawData;
use super::sketch_overlay::SketchDrawData;
use super::state::{ModelingViewportState, PickRole};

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
    /// The drafts other people have open in the model.
    pub others: OthersGhost,
}

/// Everything the overlay layer draws from, besides the depth of the surface.
#[derive(Debug, Clone, Copy)]
pub struct OverlayInput<'a> {
    pub view: &'a scene::View,
    /// The planes that cut the scene, which cut the overlays on the model too.
    pub clip: &'a scene::Clip,
    /// The material of each body, whose color a tint must stand out from.
    pub materials: &'a [Option<scene::Material>],
    pub content: &'a OverlayContent,
}

impl<'a> OverlayInput<'a> {
    /// The view, planes and materials of `scene` with `content`.
    #[must_use]
    pub fn of(scene: &'a scene::Scene, content: &'a OverlayContent) -> Self {
        Self {
            view: &scene.view,
            clip: &scene.clip,
            materials: &scene.materials,
            content,
        }
    }
}

/// How an outlined edge draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeLook {
    Hovered,
    Selected,
    /// A whole part the application marks, or what the open step keeps or follows.
    Outline,
}

impl EdgeLook {
    const fn of(role: PickRole) -> Self {
        match role {
            PickRole::Picked => Self::Selected,
            PickRole::Kept => Self::Outline,
        }
    }
}

/// The color of a selected face as sRGB.
pub(super) const SELECTED_TINT: [f32; 3] = [0.95, 0.60, 0.15];
/// The color of a hovered face as sRGB.
pub(super) const HOVER_TINT: [f32; 3] = [0.35, 0.55, 0.85];

/// How the faces of a whole body or a kept face light, softly enough that their shading stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyWash {
    Picked,
    /// On a body so close to the selected tint that a paler one marks it.
    PalePicked,
    Kept,
    /// On a body so close to the hover tint that a paler one marks it.
    PaleKept,
    /// A face kept on its own, stronger than a whole body.
    KeptFace,
}

/// Whether `tint` could pass for a lit or shaded face of `material`, by their distance as sRGB.
fn blends(tint: [f32; 3], material: &scene::Material) -> bool {
    const NEAR: f32 = 0.28;
    const DARKEST_SHADE: f32 = 0.6;
    let tint = glam::Vec3::from(tint);
    let color = glam::Vec3::from(
        materials::srgb8(material.look.base_color).map(|code| f32::from(code) / 255.0),
    );
    let shade = tint.dot(color) / color.length_squared().max(f32::EPSILON);
    (color * shade.clamp(DARKEST_SHADE, 1.0)).distance(tint) < NEAR
}

/// What the overlay layer tints and outlines on the model: faces as ranges of the indices of
/// [`OverlayContent::mesh`], edges by their index in [`Highlights::edge_mesh`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Highlights {
    pub hovered_faces: Vec<Range<u32>>,
    pub selected_faces: Vec<Range<u32>>,
    /// Hovered faces of bodies so close to the hover tint that a paler one marks them.
    pub pale_hovered_faces: Vec<Range<u32>>,
    /// Selected faces of bodies so close to the selected tint that a paler one marks them.
    pub pale_selected_faces: Vec<Range<u32>>,
    /// The faces of whole bodies and the kept faces, which are in none of the lists above.
    pub body_faces: Vec<(Range<u32>, BodyWash)>,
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
    /// The highlights of the hover, selection and tool of `input`'s content.
    #[must_use]
    pub fn of(input: &OverlayInput<'_>) -> Self {
        let mut highlights = Self::tinted(input.content);
        let mesh = &input.content.mesh;
        let blends_in = |tint: [f32; 3], faces: &Range<u32>| {
            let vertex = mesh.mesh.indices.get(faces.start as usize);
            vertex
                .and_then(|vertex| mesh.bodies.get(*vertex as usize))
                .and_then(|body| input.materials.get(*body as usize)?.as_ref())
                .is_some_and(|material| blends(tint, material))
        };
        highlights.pale_hovered_faces = highlights
            .hovered_faces
            .extract_if(.., |faces| blends_in(HOVER_TINT, faces))
            .collect();
        highlights.pale_selected_faces = highlights
            .selected_faces
            .extract_if(.., |faces| blends_in(SELECTED_TINT, faces))
            .collect();
        for (faces, wash) in &mut highlights.body_faces {
            *wash = match *wash {
                BodyWash::Picked if blends_in(SELECTED_TINT, faces) => BodyWash::PalePicked,
                BodyWash::Kept | BodyWash::KeptFace if blends_in(HOVER_TINT, faces) => {
                    BodyWash::PaleKept
                }
                wash => wash,
            };
        }
        highlights
    }

    /// The highlights of `content` before a look at the materials. While a sketch is edited the
    /// model only shows what the Project tool would project.
    #[allow(clippy::too_many_lines)]
    fn tinted(content: &OverlayContent) -> Self {
        let state = &content.state;
        let mesh = &content.mesh;
        let spans = |keep: &dyn Fn(&PickableFace) -> bool| -> Vec<Range<u32>> {
            mesh.faces
                .iter()
                .filter(|f| keep(f))
                .map(|f| f.start as u32..(f.start + f.count) as u32)
                .collect()
        };
        if let Some(picks) = state.inbox.part_picks.as_ref().filter(|p| !p.is_shut()) {
            return super::part_picks::part_highlights(picks, content);
        }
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
        let selected_parts: HashSet<_> = state.view.selected_parts.iter().copied().collect();
        let placed_part = |name: &TopoName| (name.tag == NameTag::Inserted).then_some(name.step);
        let hovered_part = state
            .view
            .hovered
            .as_ref()
            // The open pick list names the part beside its face.
            .filter(|_| state.tools.pick_list.is_none())
            .and_then(|name| state.part_click_target(name));
        let inside = |name: &TopoName, paths: &[Vec<uuid::Uuid>]| {
            paths.iter().any(|path| name.placed_by(path))
        };
        let hovered_body = body_index(mesh, state.inbox.hovered_body.as_ref());
        let selected_body = body_index(mesh, state.inbox.selected_body.as_ref());
        let step_bodies: Vec<(u32, PickRole)> = (state.inbox.step_bodies.iter())
            .filter_map(|(body, role)| Some((body_index(mesh, Some(body))?, *role)))
            .collect();
        let step_role = |face: &PickableFace| {
            let of = face_body(mesh, face)?;
            (step_bodies.iter()).find_map(|(body, role)| (*body == of).then_some(*role))
        };
        let step_pick = |name: &TopoName, fingerprint: &Fingerprint, model: Option<&_>| {
            (state.inbox.step_picks.on_model.iter()).find_map(|(pick, role)| {
                state.uses(pick, name, fingerprint, model).then_some(*role)
            })
        };
        let pick_role = |face: &PickableFace| {
            let of = lit_as(content, face);
            step_pick(&of.name, &of.fingerprint, mesh.model.as_ref())
        };
        let role = |face: &PickableFace| {
            let kept = pick_role(face).filter(|role| *role == PickRole::Kept);
            kept.or_else(|| step_role(face)).or_else(|| {
                (selected_body.is_some() && face_body(mesh, face) == selected_body)
                    .then_some(PickRole::Picked)
            })
        };
        // A thread lights as a whole, except while a preview shows what a draft makes of it.
        let drafting = content.before_draft.is_some();
        let face_selected = |face: &PickableFace| {
            let of = lit_as(content, face);
            pick_role(face).map_or_else(
                || {
                    // The selection holds every face of a body the step holds.
                    step_role(face).is_none()
                        && (state.is_selected(&of.name, &of.fingerprint, mesh.model.as_ref())
                            // The preview may have cut the picked wall into several strips.
                            || drafting
                                && state.view.selected.iter().any(|p| p.name == face.name))
                },
                |role| role == PickRole::Picked,
            )
        };
        let kept_faces: Vec<&PickableFace> = (mesh.faces.iter())
            .filter(|face| pick_role(face) == Some(PickRole::Kept))
            .collect();
        // The faces around an edge include those it only meets at a corner.
        let bounds_kept = |edge: &PickableEdge| {
            (kept_faces.iter())
                .any(|face| face.edges.contains(&edge.name) && edge.adjacency.contains(&face.name))
        };
        let outlined_bodies = (state.inbox.outlined_bodies.iter())
            .filter_map(|body| Some((body_index(mesh, Some(body))?, EdgeLook::Outline)));
        let lit_bodies: Vec<(HashSet<&TopoName>, EdgeLook)> = (step_bodies.iter())
            .map(|(body, role)| (*body, EdgeLook::of(*role)))
            .chain(selected_body.map(|body| (body, EdgeLook::Selected)))
            .chain(outlined_bodies)
            .map(|(body, look)| {
                let faces = mesh.faces.iter();
                let own = faces.filter(|face| face_body(mesh, face) == Some(body));
                (own.map(|face| &face.name).collect(), look)
            })
            .collect();
        // Bodies cut by one step can share the names of the cut faces, so an edge is of a body
        // only with two of its faces. A border two bodies share has three.
        let lit_as_body = |edge: &PickableEdge| {
            let least = edge.adjacency.len().clamp(1, 2);
            let own_of =
                |own: &HashSet<_>| edge.adjacency.iter().filter(|f| own.contains(f)).count();
            let body = lit_bodies.iter().find(|(own, _)| own_of(own) >= least);
            body.map(|(_, look)| *look)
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
        let edge_model = edge_mesh.model.as_ref();
        let edges = (edge_mesh.edges.iter().enumerate())
            .filter_map(|(index, edge)| {
                // A whole part shows as its outline so its shading stays readable.
                let look = if state.inbox.named.as_ref() == Some(&edge.name) {
                    EdgeLook::Hovered
                } else if let Some(role) = step_pick(&edge.name, &edge.fingerprint, edge_model) {
                    EdgeLook::of(role)
                } else if bounds_kept(edge) {
                    EdgeLook::Outline
                } else if state.is_selected(&edge.name, &edge.fingerprint, edge_model)
                    || placed_part(&edge.name).is_some_and(|part| selected_parts.contains(&part))
                    || inside(&edge.name, &state.view.selected_inside)
                    || edge
                        .adjacency
                        .iter()
                        .any(|face| state.inbox.picked_body_faces.contains(face))
                    || state.holds(&edge.name, &edge.fingerprint, edge_model)
                {
                    EdgeLook::Selected
                } else if let Some(look) = lit_as_body(edge) {
                    look
                } else if edge.name.tag == NameTag::Inserted
                    && state.inbox.outlined_parts.contains(&edge.name.step)
                {
                    EdgeLook::Outline
                } else if is_hovered(&edge.name, &edge.fingerprint)
                    || (hovered_part.is_some() && placed_part(&edge.name) == hovered_part)
                    || inside(&edge.name, state.view.hovered_inside.as_slice())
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
        let over_wash = state.inbox.pick_mode.picks_on_lit_bodies();
        let face_hovered = |face: &PickableFace| {
            let of = lit_as(content, face);
            (is_hovered(&of.name, &of.fingerprint)
                || state.inbox.step_highlight.contains(&face.name.step)
                || hovered_body.is_some_and(|body| face_body(mesh, face) == Some(body)))
                && !face_selected(face)
                && (role(face).is_none() || over_wash && pick_role(face).is_none())
        };
        Self {
            selected_faces: spans(&face_selected),
            hovered_faces: spans(&face_hovered),
            body_faces: (mesh.faces.iter())
                .filter(|face| !face_selected(face) && !face_hovered(face))
                .filter_map(|face| {
                    let wash = match role(face)? {
                        PickRole::Picked => BodyWash::Picked,
                        PickRole::Kept if pick_role(face).is_some() => BodyWash::KeptFace,
                        PickRole::Kept => BodyWash::Kept,
                    };
                    let span = face.start as u32..(face.start + face.count) as u32;
                    Some((span, wash))
                })
                .collect(),
            previewed_faces,
            preview_subtracts,
            edges,
            before_draft: content.before_draft.is_some(),
            ..Self::default()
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
pub(super) fn body_index(
    mesh: &RichMesh,
    body: Option<&modeling_module::body::BodyId>,
) -> Option<u32> {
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
pub(super) fn face_body(mesh: &RichMesh, face: &PickableFace) -> Option<u32> {
    let corner = *mesh
        .mesh
        .indices
        .get(face.start)
        .filter(|_| face.count > 0)?;
    mesh.bodies.get(corner as usize).copied()
}
