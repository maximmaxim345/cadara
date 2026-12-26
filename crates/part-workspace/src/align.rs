//! The Type Align of the Move dialog: its From and To fields (`docs/specs/align.md`).

use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::body::Body;
use modeling_module::operation::move_body::{default_pivot, Align, AlignPick, AlignTo, MoveBody};
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::{ModelingViewportState, SelectedPick, SnapPick};
use uuid::Uuid;

/// The Type of the Move dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveType {
    Free,
    Align,
}

pub fn align_of(operation: &ModelingOperation) -> Option<&Align> {
    match operation {
        ModelingOperation::Move(m) => m.align.as_deref(),
        _ => None,
    }
}

pub fn align_of_mut(operation: &mut ModelingOperation) -> Option<&mut Align> {
    match operation {
        ModelingOperation::Move(m) => m.align.as_deref_mut(),
        _ => None,
    }
}

/// The plane To holds, `None` on a snap.
pub const fn to_plane(align: &Align) -> Option<&SketchPlane> {
    match &align.to {
        Some(AlignTo::Plane(plane)) => Some(plane),
        _ => None,
    }
}

/// The step that made the picked geometry.
fn source(pick: &AlignPick) -> Option<Uuid> {
    pick.references().first().map(|r| r.name.step)
}

/// Puts `change` into `align`. Picks that lay the axis of a round face on something set Flip
/// once so the body makes the smaller turn on `model`, and Flip goes back off when the axis goes.
pub fn repick(align: &mut Align, model: Option<&BuiltModel>, change: impl FnOnce(&mut Align)) {
    let before = (align.from.clone(), align.to.clone());
    let took_axis = align.takes_axis();
    change(align);
    if (&before.0, &before.1) == (&align.from, &align.to) {
        return;
    }
    if align.takes_axis() {
        align.flip = model.is_some_and(|model| align.turns_less_flipped(model));
    } else if took_axis {
        align.flip = false;
    }
}

/// The Align pick a selected face or edge stands for: the middle of a flat face, the center of a
/// round edge on the flat face it bounds, or the end of a round face nearest to `at` where it was
/// clicked, else the middle of its axis.
fn of_selected(
    pick: &SelectedPick,
    at: Option<glam::Vec3>,
    model: &BuiltModel,
) -> Option<AlignPick> {
    let reference = pick.reference();
    let picks = match pick.kind {
        SubshapeKind::Edge => {
            let (on, _) = model.circle_seat(&reference)?;
            vec![(SnapGeometry::CircleCenter(reference), Some(on))]
        }
        SubshapeKind::Face => {
            let end = at.and_then(|at| model.cylinder_end_near(&reference, at.as_dvec3().into()));
            [
                Some(SnapGeometry::FaceCenter(reference.clone())),
                end,
                Some(SnapGeometry::CylinderAxis(reference)),
            ]
            .into_iter()
            .flatten()
            .map(|at| (at, None))
            .collect()
        }
        SubshapeKind::Vertex => return None,
    };
    picks
        .into_iter()
        .map(|(at, on)| AlignPick::new(at, on, &model.names, &model.shape))
        .find(|p| p.frame(&model.names, &model.shape).is_ok())
}

/// Takes the snap clicked last, else the selected face or edge clicked first or `last` among those
/// `fits` takes, and keeps only it picked in `state`.
fn take(
    state: &mut ModelingViewportState,
    model: &BuiltModel,
    last: bool,
    fits: impl Fn(&AlignPick) -> bool,
) -> Option<AlignPick> {
    if let Some(snap) = state.view.picked_snaps.pop() {
        let pick = snap.align_pick(model);
        state.view.picked_snaps = pick.iter().map(|_| snap.clone()).collect();
        return pick;
    }
    let mut selected: Vec<_> = state.view.in_pick_order().collect();
    if last {
        selected.reverse();
    }
    let (selected, pick) = selected.into_iter().find_map(|(selected, at)| {
        let pick = of_selected(selected, at, model).filter(&fits)?;
        Some((selected.clone(), pick))
    })?;
    state.view.selected.retain(|p| *p == selected);
    Some(pick)
}

fn put_body(m: &mut MoveBody, body: &Body) {
    m.pivot = default_pivot(&body.shape).unwrap_or(m.pivot);
    m.body = Some(body.id.clone());
}

/// Reads From out of the view, the face or edge selected first, filling an empty Body with the body it lies on.
pub fn read_from(m: &mut MoveBody, state: &mut ModelingViewportState, model: &BuiltModel) {
    let Some(from) = take(state, model, false, |_| true) else {
        return;
    };
    if m.body.is_none() {
        if let Some(body) = model.body_of_align_pick(&from) {
            put_body(m, body);
        }
    }
    if let Some(align) = &mut m.align {
        repick(align, Some(model), |align| align.from = Some(from));
    }
}

/// Reads To out of the view. A selection made before the tool gives a face or edge of another
/// body than the one that moves, else a datum plane.
pub fn read_to(m: &mut MoveBody, state: &mut ModelingViewportState, model: &BuiltModel) {
    let moving = m.body.clone();
    let elsewhere = |pick: &AlignPick| {
        model
            .body_of_align_pick(pick)
            .is_some_and(|body| Some(&body.id) != moving.as_ref())
    };
    let Some(align) = &mut m.align else {
        return;
    };
    if let Some(to) = take(state, model, true, elsewhere) {
        state.view.selected_datums.clear();
        repick(align, Some(model), |align| {
            align.to = Some(AlignTo::Snap(Box::new(to)));
        });
        return;
    }
    state.view.selected.clear();
    state.view.selected_datums.truncate(1);
    if let Some(datum) = state.view.selected_datums.first() {
        let datum = AlignTo::Plane(SketchPlane::Datum(*datum));
        repick(align, Some(model), |align| align.to = Some(datum));
    }
}

/// Shows what From or To holds as a viewport pick.
pub fn seed(
    field: PickField,
    align: &Align,
    state: &mut ModelingViewportState,
    model: &BuiltModel,
) {
    let shown = |pick: &AlignPick| SnapPick::of_align(pick, model).into_iter().collect();
    match (field, &align.from, &align.to) {
        (PickField::AlignFrom, Some(from), _) => state.view.picked_snaps = shown(from),
        (PickField::AlignTo, _, Some(AlignTo::Snap(to))) => state.view.picked_snaps = shown(to),
        (PickField::AlignTo, _, Some(AlignTo::Plane(SketchPlane::World(plane)))) => {
            state.inbox.held_plane = Some(PlaneCandidate::World(*plane));
        }
        (PickField::AlignTo, _, Some(AlignTo::Plane(SketchPlane::Datum(id)))) => {
            state.inbox.held_plane = Some(PlaneCandidate::Datum(*id));
        }
        _ => {}
    }
}

/// The field picking goes on to after a pick into `field`, `None` when all are filled or From
/// lies off the body.
pub fn next_field(field: PickField, m: &MoveBody, model: &BuiltModel) -> Option<PickField> {
    let align = m.align.as_ref()?;
    match field {
        PickField::MoveBody if align.from.is_none() => Some(PickField::AlignFrom),
        PickField::AlignFrom if align.to.is_none() => {
            let on = model.body_of_align_pick(align.from.as_ref()?)?;
            (Some(&on.id) == m.body.as_ref()).then_some(PickField::AlignTo)
        }
        _ => None,
    }
}

/// What From or To holds without the name of the step it lies on.
pub fn summary(field: PickField, align: &Align) -> Option<String> {
    let snap = |pick: &AlignPick| pick.at.label().to_owned();
    match (field, &align.to) {
        (PickField::AlignFrom, _) => align.from.as_ref().map(snap),
        (PickField::AlignTo, Some(AlignTo::Snap(to))) => Some(snap(to)),
        (PickField::AlignTo, Some(AlignTo::Plane(SketchPlane::World(plane)))) => {
            Some(format!("{plane:?} plane"))
        }
        (PickField::AlignTo, Some(AlignTo::Plane(_))) => Some("Datum plane".into()),
        _ => None,
    }
}

impl PartWorkspace {
    /// What From or To of the drafted Align shows, with the step it lies on.
    pub(crate) fn align_summary(
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &ModelingOperation,
    ) -> Option<String> {
        let align = align_of(operation)?;
        let pick = match (field, &align.to) {
            (PickField::AlignFrom, _) => align.from.as_ref()?,
            (_, Some(AlignTo::Snap(to))) => to,
            (_, Some(AlignTo::Plane(plane))) => return Some(Self::sketch_plane_label(cx, plane)),
            (_, None) => return None,
        };
        let at = summary(field, align)?;
        let step = source(pick).and_then(|id| Self::steps(cx).into_iter().find(|s| s.id == id));
        Some(match step {
            Some(step) => format!("{}: {at}", step.name),
            None => at,
        })
    }

    /// Whether the build seated the pin of the Align `step` in its hole, `None` when no pick is
    /// the end of a cylinder or To is a plane.
    pub(crate) fn seat_note(cx: &ViewCx<'_>, step: &Step) -> Option<String> {
        align_of(&step.operation)?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let mut notes = state.outbox.step_notes.iter();
        notes
            .find(|note| note.step == step.id)
            .map(|note| note.text(Self::units(cx)))
    }

    /// Switches the drafted move's Type and picks into its first empty field. The numbers of a
    /// Free move stay, the picks of an Align go.
    pub(crate) fn set_move_type(&mut self, cx: &mut Cx<'_>, kind: MoveType) {
        let mut switched = None;
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Move(m) = op {
                if m.align.is_some() != (kind == MoveType::Align) {
                    m.align = (kind == MoveType::Align).then(Box::default);
                    switched = Some(op.clone());
                }
            }
        });
        let Some(operation) = switched else {
            return;
        };
        self.deactivate_field(cx);
        self.load_numbers();
        if let Some(field) = PickField::opening(&operation) {
            self.activate_field(cx, field);
        }
    }

    /// The rows of the Move dialog under its Type while it aligns.
    pub(crate) fn align_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        step: &Step,
        align: &Align,
    ) -> iced::Element<'a, Message> {
        use crate::params::DraftMessage;
        let operation = &step.operation;
        let seating = Self::seat_note(cx, step).map(|note| {
            iced::widget::text(note)
                .size(icara::theme::TEXT_ROW)
                .color(icara::theme::DIMMED_INK)
        });
        iced::widget::column![
            self.pick_field(cx, PickField::MoveBody, operation),
            self.pick_field(cx, PickField::AlignFrom, operation),
            self.pick_field(cx, PickField::AlignTo, operation),
            Self::origin_plane_buttons(to_plane(align), DraftMessage::SetAlignPlane),
            iced::widget::row![
                self.number_fields(cx, operation),
                iced::widget::row![
                    icara::segment_button(
                        "Flip",
                        align.flip,
                        Some(Message::Draft(DraftMessage::FlipAlign)),
                    ),
                    seating,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
            ]
            .spacing(8),
        ]
        .spacing(3)
        .into()
    }
}
