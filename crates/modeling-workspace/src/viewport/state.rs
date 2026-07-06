use super::camera::Camera;
use modeling_module::topo::name::{Fingerprint, SubshapeKind, TopoName};
use std::collections::BTreeSet;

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
}
