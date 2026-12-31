//! Clicks that add whole parts to a set and take them out again, like the parts an export writes.

use iced::time::Instant;
use std::collections::BTreeSet;

use model_mesh::rich_mesh::RichMesh;
use modeling_module::body::BodyId;
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName};
use uuid::Uuid;

use super::gesture::{Gesture, GestureKind};
use super::navigation::{orbit, orbiting, pan, ORBIT_RATE};
use super::outbox::ViewRequest;
use super::overlays::{body_index, face_body, EdgeLook, Highlights, OverlayContent};
use super::picking::pick_within;
use super::state::ModelingViewportState;

/// The parts of the set, outlined in place of the selection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartPicks {
    pub bodies: Vec<BodyId>,
    pub instances: Vec<Uuid>,
    /// Whether clicks change the set.
    pub open: bool,
}

impl PartPicks {
    /// Whether it holds no part and takes none, so the selection behind it stays outlined.
    pub(super) const fn is_shut(&self) -> bool {
        !self.open && self.bodies.is_empty() && self.instances.is_empty()
    }

    /// Hands `picks` to the view, `None` giving the clicks back to its selection.
    pub fn show(viewport: &viewport::Viewport, picks: Option<Self>) {
        let state = viewport.state.plugin_state::<ModelingViewportState>();
        if state.is_some_and(|s| s.inbox.part_picks != picks) {
            viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.part_picks = picks);
        }
    }
}

/// A face or edge of the part under `position`, standing for the whole part.
fn part_at(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<TopoName> {
    let clip = state.clip(mesh);
    let radius = state.edge_pick_radius();
    let hit = pick_within(mesh, &state.view.camera, position, bounds, clip, radius)?;
    if hit.kind == SubshapeKind::Face || hit.name.tag == NameTag::Inserted {
        Some(hit.name)
    } else {
        hit.adjacency.into_iter().next()
    }
}

/// Lights the part under `position` while a click there changes the set.
pub(super) fn part_hover(
    state: &mut ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) {
    let over_view = state.view.pointer_free || state.view.pointer_touch;
    let open = state.inbox.part_picks.as_ref().is_some_and(|p| p.open);
    state.clear_hover();
    state.view.hovered = (over_view && open)
        .then(|| part_at(state, mesh, position, bounds))
        .flatten();
    state.view.cursor_position = position;
}

/// Takes the clicks and drags of `gesture` while the application picks parts, which leaves every
/// selection, handle and drawing tool alone. `false` for what it leaves to the view.
pub(super) fn part_gesture(
    state: &mut ModelingViewportState,
    gesture: &Gesture,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    now: Instant,
) -> bool {
    let Some(picks) = &state.inbox.part_picks else {
        return false;
    };
    let at = gesture.position;
    match gesture.kind {
        GestureKind::Tap | GestureKind::DoubleTap { .. } => {
            // The second click of a double click would only take back the first.
            let hit = (picks.open && gesture.kind == GestureKind::Tap)
                .then(|| part_at(state, mesh, at, bounds))
                .flatten();
            if let Some(hit) = hit {
                state.outbox.push(ViewRequest::PartClicked(hit));
            }
            state.view.press_position = None;
            state.view.dragging = false;
        }
        GestureKind::LongPress => {}
        GestureKind::DragStart { .. } | GestureKind::Drag => {
            let from = match gesture.kind {
                GestureKind::DragStart { from } => from,
                _ => state.view.cursor_position,
            };
            if gesture.modifiers.shift() {
                let start = (!orbiting(state)).then_some(from);
                orbit(state, at - from, ORBIT_RATE, start, mesh, bounds, now);
            } else {
                pan(state, at - from, bounds);
            }
            state.view.dragging = true;
        }
        _ => return false,
    }
    state.view.cursor_position = at;
    true
}

/// The outlines of the picked parts and of the one under the pointer or its row.
pub(super) fn part_highlights(picks: &PartPicks, content: &OverlayContent) -> Highlights {
    let state = &content.state;
    let mesh = &content.mesh;
    let picked: Vec<u32> = picks
        .bodies
        .iter()
        .filter_map(|body| body_index(mesh, Some(body)))
        .collect();
    let hovered = state.view.hovered.as_ref();
    let hovered_body = hovered
        .and_then(|name| mesh.faces.iter().find(|face| face.name == *name))
        .and_then(|face| face_body(mesh, face))
        .or_else(|| body_index(mesh, state.inbox.hovered_body.as_ref()));
    let hovered_instance = hovered
        .filter(|name| name.tag == NameTag::Inserted)
        .map(|name| name.step);
    let faces_of = |bodies: &[u32]| -> BTreeSet<&TopoName> {
        mesh.faces
            .iter()
            .filter(|face| face_body(mesh, face).is_some_and(|body| bodies.contains(&body)))
            .map(|face| &face.name)
            .collect()
    };
    let (picked_faces, hovered_faces) = (faces_of(&picked), faces_of(hovered_body.as_slice()));
    let edge_mesh = content.before_draft.as_ref().unwrap_or(mesh);
    let edges = (edge_mesh.edges.iter().enumerate())
        .filter_map(|(index, edge)| {
            let instance = (edge.name.tag == NameTag::Inserted).then_some(edge.name.step);
            let bounds = |faces: &BTreeSet<&TopoName>| {
                instance.is_none() && edge.adjacency.iter().any(|face| faces.contains(&*face))
            };
            let look = if instance.is_some_and(|id| picks.instances.contains(&id))
                || bounds(&picked_faces)
            {
                EdgeLook::Selected
            } else if (instance.is_some() && instance == hovered_instance) || bounds(&hovered_faces)
            {
                EdgeLook::Hovered
            } else {
                return None;
            };
            Some((index, look))
        })
        .collect();
    Highlights {
        // The tint tells a picked part answers the pointer too.
        hovered_faces: mesh
            .faces
            .iter()
            .filter(|face| {
                if face.name.tag == NameTag::Inserted {
                    hovered_instance == Some(face.name.step)
                } else {
                    hovered_body.is_some() && face_body(mesh, face) == hovered_body
                }
            })
            .map(|face| face.start as u32..(face.start + face.count) as u32)
            .collect(),
        edges,
        before_draft: content.before_draft.is_some(),
        ..Highlights::default()
    }
}
