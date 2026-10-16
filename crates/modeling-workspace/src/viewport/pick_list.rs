//! The pick list: a press held in place lists everything under it, and
//! choosing an entry picks it like a click would.

use modeling_module::profile::RegionRef;
use modeling_module::topo::name::NameTag;
use uuid::Uuid;

use super::{
    model_picks::{apply_candidate, selected_pick},
    picking::{face_hit, near_edges, ray_triangle, screen_ray, PickHit},
    plane_pick::{plane_quads, PlaneCandidate},
    rich_mesh::RichMesh,
    sketch_picks::{curves_near, regions_under, VisibleSketch, CURVE_PICK_PX},
    state::{ModelingViewportState, PickMode},
};

/// How long a press stays in place before the pick list opens.
pub const HOLD: iced::time::Duration = iced::time::Duration::from_millis(400);

/// One pickable under the cursor that the pick list offers.
#[derive(Debug, Clone, PartialEq)]
pub enum PickCandidate {
    /// A face or edge of the model.
    Pick(PickHit),
    /// A region of a shown sketch, with the sketch step.
    Region(Uuid, RegionRef),
    /// A curve of a shown sketch, as sketch step and entity.
    Curve(Uuid, Uuid),
    Plane(PlaneCandidate),
}

/// The open pick list.
#[derive(Debug, Clone, PartialEq)]
pub struct PickList {
    /// Where the press was held, in window coordinates.
    pub at: iced::Point,
    pub candidates: Vec<PickCandidate>,
    /// The entry under the pointer, shown in the view.
    pub hovered: Option<usize>,
    bounds: iced::Rectangle,
}

/// A left press held in place, timed from the first frame after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    start: Option<iced::time::Instant>,
}

/// Whether a held press in this state opens the pick list.
const fn offered(state: &ModelingViewportState) -> bool {
    state.pick_list_offered
        && state.last_active_sketch.is_none()
        && matches!(
            state.pick_mode,
            PickMode::Normal
                | PickMode::Edges
                | PickMode::Faces
                | PickMode::Regions
                | PickMode::Curves
                | PickMode::Profiles
                | PickMode::Plane
        )
}

/// Starts timing a left press for the pick list.
pub(super) fn press(state: &mut ModelingViewportState) {
    state.hold = offered(state).then_some(Hold { start: None });
}

/// Advances a held press to `now`, opening the pick list once it lasts [`HOLD`].
pub(super) fn tick(
    state: &mut ModelingViewportState,
    now: iced::time::Instant,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    if state.dragging || !state.l_button_pressed {
        state.hold = None;
    }
    let Some(hold) = &mut state.hold else {
        return;
    };
    let start = *hold.start.get_or_insert(now);
    if now.duration_since(start) < HOLD {
        return;
    }
    state.hold = None;
    let Some(at) = state.press_position else {
        return;
    };
    if open(state, sketches, mesh, at, bounds) {
        // The release of the held press must not click.
        state.press_position = None;
    }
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
    state.pick_list = Some(PickList {
        at,
        candidates,
        hovered: None,
        bounds,
    });
    clear_hover(state);
    true
}

/// Clears the hover the list showed, and the held press whose release the list may have taken.
fn clear_hover(state: &mut ModelingViewportState) {
    state.l_button_pressed = false;
    state.hovered = None;
    state.hovered_region = None;
    state.hovered_curve = None;
    state.plane_hover = None;
    state.hovered_snap = None;
    state.hovered_snap_pick = None;
}

/// Everything under `at` the pick mode takes: edges near it, the face in
/// front, regions and curves of shown sketches, then planes, each nearest first.
#[must_use]
pub fn candidates(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    at: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<PickCandidate> {
    let camera = &state.camera;
    let clip = state.clip(mesh);
    let ray = screen_ray(camera, at, bounds);
    let mode = state.pick_mode;
    let mut out = Vec::new();
    if matches!(mode, PickMode::Normal | PickMode::Edges) {
        out.extend(
            near_edges(mesh, camera, at, bounds, clip)
                .into_iter()
                .map(|edge| PickCandidate::Pick(edge.hit)),
        );
    }
    // Only the face in front, which the cursor shows.
    let face = face_hit(mesh, &ray, clip);
    out.extend(match mode {
        PickMode::Normal | PickMode::Faces => face.map(PickCandidate::Pick),
        PickMode::Profiles => face.filter(|f| f.planar).map(PickCandidate::Pick),
        PickMode::Plane => face
            .filter(|f| f.planar)
            .map(|face| PickCandidate::Plane(PlaneCandidate::Face(Box::new(selected_pick(face))))),
        _ => None,
    });
    if matches!(
        mode,
        PickMode::Normal | PickMode::Regions | PickMode::Profiles
    ) {
        out.extend(
            regions_under(sketches, camera, at, bounds)
                .into_iter()
                .map(|(_, sketch, region)| PickCandidate::Region(sketch, region)),
        );
    }
    if matches!(mode, PickMode::Normal | PickMode::Curves) {
        out.extend(
            curves_near(sketches, camera, at, bounds, CURVE_PICK_PX, |_| true)
                .into_iter()
                .map(|(_, sketch, entity)| PickCandidate::Curve(sketch, entity)),
        );
    }
    if mode == PickMode::Plane {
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
    if mode != PickMode::Normal {
        out.retain(|c| !matches!(c, PickCandidate::Pick(hit) if hit.name.tag == NameTag::Inserted));
    }
    out
}

/// Shows entry `index` of the open pick list in the view, `None` for none.
pub fn hover(state: &mut ModelingViewportState, index: Option<usize>) {
    let Some(list) = &mut state.pick_list else {
        return;
    };
    list.hovered = index;
    let candidate = index.and_then(|i| list.candidates.get(i)).cloned();
    clear_hover(state);
    match candidate {
        Some(PickCandidate::Pick(hit)) => state.hovered = Some(hit.name),
        Some(PickCandidate::Region(sketch, region)) => {
            state.hovered_region = Some((sketch, region.boundary));
        }
        Some(PickCandidate::Curve(sketch, entity)) => {
            state.hovered_curve = Some((sketch, entity));
        }
        Some(PickCandidate::Plane(plane)) => {
            if let PlaneCandidate::Face(face) = &plane {
                state.hovered = Some(face.name.clone());
            }
            state.plane_hover = Some(plane);
        }
        None => {}
    }
}

/// Picks entry `index` of the open pick list like a click on it, and closes the list.
pub fn choose(state: &mut ModelingViewportState, index: usize) {
    let Some(list) = state.pick_list.take() else {
        return;
    };
    clear_hover(state);
    if let Some(candidate) = list.candidates.into_iter().nth(index) {
        apply_candidate(state, candidate, list.bounds);
    }
}

/// Closes the pick list without picking.
pub fn close(state: &mut ModelingViewportState) {
    if state.pick_list.take().is_some() {
        clear_hover(state);
    }
}
