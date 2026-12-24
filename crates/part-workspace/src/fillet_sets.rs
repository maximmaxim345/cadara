//! The sets of a Fillet with several radii: their rows in the dialog, adding and removing them,
//! and moving an edge from one set to another.

use crate::draft::DraftBatch;
use crate::numbers::{Input, Number};
use crate::params::DraftMessage;
use crate::selection::PickField;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::fillet::{Fillet, FilletTarget, RadiusSet};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

/// The Edges field of every set of `fillet`, in order.
pub fn fields(fillet: &Fillet) -> Vec<PickField> {
    std::iter::once(PickField::Edges)
        .chain(fillet.more_sets.iter().map(|s| PickField::SetEdges(s.id)))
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

/// The Edges field of the first set without edges.
pub fn first_empty(fillet: &Fillet) -> Option<PickField> {
    fields(fillet)
        .into_iter()
        .enumerate()
        .find(|(place, _)| fillet.edges_of_set(*place).is_some_and(<[_]>::is_empty))
        .map(|(_, field)| field)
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
    let field = match number {
        Number::Radius => PickField::Edges,
        Number::RadiusOf(id) => PickField::SetEdges(id),
        _ => return None,
    };
    radius_beside(operation, field).map(|_| field)
}

/// Takes the edges `field` newly holds over `before` out of the other sets, with the edges
/// `model` rounds together with them.
pub fn take_from_others(
    operation: &mut ModelingOperation,
    before: &ModelingOperation,
    field: PickField,
    model: Option<&BuiltModel>,
) {
    let (ModelingOperation::Fillet(fillet), ModelingOperation::Fillet(before)) =
        (operation, before)
    else {
        return;
    };
    let Some(place) = place_of(fillet, field).filter(|_| !fillet.more_sets.is_empty()) else {
        return;
    };
    let held = before.edges_of_set(place).unwrap_or_default();
    let added: Vec<TopoRef> = fillet
        .edges_of_set(place)
        .unwrap_or_default()
        .iter()
        .filter(|edge| held.iter().all(|h| h.name != edge.name))
        .cloned()
        .collect();
    if added.is_empty() {
        return;
    }
    let others: Vec<TopoRef> = (0..=fillet.more_sets.len())
        .filter(|other| *other != place)
        .flat_map(|other| fillet.edges_of_set(other).unwrap_or_default())
        .cloned()
        .collect();
    let chained = model.map_or_else(Vec::new, |m| m.edges_rounded_with(&added, &others));
    let taken = |edge: &TopoRef| {
        added.iter().any(|a| a.name == edge.name) || chained.iter().any(|c| c.name == edge.name)
    };
    if place != 0 {
        if let FilletTarget::Edges(edges) = &mut fillet.target {
            edges.retain(|e| !taken(e));
        }
    }
    for (further, set) in fillet.more_sets.iter_mut().enumerate() {
        if further + 1 != place {
            set.edges.retain(|e| !taken(e));
        }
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
        let ModelingOperation::Fillet(fillet) = operation else {
            return column![
                self.pick_field(cx, PickField::Edges, operation),
                self.number_fields(cx, operation),
            ]
            .spacing(3)
            .into();
        };
        let several = !fillet.more_sets.is_empty();
        let mut rows = column![].spacing(3);
        if several {
            rows = rows.push(
                text("A chamfer has one distance, so it takes no sets.")
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DISABLED_INK),
            );
        }
        for (place, (field, number)) in fields(fillet)
            .into_iter()
            .zip(Number::of(operation))
            .enumerate()
        {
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
            rows = rows.push(self.step_number_field(cx, operation, number));
        }
        // Greyed while a set waits for edges, so only one set at a time does.
        let add = matches!(fillet.target, FilletTarget::Edges(_)) && first_empty(fillet).is_none();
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
        if !matches!(fillet.target, FilletTarget::Edges(_)) || first_empty(&fillet).is_some() {
            return;
        }
        self.end_typing(cx);
        Self::keep_edge_kind(&cx.read());
        let id = Uuid::new_v4();
        let radius = fillet.more_sets.last().map_or(fillet.radius, |s| s.radius);
        self.edit_draft(cx, |op| {
            if let ModelingOperation::Fillet(f) = op {
                f.more_sets.push(RadiusSet {
                    id,
                    radius,
                    edges: Vec::new(),
                });
            }
        });
        self.activate_field(cx, PickField::SetEdges(id));
        cx.request(workspace::Request::ShortenDialog);
    }

    /// Removes the set at `place`. The second set takes the place of the first with the radius as it was typed.
    pub(crate) fn remove_radius(&mut self, cx: &mut Cx<'_>, place: usize) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let ModelingOperation::Fillet(fillet) = &draft.item.operation else {
            return;
        };
        let Some(gone) = fillet.more_sets.get(place.saturating_sub(1)).cloned() else {
            return;
        };
        let was_picking = self
            .active_field
            .is_some_and(|field| place_of(fillet, field).is_some());
        let typed = draft
            .item
            .expressions
            .iter()
            .find(|(input, _)| *input == Input::Number(Number::RadiusOf(gone.id)))
            .map(|(_, expression)| expression.clone());
        self.end_typing(cx);
        // One undo step holds the edits and the expression that moves with them.
        self.dialog.batch.end();
        let batch = Some(DraftBatch::Number(Number::Radius));
        self.edit_draft_in(cx, batch, |op| {
            if let ModelingOperation::Fillet(f) = op {
                f.more_sets.retain(|s| s.id != gone.id);
                if place == 0 {
                    f.radius = gone.radius;
                    f.target = FilletTarget::Edges(gone.edges);
                }
            }
        });
        if place == 0 {
            self.type_draft_expression(
                cx,
                batch,
                draft.item.id,
                Input::Number(Number::Radius),
                typed,
            );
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

    /// Ends a knob's switching between fillet and chamfer, so the drafted kind stays.
    pub(crate) fn keep_edge_kind(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.tools.knob_draft = None);
    }

    /// Ends typing into the radius of another set than the one `field` picks for.
    pub(crate) fn leave_radius(&mut self, cx: &mut Cx<'_>, field: PickField) {
        let beside = Self::draft(&cx.read()).and_then(|d| radius_beside(&d.item.operation, field));
        let typed = self.typed_number();
        if beside.is_some() && typed.is_some() && typed != beside {
            self.end_typing(cx);
        }
    }

    /// Picks into the set whose radius `number` is, while another set picks, so edges and radius stay together.
    pub(crate) fn follow_set(&mut self, cx: &mut Cx<'_>, number: Number) {
        let Some(field) =
            Self::draft(&cx.read()).and_then(|d| edges_beside(&d.item.operation, number))
        else {
            return;
        };
        let other_set = matches!(
            self.active_field,
            Some(PickField::Edges | PickField::SetEdges(_))
        ) && self.active_field != Some(field);
        if other_set {
            self.activate_field(cx, field);
        }
    }
}
