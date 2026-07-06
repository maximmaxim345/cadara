use super::camera::Camera;
use modeling_module::operation::sketch::{Point2D, SketchChange};
use modeling_module::topo::name::{Fingerprint, SubshapeKind, TopoName};
use std::collections::BTreeSet;
use uuid::Uuid;

/// One selected pickable: the semantic name plus the picked fragment's
/// fingerprint, enough to build a `TopoRef` later without re-querying the mesh.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SelectedPick {
    pub name: TopoName,
    pub kind: SubshapeKind,
    pub fingerprint: Fingerprint,
}

/// Interactive state of the modeling viewport plugin.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct ModelingViewportState {
    pub l_button_pressed: bool,
    pub r_button_pressed: bool,
    pub cursor_position: iced::Point,
    pub camera: Camera,
    pub hovered: Option<TopoName>,
    pub selected: BTreeSet<SelectedPick>,
    /// True while the left button moved between press and release
    /// (drag = camera, click = pick).
    pub dragging: bool,
    /// Sketch transactions produced by viewport gestures, drained by the app.
    /// Each change is stamped with the sketch step it was produced for, so a
    /// sketch switch between gesture and drain cannot misapply changes.
    pub pending_changes: Vec<(Uuid, SketchChange)>,
    /// Preview point positions while dragging, consumed by the overlay.
    pub drag_preview: Vec<(Uuid, Point2D)>,
    /// Sketch that was active on the previous update, drives camera flips.
    pub last_active_sketch: Option<Uuid>,
}
