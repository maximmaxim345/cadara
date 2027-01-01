//! The pick list: a long press lists everything under it, and choosing an
//! entry picks it like a click would.

use modeling_module::profile::RegionRef;
use modeling_module::topo::name::{NameTag, SubshapeKind};
use occara::shape::Shape;
use uuid::Uuid;

use super::{
    model_picks::{apply_candidate, face_edges, selected_pick},
    outbox::ViewRequest,
    picking::{edge_beside, face_hit, near_edges, ray_triangle, screen_ray, PickHit},
    plane_pick::{plane_quads, PlaneCandidate},
    sketch_picks::{curves_near, point_hit, regions_under, VisibleSketch, CURVE_PICK_PX},
    state::{ModelingViewportState, PickMode, SelectedPick},
};
use model_mesh::rich_mesh::RichMesh;

/// One pickable under the cursor that the pick list offers.
#[derive(Debug, Clone, PartialEq)]
pub enum PickCandidate {
    /// A face or edge of the model.
    Pick(PickHit),
    /// A face in an edge field, standing for the edges it picks.
    FaceEdges(PickHit, Vec<SelectedPick>),
    /// The body of a face, as the face it lies under.
    Body(PickHit),
    /// What an instance places as a whole, or a part or assembly inside a placed one, as the
    /// instances from the shown assembly down to it.
    Placed(Vec<Uuid>),
    /// A region of a shown sketch, with the sketch step.
    Region(Uuid, RegionRef),
    /// A curve of a shown sketch, as sketch step and entity.
    Curve(Uuid, Uuid),
    /// A point of a shown sketch, as sketch step and point.
    Point(Uuid, Uuid),
    Plane(PlaneCandidate),
}

impl PickCandidate {
    /// The step a double tap on it opens: the one that made a face, the sketch of a region, curve or point, a datum's own.
    #[must_use]
    pub fn step(&self) -> Option<Uuid> {
        match self {
            Self::Pick(hit) | Self::FaceEdges(hit, _)
                if hit.kind == SubshapeKind::Face && hit.name.tag != NameTag::Inserted =>
            {
                Some(hit.thread.unwrap_or(hit.name.step))
            }
            Self::Region(step, _)
            | Self::Curve(step, _)
            | Self::Point(step, _)
            | Self::Plane(PlaneCandidate::Datum(step)) => Some(*step),
            Self::Pick(_)
            | Self::FaceEdges(..)
            | Self::Body(_)
            | Self::Placed(_)
            | Self::Plane(_) => None,
        }
    }
}

/// The open pick list.
#[derive(Debug, Clone, PartialEq)]
pub struct PickList {
    /// Where the press was held, in window coordinates.
    pub at: iced::Point,
    pub candidates: Vec<PickCandidate>,
    /// The entry under the pointer, shown in the view.
    pub hovered: Option<usize>,
    /// A finger held the press.
    pub touch: bool,
    /// Whether the press that opened the list is still down, so its release picks the hovered entry.
    pub held: bool,
    /// The part whose menu holds the list, as the instances from the shown assembly down to it,
    /// `None` for the list alone.
    pub about: Option<Vec<Uuid>>,
    bounds: iced::Rectangle,
}

/// Whether a held press in this state opens the pick list.
pub(super) fn offered(state: &ModelingViewportState) -> bool {
    state.inbox.pick_list_offered
        && state.view.last_active_sketch.is_none()
        && matches!(
            state.inbox.pick_mode,
            PickMode::Normal
                | PickMode::Edges
                | PickMode::Rim
                | PickMode::Faces
                | PickMode::FacesOrDatums
                | PickMode::Regions
                | PickMode::Sections
                | PickMode::Curves
                | PickMode::CurvesAndEdges
                | PickMode::Profiles
                | PickMode::Plane
                | PickMode::PlanesOrFaces
                | PickMode::Measure
        )
}

/// Opens the pick list at `at` when more than one pickable lies under it,
/// returning whether it opened. A held press on a single one stays a click.
pub fn open(
    state: &mut ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    at: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let candidates = candidates(state, sketches, mesh, at, bounds);
    if candidates.len() < 2 {
        return false;
    }
    let about = placed_under(state, &candidates);
    state.tools.pick_list = Some(PickList {
        at,
        candidates,
        hovered: None,
        touch: state.view.pointer_touch,
        held: state.view.recognizer.holding(),
        about,
        bounds,
    });
    hover(state, None);
    true
}

/// The part among `candidates` a double tap opens and a menu is about, the one a click takes,
/// `None` where the application takes neither.
pub(super) fn placed_under(
    state: &ModelingViewportState,
    candidates: &[PickCandidate],
) -> Option<Vec<Uuid>> {
    if !state.inbox.placed_menu || state.inbox.pick_mode != PickMode::Normal {
        return None;
    }
    candidates.iter().find_map(|candidate| match candidate {
        PickCandidate::Placed(path) => Some(path.clone()),
        _ => None,
    })
}

/// Clears the hover the list showed.
fn clear_hover(state: &mut ModelingViewportState) {
    state.view.hovered = None;
    state.view.hovered_piece = None;
    state.view.hovered_body_faces.clear();
    state.view.hovered_inside = None;
    state.view.hovered_region = None;
    state.view.hovered_curve = None;
    state.view.plane_hover = None;
    state.view.hovered_snap = None;
    state.view.hovered_snap_pick = None;
}

/// Everything under `at` the pick mode takes, each nearest first.
///
/// Edges near it, the face in front and in plain selection and Measure its
/// body, or the part a click takes there, the one placing that face and each
/// assembly around them, a point a loft takes, regions and curves of shown sketches, then planes (only shown datums
/// in plain selection, Measure and [`PickMode::FacesOrDatums`]).
#[must_use]
#[allow(clippy::too_many_lines, reason = "one block per kind of candidate")]
pub fn candidates(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    at: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<PickCandidate> {
    let camera = &state.view.camera;
    let clip = state.clip(mesh);
    let radius = state.edge_pick_radius();
    let ray = screen_ray(camera, at, bounds);
    let mode = state.inbox.pick_mode;
    let whole = |hit| state.whole_thread(mesh, hit);
    let mut out = Vec::new();
    let mut thread = None;
    if matches!(
        mode,
        PickMode::Normal
            | PickMode::Edges
            | PickMode::CurvesAndEdges
            | PickMode::Rim
            | PickMode::Measure
    ) {
        let edges = near_edges(mesh, camera, at, bounds, clip, radius);
        let hits = edges.into_iter().map(|edge| whole(edge.hit));
        let (edges, threads): (Vec<_>, Vec<_>) =
            hits.partition(|hit| hit.kind == SubshapeKind::Edge);
        thread = threads.into_iter().next();
        out.extend(edges.into_iter().map(PickCandidate::Pick));
    }
    // Only the face in front, which the cursor shows, after the thread it is just beside.
    let face = face_hit(mesh, &ray, clip);
    let placed = if matches!(mode, PickMode::Normal | PickMode::Measure) {
        let edge = edge_beside(mesh, camera, at, bounds, clip, radius, face.as_ref());
        placed_around(edge.map(|edge| edge.hit).iter().chain(&face))
    } else {
        Vec::new()
    };
    let face = face.map(whole);
    let same = |a: &PickHit, b: &PickHit| a.name == b.name && a.fingerprint == b.fingerprint;
    let thread = thread.filter(|thread| face.as_ref().is_none_or(|face| !same(thread, face)));
    out.extend(match mode {
        PickMode::Normal | PickMode::Measure => (thread.into_iter())
            .chain(face)
            .flat_map(|face| {
                let body =
                    (face.name.tag != NameTag::Inserted).then(|| PickCandidate::Body(face.clone()));
                std::iter::once(PickCandidate::Pick(face)).chain(body)
            })
            .chain(placed)
            .collect(),
        PickMode::Faces | PickMode::FacesOrDatums => {
            face.map(PickCandidate::Pick).into_iter().collect()
        }
        PickMode::Edges => face
            .filter(|_| !state.inbox.single_edges)
            .and_then(|face| {
                Some(PickCandidate::FaceEdges(
                    face.clone(),
                    face_edges(mesh, &face)?,
                ))
            })
            .into_iter()
            .collect(),
        PickMode::Profiles | PickMode::Rim => face
            .filter(|f| f.planar)
            .map(PickCandidate::Pick)
            .into_iter()
            .collect(),
        PickMode::Plane | PickMode::PlanesOrFaces => face
            .filter(|f| mode.takes_face(f.planar))
            .map(|face| PickCandidate::Plane(PlaneCandidate::Face(Box::new(selected_pick(face)))))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    });
    if mode == PickMode::Sections {
        let point = point_hit(sketches, camera, at, bounds, |sketch, point| {
            sketch.takes_section(state, point)
        });
        out.extend(point.map(|(sketch, point)| PickCandidate::Point(sketch, point)));
    }
    if matches!(
        mode,
        PickMode::Normal | PickMode::Regions | PickMode::Sections | PickMode::Profiles
    ) {
        out.extend(
            regions_under(sketches, camera, at, bounds)
                .into_iter()
                .map(|(_, sketch, region)| PickCandidate::Region(sketch, region)),
        );
    }
    if matches!(
        mode,
        PickMode::Normal | PickMode::Curves | PickMode::CurvesAndEdges
    ) {
        out.extend(
            curves_near(sketches, camera, at, bounds, CURVE_PICK_PX, |_| true)
                .into_iter()
                .map(|(_, sketch, entity)| PickCandidate::Curve(sketch, entity)),
        );
    }
    if matches!(
        mode,
        PickMode::Normal | PickMode::Measure | PickMode::FacesOrDatums
    ) {
        out.extend(
            super::plane_pick::datums_at(state, mesh, at, bounds)
                .into_iter()
                .map(|id| PickCandidate::Plane(PlaneCandidate::Datum(id))),
        );
    }
    if mode.picks_planes() {
        let mut planes: Vec<(f32, PlaneCandidate)> = plane_quads(state, mesh)
            .into_iter()
            .filter_map(|(candidate, q)| {
                let t = ray_triangle(&ray, q[0], q[1], q[2])
                    .or_else(|| ray_triangle(&ray, q[0], q[2], q[3]))?;
                Some((t, candidate))
            })
            .collect();
        planes.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(planes.into_iter().map(|(_, c)| PickCandidate::Plane(c)));
    }
    // Features only take the own body, like a click.
    if !matches!(mode, PickMode::Normal | PickMode::Measure) {
        out.retain(|c| {
            !matches!(c, PickCandidate::Pick(hit) | PickCandidate::FaceEdges(hit, _)
                if hit.name.tag == NameTag::Inserted)
        });
    }
    out
}

/// The part placing each of `hits` and the assemblies around it, the innermost first.
fn placed_around<'a>(hits: impl Iterator<Item = &'a PickHit>) -> Vec<PickCandidate> {
    let mut placed = Vec::new();
    for hit in hits {
        let path: Vec<Uuid> = hit.name.instances().collect();
        for depth in (1..=path.len()).rev() {
            let around = PickCandidate::Placed(path[..depth].to_vec());
            if !placed.contains(&around) {
                placed.push(around);
            }
        }
    }
    placed
}

/// Shows entry `index` of the open pick list in the view, `None` for none or the part whose menu
/// holds the list.
pub fn hover(state: &mut ModelingViewportState, index: Option<usize>) {
    let Some(list) = &mut state.tools.pick_list else {
        return;
    };
    list.hovered = index;
    let candidate = index
        .and_then(|i| list.candidates.get(i))
        .cloned()
        .or_else(|| list.about.clone().map(PickCandidate::Placed));
    clear_hover(state);
    match candidate {
        Some(PickCandidate::Pick(hit) | PickCandidate::FaceEdges(hit, _)) => {
            state.view.hovered_piece = Some((hit.name.clone(), hit.fingerprint));
            state.view.hovered = Some(hit.name);
        }
        Some(PickCandidate::Body(hit)) => {
            state.view.hovered_body_faces = state.view.model.as_ref().map_or_default(|model| {
                let model = &model.0;
                model.body_of_face(&hit.name).map_or_default(|body| {
                    body.shape
                        .faces()
                        .filter_map(|face| model.names.name_of(&Shape::from_face(&face)).cloned())
                        .collect()
                })
            });
        }
        Some(PickCandidate::Placed(path)) => state.view.hovered_inside = Some(path),
        Some(PickCandidate::Region(sketch, region)) => {
            state.view.hovered_region = Some((sketch, region.boundary));
        }
        Some(PickCandidate::Curve(sketch, entity)) => {
            state.view.hovered_curve = Some((sketch, entity));
        }
        Some(PickCandidate::Plane(plane)) => {
            if let PlaneCandidate::Face(face) = &plane {
                state.view.hovered_piece = Some((face.name.clone(), face.fingerprint));
                state.view.hovered = Some(face.name.clone());
            }
            state.view.plane_hover = Some(plane);
        }
        Some(PickCandidate::Point(..)) | None => {}
    }
}

/// Picks entry `index` of the open pick list like a click on it, and closes the list.
pub fn choose(state: &mut ModelingViewportState, index: usize) {
    let Some(list) = state.tools.pick_list.take() else {
        return;
    };
    clear_hover(state);
    if let Some(candidate) = list.candidates.into_iter().nth(index) {
        apply_candidate(state, candidate, list.bounds);
    }
}

/// How far from where it went down a press lets go of an entry of a part's menu, which may open
/// under a finger, in logical pixels.
const MENU_TRAVEL_PX: f32 = 12.0;

/// The press that opened the list came up: picks the entry it was released on, like Fusion.
pub fn release(state: &mut ModelingViewportState) {
    let at = state.view.cursor_position;
    let Some(list) = &mut state.tools.pick_list else {
        return;
    };
    if !std::mem::take(&mut list.held) {
        return;
    }
    if list.about.is_some() && at.distance(list.at) < MENU_TRAVEL_PX {
        return;
    }
    if let Some(index) = list.hovered {
        choose(state, index);
    } else if list.about.is_some() {
        state.outbox.replace(ViewRequest::PlacedMenuReleased);
    }
}

/// Closes the pick list without picking.
pub fn close(state: &mut ModelingViewportState) {
    if state.tools.pick_list.take().is_some() {
        clear_hover(state);
    }
}
