//! What the view asks of the application, waiting until the application takes it.

use super::axis_pick::AxisCandidate;
use super::manipulator::Moved;
use super::part_drag::PartDrag;
use super::picking::Ray;
use super::plane_pick::PlaneCandidate;
use super::state::SelectedPick;
use super::value_handle::ValueDragged;
use modeling_module::expression::Expression;
use modeling_module::operation::sketch::{OwnedShape, Point2D, SketchChange, SketchConstraint};
use modeling_module::persistent_data::{StepError, StepNote, StepWarning};
use modeling_module::topo::name::{CurveFragmentKey, TopoName};
use project::AttachmentId;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use uuid::Uuid;

/// A request from the view to the application.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewRequest {
    /// A sketch transaction a gesture produced, stamped with the sketch step it is for.
    SketchChange(Uuid, SketchChange),
    /// The formula typed for the size this new dimension of the sketch step holds.
    DimensionFormula(Uuid, Uuid, Expression),
    /// The drawing tool completed its shape, so the application returns to selection.
    ToolDone,
    /// Constraints completed by picking. The application clears `constraint_picks` and disarms once it writes them.
    Constraints(Vec<SketchConstraint>),
    /// The armed constraint rejected a pick.
    PickRejected,
    /// Why the armed tool can't take the curve a click hit.
    Refused(&'static str),
    /// A model edge or face clicked with the Project tool.
    Projection(SelectedPick),
    /// A click in the sketch, so the application can drop a glyph selection.
    SketchClick,
    /// Where a click landed in the sketch while its move dialog is open.
    SketchPlace(Point2D),
    /// The boundary of the region a click in the sketch picked.
    RegionClicked(Vec<CurveFragmentKey>),
    /// The polygon, fillet, pattern or text a double tap in sketch mode asks to open.
    OpenShape(OwnedShape),
    /// A Dimension placed by clicking empty canvas, with where its value sits.
    DimensionPlaced(Vec<SketchConstraint>, Point2D),
    /// A dimension pill pressed and released in place.
    DimensionClicked(Uuid),
    /// The plane clicked while choosing a plane.
    PlanePicked(PlaneCandidate),
    /// A click while choosing a plane hit none.
    PlaneMissed,
    /// The axis clicked while an axis field picks.
    AxisPicked(AxisCandidate),
    /// A face clicked in an edge field, with the edges it stands for.
    FaceEdgesPicked(SelectedPick, Vec<SelectedPick>),
    /// A face whose body the pick list chose, for the application to select.
    BodyPicked(TopoName),
    /// A face or edge of the part clicked while [`Inbox::part_picks`] takes the clicks.
    ///
    /// [`Inbox::part_picks`]: super::state::Inbox::part_picks
    PartClicked(TopoName),
    /// The pick list selected a part or an assembly, maybe the one selected before, for the
    /// application to show its row.
    PlacedPicked,
    /// A click of plain selection without Shift or Ctrl/Cmd, on something or on nothing, so the
    /// application drops what it selected itself and the view's selection stays alone. The
    /// Assembly workspace selects nothing of its own and leaves it unread, the outbox keeps one.
    SelectionReplaced,
    /// The step a double tap outside sketch mode asks to open.
    OpenStep(Uuid),
    /// The part a double tap asks to open while [`Inbox::placed_menu`] is set, as the instances
    /// from the shown assembly down to it.
    ///
    /// [`Inbox::placed_menu`]: super::state::Inbox::placed_menu
    OpenPlaced(Vec<Uuid>),
    /// The press that opened the menu of a part came up away from where it went down and on no
    /// entry of the pick list, for the application to run the action under it.
    PlacedMenuReleased,
    /// The placement the manipulator drag's last move produced.
    ManipulatorMoved(Moved),
    /// A lost or second finger dropped the drag of this instance, which goes back.
    ManipulatorDropped(Uuid),
    /// The value the handle drag's last move produced.
    ValueDragged(ValueDragged),
    /// A lost or second finger dropped the handle drag, until the application puts its value back.
    ValueDragDropped,
    /// The part drag the last release ended.
    PartDropped(Box<PartDrag>),
    /// A two-finger tap asks to undo.
    Undo,
    /// The ray of a click that hit nothing of the model, sketches and planes, with no drawing tool
    /// armed.
    Missed(Ray),
    /// The part around the one edited in place that such a click hit, as the instances down to it
    /// from the assembly on screen. It takes no pick, for the application to say so.
    AroundClicked(Vec<Uuid>),
    /// A click or tap stopped the animation.
    AnimationStopped,
}

/// The requests the view made since the application last took them, in the order it made them,
/// and what the last build reported to the application.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outbox {
    requests: Vec<ViewRequest>,
    /// Walk errors of the newest model, drawn or not yet, mirrored for the application.
    pub step_errors: Vec<StepError>,
    /// The constraints that over define the edited sketch, mirrored for the application.
    pub sketch_conflicts: Vec<Uuid>,
    /// Walk warnings of the newest model, mirrored for the application.
    pub step_warnings: Vec<StepWarning>,
    /// Walk notes of the newest model, mirrored for the application.
    pub step_notes: Vec<StepNote>,
    /// One face of each step in the last build, for picking steps from the timeline.
    pub step_faces: super::shared::Shared<Vec<SelectedPick>>,
    /// Parts of the last build with the part number of bodies, for the Parts panel.
    pub parts: Vec<(modeling_module::body::PartId, u32)>,
    /// Sketches whose curves cross too often to show their regions.
    pub regions_hidden: Vec<Uuid>,
    /// The edited sketch once the regions found last for it are any.
    pub closed_sketch: Option<Uuid>,
    /// What the shown sketches enclose, mirrored for the application.
    pub outlines: Outlines,
    /// The image files that don't decode, which only drawing them finds out.
    pub unread_images: UnreadImages,
}

/// Why image files don't decode, shared by the copies of a view's state as the renderer has only
/// one of them.
#[derive(Debug, Clone, Default)]
pub struct UnreadImages(Arc<Mutex<BTreeMap<AttachmentId, Arc<str>>>>);

// What the panels tell of an image never changes what the view draws.
impl PartialEq for UnreadImages {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl UnreadImages {
    /// Why `image` doesn't decode, `None` while nothing is wrong with it.
    #[must_use]
    pub fn reason(&self, image: AttachmentId) -> Option<Arc<str>> {
        let unread = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        unread.get(&image).cloned()
    }

    /// Replaces what is known by `unread`, `true` when that is something else.
    pub fn set(&self, unread: BTreeMap<AttachmentId, Arc<str>>) -> bool {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *known != unread;
        *known = unread;
        changed
    }
}

/// The outlines of the shown sketches, the edited one alone while one is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outlines {
    /// Whether any of the sketches encloses something.
    pub closed: bool,
    /// The sketches with curves that enclose nothing, in the order of their steps.
    pub open: Vec<OpenOutline>,
}

/// The loose ends of a sketch that encloses nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenOutline {
    pub sketch: Uuid,
    /// Where they lie in the world.
    pub ends: std::sync::Arc<[glam::Vec3]>,
    /// Whether its curves look like a shape meant to close, as opposed to a path.
    pub meant_closed: bool,
}

impl Outbox {
    /// Adds `request` after the waiting ones.
    pub fn push(&mut self, request: ViewRequest) {
        self.requests.push(request);
    }

    /// Puts `request` in place of the waiting requests of its kind, so at most one of them waits.
    pub fn replace(&mut self, request: ViewRequest) {
        let kind = std::mem::discriminant(&request);
        self.requests
            .retain(|waiting| std::mem::discriminant(waiting) != kind);
        self.requests.push(request);
    }

    /// Drops the waiting requests `kind` matches, returning whether any waited.
    pub fn withdraw(&mut self, kind: impl Fn(&ViewRequest) -> bool) -> bool {
        let before = self.requests.len();
        self.requests.retain(|waiting| !kind(waiting));
        self.requests.len() != before
    }

    /// Removes the waiting requests `pick` reads a value from and returns those values in order.
    pub fn take<T>(&mut self, mut pick: impl FnMut(&ViewRequest) -> Option<T>) -> Vec<T> {
        let mut taken = Vec::new();
        self.requests
            .retain(|request| pick(request).map(|value| taken.push(value)).is_none());
        taken
    }

    /// The parts clicked since, each by a face or edge of it.
    pub fn take_clicked_parts(&mut self) -> Vec<TopoName> {
        self.take(|request| match request {
            ViewRequest::PartClicked(name) => Some(name.clone()),
            _ => None,
        })
    }

    /// The waiting requests, oldest first.
    pub fn iter(&self) -> std::slice::Iter<'_, ViewRequest> {
        self.requests.iter()
    }
}

impl<'a> IntoIterator for &'a Outbox {
    type Item = &'a ViewRequest;
    type IntoIter = std::slice::Iter<'a, ViewRequest>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
