//! The sets of a Fillet with several radii: their rows in the dialog, adding and removing them,
//! moving an edge from one set to another, and a radius that changes along its edge.

use crate::draft::DraftBatch;
use crate::numbers::{Input, Number};
use crate::params::DraftMessage;
use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::fillet::{ChainEnd, EndRadius, Fillet};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::tool::fillet;
use modeling_module::tool::inputs::StepInput;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

/// The Edges field of every set of `fillet`, in order.
pub fn fields(fillet: &Fillet) -> Vec<PickField> {
    let inputs = fillet::inputs(fillet).into_iter();
    inputs
        .map(|input| PickField::of(StepInput::Fillet(input)))
        .collect()
}

/// The Edges field of the set at `place` of `fillet`, counting from 0.
pub fn field_at(fillet: &Fillet, place: usize) -> Option<PickField> {
    fields(fillet).get(place).copied()
}

/// The place among the sets of `fillet` whose edges `field` holds.
pub fn place_of(fillet: &Fillet, field: PickField) -> Option<usize> {
    fields(fillet).iter().position(|f| *f == field)
}

/// The radius beside the Edges field `field` of a fillet of several sets.
pub fn radius_beside(operation: &ModelingOperation, field: PickField) -> Option<Number> {
    match (operation, field) {
        (ModelingOperation::Fillet(f), PickField::Edges) if !f.more_sets.is_empty() => {
            Some(Number::Radius)
        }
        (ModelingOperation::Fillet(f), PickField::SetEdges(id)) if f.set(id).is_some() => {
            Some(Number::RadiusOf(id))
        }
        _ => None,
    }
}

/// The Edges field beside the radius `number` of a fillet of several sets.
fn edges_beside(operation: &ModelingOperation, number: Number) -> Option<PickField> {
    let field = number
        .fillet_set()?
        .map_or(PickField::Edges, PickField::SetEdges);
    radius_beside(operation, field).map(|_| field)
}

/// What the picks `field` newly holds over `before` do to the other sets of a fillet and to the ends of
/// its changing radii, in `model`.
pub fn follow_picks(
    operation: &mut ModelingOperation,
    before: &ModelingOperation,
    field: PickField,
    model: Option<&BuiltModel>,
) {
    let input = field.input(operation);
    let (ModelingOperation::Fillet(fillet), ModelingOperation::Fillet(before)) =
        (operation, before)
    else {
        return;
    };
    if let Some(StepInput::Fillet(input)) = input {
        fillet::take_from_others(fillet, before, input, model);
    }
    if let Some(model) = model {
        fillet::follow_ends(fillet, before, model);
    }
}

/// Scrolls the inputs of the dialog to its last set.
pub fn show_last_set() -> iced::Task<Message> {
    // Only the one of them that shows scrolls.
    iced::Task::batch([
        iced::widget::operation::snap_to_end(icara::DIALOG_INPUTS),
        iced::widget::operation::snap_to_end(icara::SHEET_INPUTS),
    ])
}

impl PartWorkspace {
    /// The Edges and Radius rows of a drafted fillet or chamfer, under a heading per set once a fillet has several.
    pub(crate) fn edge_sets<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, space, text};
        if let ModelingOperation::Chamfer(chamfer) = operation {
            return self.chamfer_rows(cx, operation, chamfer);
        }
        let ModelingOperation::Fillet(fillet) = operation else {
            return column![
                self.pick_field(cx, PickField::Edges, operation),
                self.number_fields(cx, operation),
            ]
            .spacing(3)
            .into();
        };
        let several = !fillet.more_sets.is_empty();
        let no_chamfer = if several {
            Some("A chamfer cuts all its edges alike, so it takes no sets.")
        } else {
            fillet
                .end
                .is_some()
                .then_some("A chamfer can't change along the edge.")
        };
        let mut rows = column![].spacing(3);
        rows = rows.push(no_chamfer.map(|reason| {
            text(reason)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
        }));
        for (place, field) in fields(fillet).into_iter().enumerate() {
            if several {
                rows = rows.push(
                    row![
                        text(format!("Set {}", place + 1)).size(icara::theme::TEXT_BODY),
                        space::horizontal(),
                        icara::link_button(
                            "Remove",
                            Some(Message::Draft(DraftMessage::RemoveRadius(place))),
                        ),
                    ]
                    .align_y(iced::Alignment::Center)
                    .padding(iced::Padding::ZERO.top(6)),
                );
            }
            rows = rows.push(self.pick_field(cx, field, operation));
            let set = fillet.id_of_set(place);
            for number in Number::of_set(fillet, set) {
                rows = rows.push(self.step_number_field(cx, operation, number));
            }
            if fillet.end_of(set).is_some() {
                rows = rows.push(row![
                    icara::link_button(
                        "Swap ends",
                        Some(Message::Draft(DraftMessage::SwapRadiusEnds(place))),
                    ),
                    icara::link_button(
                        "Use one radius",
                        Some(Message::Draft(DraftMessage::UseOneRadius(place))),
                    ),
                ]);
            } else if fillet.edges_of_set(place).is_some_and(|e| !e.is_empty()) {
                rows = rows.push(icara::link_button(
                    "Change along the edge",
                    Some(Message::Draft(DraftMessage::ChangeRadius(place))),
                ));
            }
        }
        // Greyed while a set waits for edges, so only one set at a time does.
        let add = fillet::takes_set(fillet);
        rows.push(icara::link_button(
            "Add another radius",
            add.then_some(Message::Draft(DraftMessage::AddRadius)),
        ))
        .into()
    }

    /// Adds a set without edges at the last set's radius and picks into it.
    pub(crate) fn add_radius(&mut self, cx: &mut Cx<'_>) {
        let Some(ModelingOperation::Fillet(fillet)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        if !fillet::takes_set(&fillet) {
            return;
        }
        self.end_typing(cx);
        Self::keep_edge_kind(&cx.read());
        let id = Uuid::new_v4();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Fillet(f) = op {
                fillet::add_set(f, id, &fillet);
            }
        });
        self.activate_field(cx, PickField::SetEdges(id));
        cx.request(workspace::Request::ShortenDialog);
    }

    /// Removes the set at `place`. The second set takes the place of the first with its radii as they were typed.
    pub(crate) fn remove_radius(&mut self, cx: &mut Cx<'_>, place: usize) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let ModelingOperation::Fillet(fillet) = &draft.item.operation else {
            return;
        };
        if place > fillet.more_sets.len() || fillet.more_sets.is_empty() {
            return;
        }
        let was_picking = self
            .active_field
            .is_some_and(|field| place_of(fillet, field).is_some());
        let typed = |number: Number| {
            draft
                .item
                .expressions
                .iter()
                .find(|(input, _)| *input == Input::Number(number))
                .map(|(_, expression)| expression.clone())
        };
        let mut moved = Vec::new();
        self.end_typing(cx);
        // One undo step holds the edits and the expression that moves with them.
        self.dialog.batch.end();
        let batch = Some(DraftBatch::Number(Number::Radius));
        self.edit_draft_in(cx, batch, |op| {
            if let ModelingOperation::Fillet(f) = op {
                moved = fillet::remove_set(f, place);
            }
        });
        for (number, was) in moved {
            let typed = typed(was);
            self.type_draft_expression(cx, batch, draft.item.id, Input::Number(number), typed);
        }
        self.dialog.batch.end();
        self.load_numbers();
        if was_picking {
            let field = Self::draft(&cx.read()).and_then(|d| match &d.item.operation {
                ModelingOperation::Fillet(f) => field_at(f, place.min(f.more_sets.len())),
                _ => None,
            });
            self.activate_field(cx, field.unwrap_or(PickField::Edges));
        }
    }

    /// Lets the radius of the set at `place` change along its edge, starting with the same radius at both ends.
    /// Typing then goes to the end radius.
    pub(crate) fn change_radius(&mut self, cx: &mut Cx<'_>, place: usize) {
        let Some(ModelingOperation::Fillet(fillet)) = Self::resolved_draft(&cx.read()) else {
            return;
        };
        let set = fillet.id_of_set(place);
        let Some([start, _]) = self.radius_ends(cx, &fillet, place) else {
            return;
        };
        let Some(end) = fillet::changing_end(&fillet, place, start) else {
            return;
        };
        self.end_typing(cx);
        Self::keep_edge_kind(&cx.read());
        self.edit_end(cx, set, Some(end));
        self.pick_into(cx, place);
        self.number_target =
            set.map_or(Some(Number::EndRadius), |id| Some(Number::EndRadiusOf(id)));
    }

    /// Rounds the set at `place` with its start radius all along.
    pub(crate) fn use_one_radius(&mut self, cx: &mut Cx<'_>, place: usize) {
        let Some(set) = Self::drafted_fillet(&cx.read()).map(|f| f.id_of_set(place)) else {
            return;
        };
        self.end_typing(cx);
        self.edit_end(cx, set, None);
        self.pick_into(cx, place);
    }

    /// Starts the radius of the set at `place` at the other end of its chain.
    pub(crate) fn swap_radius_ends(&mut self, cx: &mut Cx<'_>, place: usize) {
        let Some(fillet) = Self::drafted_fillet(&cx.read()) else {
            return;
        };
        let set = fillet.id_of_set(place);
        if fillet.end_of(set).is_none() {
            return;
        }
        let Some(ends) = self.radius_ends(cx, &fillet, place) else {
            return;
        };
        let swapped = self
            .edges_picked_on(&cx.read())
            .and_then(|model| fillet::swapped_end(&fillet, place, ends, &model));
        let Some(end) = swapped else {
            return;
        };
        self.end_typing(cx);
        self.edit_end(cx, set, Some(end));
        self.pick_into(cx, place);
    }

    fn drafted_fillet(cx: &ViewCx<'_>) -> Option<Fillet> {
        match &Self::draft(cx)?.item.operation {
            ModelingOperation::Fillet(fillet) => Some(fillet.clone()),
            _ => None,
        }
    }

    /// The ends of the chain the set at `place` rounds. Tells why it has none when that is so.
    fn radius_ends(&self, cx: &mut Cx<'_>, fillet: &Fillet, place: usize) -> Option<[ChainEnd; 2]> {
        let model = self.edges_picked_on(&cx.read())?;
        let edges = fillet.edges_of_set(place).filter(|e| !e.is_empty())?;
        model
            .radius_ends(edges)
            .map_err(|error| cx.request(workspace::Request::Notice(error.to_string())))
            .ok()
    }

    fn edit_end(&mut self, cx: &mut Cx<'_>, set: Option<Uuid>, end: Option<Box<EndRadius>>) {
        self.dialog.batch.end();
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Fillet(f) = op {
                if let Some(slot) = f.end_mut(set) {
                    *slot = end;
                }
            }
        });
        self.dialog.batch.end();
        self.load_numbers();
    }

    /// Picks into the set at `place` while another one picks.
    fn pick_into(&mut self, cx: &mut Cx<'_>, place: usize) {
        let field = Self::drafted_fillet(&cx.read()).and_then(|f| field_at(&f, place));
        if let Some(field) = field.filter(|field| self.active_field != Some(*field)) {
            self.activate_field(cx, field);
        }
    }

    /// Ends a knob's switching between fillet and chamfer, so the drafted kind stays.
    pub(crate) fn keep_edge_kind(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tools.knob_draft = None);
    }

    /// Ends typing into a radius of another set than the one `field` picks for.
    pub(crate) fn leave_radius(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let beside = Self::draft(&cx.read()).and_then(|d| radius_beside(&d.item.operation, field));
        let set_of = |number: Option<Number>| number.and_then(Number::fillet_set);
        let typed = set_of(self.typed_number());
        if beside.is_some() && typed.is_some() && typed != set_of(beside) {
            self.end_typing(cx);
        }
    }

    /// Keeps the handle on the radius `number` once its field is left, and picks into its set while another one picks,
    /// so edges and radius stay together.
    pub(crate) fn follow_set(&mut self, cx: &mut Cx<'_>, number: Number) {
        let Some(operation) = Self::draft(&cx.read()).map(|d| d.item.operation.clone()) else {
            return;
        };
        let picks_edges = matches!(
            self.active_field,
            Some(PickField::Edges | PickField::SetEdges(_))
        );
        let field = edges_beside(&operation, number)
            .filter(|field| picks_edges && self.active_field != Some(*field));
        if let Some(field) = field {
            self.activate_field(cx, field);
        }
        if number.fillet_set().is_some() || matches!(operation, ModelingOperation::Chamfer(_)) {
            self.number_target = Some(number);
        }
    }
}
