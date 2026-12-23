//! Sketch fillets and chamfers: their Modify tools, their dialog and its live preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::glyphs::element_name;
use crate::numbers::{Field, Input, NumberMessage, Unit};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchConstraint, SketchEntity};
use modeling_module::operation::sketch_fillet::{
    fillet_changes, ChamferKind, Corner, CornerError, CornerShape, FilletError, FilletValue,
    FilletValues,
};
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::{FilletDialog, FilletDraft, SessionChange, SketchTool};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub enum FilletMessage {
    /// Opens the dialog making `shape`, or switches the open one to it.
    Open(CornerShape),
    Edit(Uuid),
    SetKind(ChamferKind),
    /// Starts or stops picking corners.
    Activate,
    Clear,
    Flip,
    Accept,
    Cancel,
    /// Takes control of the fillet: plain arcs or lines with plain constraints.
    Release(Uuid),
    /// Deletes the fillet, putting its corners back.
    Delete(Uuid),
    /// Takes a pick like a click while the dialog picks corners.
    Pick(SketchPick),
}

const fn is_fillet(shape: CornerShape) -> bool {
    matches!(shape, CornerShape::Fillet)
}

/// "Fillet 2" or "Chamfer 1", numbered among the sketch's fillets or its chamfers.
pub fn fillet_name(sketch: &Sketch, id: Uuid, shape: CornerShape) -> String {
    let number = sketch
        .fillets
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, f)| is_fillet(f.shape) == is_fillet(shape))
        .count()
        + 1;
    if is_fillet(shape) {
        format!("Fillet {number}")
    } else {
        format!("Chamfer {number}")
    }
}

/// The arcs or lines of fillet `id`, the geometry its glyph stands for.
pub fn fillet_picks(sketch: &Sketch, id: Uuid) -> Vec<SketchPick> {
    sketch.fillet(id).map_or_default(|fillet| {
        fillet
            .corners
            .iter()
            .map(|c| SketchPick::Entity(c.curve))
            .collect()
    })
}

fn fillet_field_id(value: FilletValue) -> iced::widget::Id {
    iced::widget::Id::from(format!("fillet-number-{}", value.label()))
}

/// The dialog's corners: the ones fillet `id` of `sketch` rounds in their stored order, the others
/// as `base`, its [`Sketch::without_fillet`], finds them. Each chamfer corner's curves swap when flipped.
fn corners_of(sketch: &Sketch, base: &Sketch, id: Uuid, dialog: &FilletDialog) -> Vec<Corner> {
    dialog
        .corners
        .iter()
        .filter_map(|sharp| {
            sketch
                .stored_corner(id, *sharp)
                .or_else(|| base.corner_at(*sharp).ok())
        })
        .map(|mut corner| {
            if dialog.flip && !is_fillet(dialog.shape) {
                corner.sides.swap(0, 1);
            }
            corner
        })
        .collect()
}

fn fillet_error(sketch: &Sketch, shape: CornerShape, error: FilletError) -> String {
    let what = if is_fillet(shape) {
        "radius"
    } else {
        "chamfer"
    };
    match error {
        FilletError::TooLarge(curve) => format!(
            "The {what} is too large for {}.",
            element_name(sketch, SketchPick::Entity(curve))
        ),
        FilletError::NoFit => format!("No {what} of this size fits a corner."),
    }
}

/// The spline, ellipse or projected curve `pick` is, or that ends at the corner it is.
fn bent_curve_at(sketch: &Sketch, pick: SketchPick) -> Option<&'static str> {
    let ends_at = |id: Uuid, point: Uuid| {
        sketch
            .end_points(id)
            .is_some_and(|ends| ends.iter().any(|end| sketch.joined_points(*end, point)))
    };
    sketch.entities.iter().find_map(|(id, entity)| {
        let name = match entity {
            SketchEntity::Spline { .. } => "spline",
            SketchEntity::Ellipse { .. } => "ellipse",
            SketchEntity::EllipticalArc { .. } => "elliptical arc",
            SketchEntity::Curve(_) => "projected curve",
            SketchEntity::Text(_) => "text",
            _ => return None,
        };
        let hit = match pick {
            SketchPick::Entity(picked) => picked == *id,
            SketchPick::Point(point) => ends_at(*id, point),
        };
        hit.then_some(name)
    })
}

fn corner_error(sketch: &Sketch, error: CornerError) -> String {
    match error {
        CornerError::Owned(owner) => sketch.fillet(owner).map_or_else(
            || error.to_string(),
            |f| {
                format!(
                    "{} owns this corner. Delete it or take control of it first.",
                    fillet_name(sketch, owner, f.shape)
                )
            },
        ),
        CornerError::Polygon(polygon) => icara::pointer::tap_word(&format!(
            "{} keeps its corners. Double-click it and Take control to change them.",
            crate::sketch_polygons::polygon_name(sketch, polygon)
        ))
        .into_owned(),
        CornerError::Pattern(pattern) => sketch.pattern(pattern).map_or_else(
            || error.to_string(),
            |p| {
                let making = match p.kind {
                    PatternKind::Offset { .. } => "offsetting",
                    PatternKind::Mirror { .. } => "mirroring",
                    _ => "patterning",
                };
                format!(
                    "{} owns this corner. Fillet or chamfer the curves before {making} them.",
                    crate::sketch_patterns::pattern_name(sketch, pattern, &p.kind)
                )
            },
        ),
        other => other.to_string(),
    }
}

/// The constraints `fillets` of `sketch` hold their corners with.
fn owned_constraints(sketch: &Sketch, fillets: &[Uuid]) -> Vec<Uuid> {
    fillets
        .iter()
        .filter_map(|id| sketch.fillet(*id))
        .flat_map(|f| f.corners.iter().flat_map(|c| c.constraints.iter().copied()))
        .collect()
}

/// The sketch and dialog the fillet blocker last judged, with its answer.
pub type BlockedState = Option<(Sketch, FilletDraft, Option<String>)>;

/// The changes previewing `edit` over `sketch`, or why it builds nothing.
fn build(sketch: &Sketch, edit: &FilletDraft) -> Result<Vec<SketchChange>, String> {
    let base = sketch.without_fillet(edit.id);
    let corners = corners_of(sketch, &base, edit.id, &edit.dialog);
    if corners.is_empty() {
        return Err("Pick corners or the two curves meeting there.".into());
    }
    for corner in &corners {
        corner
            .for_shape(&base, edit.dialog.shape)
            .map_err(|e| corner_error(&base, e))?;
    }
    fillet_changes(
        sketch,
        edit.id,
        &corners,
        edit.dialog.values.size(edit.dialog.shape),
    )
    .map_err(|e| fillet_error(&base, edit.dialog.shape, e))
}

/// The dimensions of fillet `id` showing `value`: its first corner's, and each corner's own angle.
fn value_dimensions(sketch: &Sketch, id: Uuid, value: FilletValue) -> Vec<Uuid> {
    let Some(fillet) = sketch.fillet(id) else {
        return vec![];
    };
    let constraint = |cid: &Uuid| sketch.constraints.iter().find(|(i, _)| i == cid);
    fillet
        .corners
        .iter()
        .flat_map(|corner| {
            corner.constraints.iter().filter(move |cid| {
                let Some((_, c)) = constraint(cid) else {
                    return false;
                };
                match (value, c) {
                    (FilletValue::Radius, SketchConstraint::Radius { .. })
                    | (FilletValue::Angle, SketchConstraint::Angle { .. }) => true,
                    (FilletValue::Distance, SketchConstraint::Distance { b, .. }) => {
                        *b == corner.sides[0].end
                    }
                    (FilletValue::SecondDistance, SketchConstraint::Distance { b, .. }) => {
                        *b == corner.sides[1].end
                    }
                    _ => false,
                }
            })
        })
        .copied()
        .collect()
}

/// The values fillet `id` of `sketch` holds in its dimensions.
fn stored_values(sketch: &Sketch, id: Uuid) -> FilletValues {
    let mut values = FilletValues::default();
    for value in [
        FilletValue::Radius,
        FilletValue::Distance,
        FilletValue::SecondDistance,
        FilletValue::Angle,
    ] {
        let shown = value_dimensions(sketch, id, value)
            .first()
            .and_then(|cid| sketch.constraints.iter().find(|(i, _)| i == cid))
            .and_then(|(_, c)| match c {
                SketchConstraint::Radius { value, .. }
                | SketchConstraint::Distance { value, .. } => Some(*value),
                SketchConstraint::Angle { radians, .. } => Some(radians.abs()),
                _ => None,
            });
        if let Some(shown) = shown {
            values.set(value, shown);
        }
    }
    values
}

impl PartWorkspace {
    /// The open fillet dialog.
    pub(crate) fn fillet_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v FilletDraft> {
        Self::session(cx).sketch_fillet.as_ref()
    }

    /// The Fillet and Chamfer tools of the Modify group.
    pub(crate) fn fillet_tools(cx: &ViewCx<'_>) -> Vec<icara::Tool<Message>> {
        let open = Self::fillet_draft(cx).map(|e| (is_fillet(e.dialog.shape), e.existing));
        let other_dialog = Self::pattern_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::text_draft(cx).is_some();
        [
            (icara::Icon::Fillet, "Fillet", CornerShape::Fillet),
            (
                icara::Icon::Chamfer,
                "Chamfer",
                CornerShape::Chamfer(ChamferKind::Equal),
            ),
        ]
        .into_iter()
        .map(|(icon, label, shape)| {
            let this = open.is_some_and(|(fillet, _)| fillet == is_fillet(shape));
            let fixed = other_dialog || (open.is_some_and(|(_, existing)| existing) && !this);
            icara::Tool::new(
                icon,
                label,
                this,
                (!fixed).then_some(Message::SketchFillet(FilletMessage::Open(shape))),
            )
            .search_names(if is_fillet(shape) {
                &["round"]
            } else {
                &["bevel"]
            })
            .tip(Some(if other_dialog {
                "Finish the open dialog first."
            } else if fixed {
                "A stored fillet or chamfer keeps its kind."
            } else if is_fillet(shape) {
                "Round sketch corners"
            } else {
                "Cut sketch corners"
            }))
        })
        .collect()
    }

    pub(crate) fn update_sketch_fillet(&mut self, cx: &mut Cx<'_>, message: FilletMessage) {
        match message {
            FilletMessage::Open(shape) => self.open_fillet(cx, shape),
            FilletMessage::Edit(id) => self.edit_fillet(cx, id),
            FilletMessage::Accept => self.accept_fillet(cx),
            FilletMessage::Cancel => self.cancel_fillet(cx),
            FilletMessage::Activate => {
                if let Some(edit) = Self::fillet_draft(&cx.read()) {
                    self.fillet_picking = !self.fillet_picking || edit.dialog.corners.is_empty();
                    self.fillet_curve = None;
                }
            }
            FilletMessage::Clear => Self::change_fillet(cx, |edit| edit.dialog.corners.clear()),
            FilletMessage::SetKind(kind) => Self::change_fillet(cx, |edit| {
                if !is_fillet(edit.dialog.shape) {
                    edit.dialog.shape = CornerShape::Chamfer(kind);
                    edit.texts.clear();
                }
            }),
            FilletMessage::Flip => {
                Self::change_fillet(cx, |edit| edit.dialog.flip = !edit.dialog.flip);
            }
            FilletMessage::Release(id) | FilletMessage::Delete(id) => {
                self.selected_constraint = None;
                if let Some((step, _)) = Self::active_sketch(&cx.read()).filter(|(step, sketch)| {
                    Self::drafting(&cx.read(), *step) && sketch.fillet(id).is_some()
                }) {
                    let change = if matches!(message, FilletMessage::Release(_)) {
                        SketchChange::ReleaseFillet { id }
                    } else {
                        SketchChange::DeleteFillet { id }
                    };
                    if let Some((_, sketch)) = Self::active_sketch(&cx.read()) {
                        self.name_fillet_drops(cx, step, &sketch, std::slice::from_ref(&change));
                    }
                    Self::edit_sketch(cx, step, vec![change]);
                }
            }
            FilletMessage::Pick(pick) => {
                if let (Some(edit), Some((_, sketch))) = (
                    Self::fillet_draft(&cx.read()).cloned(),
                    Self::active_sketch(&cx.read()),
                ) {
                    self.pick_corner(cx, &sketch, &edit, pick);
                }
            }
        }
    }

    fn open_fillet(&mut self, cx: &mut Cx<'_>, shape: CornerShape) {
        if let Some(open) = Self::fillet_draft(&cx.read()) {
            if !open.existing && is_fillet(open.dialog.shape) != is_fillet(shape) {
                let (from, to) = if is_fillet(shape) {
                    (FilletValue::Distance, FilletValue::Radius)
                } else {
                    (FilletValue::Radius, FilletValue::Distance)
                };
                Self::change_fillet(cx, |edit| {
                    edit.dialog.shape = shape;
                    let size = edit.dialog.values.get(from);
                    edit.dialog.values.set(to, size);
                    let typed = edit.texts.remove(&from);
                    edit.texts.clear();
                    edit.texts.extend(typed.map(|text| (to, text)));
                });
            }
            return;
        }
        if Self::sketch_shape_open(&cx.read()) {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        let mut corners: Vec<Uuid> = Vec::new();
        let curves: Vec<Uuid> = picks
            .iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) => Some(*id),
                SketchPick::Point(_) => None,
            })
            .collect();
        for pick in &picks {
            if let SketchPick::Point(id) = pick {
                corners.extend(
                    sketch
                        .corner_at(*id)
                        .and_then(|c| c.for_shape(&sketch, shape))
                        .ok()
                        .map(|c| c.sharp),
                );
            }
        }
        for (i, a) in curves.iter().enumerate() {
            for b in &curves[i + 1..] {
                corners.extend(
                    sketch
                        .corner_of(*a, *b)
                        .and_then(|c| c.for_shape(&sketch, shape))
                        .ok()
                        .map(|c| c.sharp),
                );
            }
        }
        corners.dedup();
        let mut seen = Vec::new();
        corners.retain(|c| {
            let fresh = !seen.contains(c);
            seen.push(*c);
            fresh
        });
        let dialog = FilletDialog {
            shape,
            corners,
            values: FilletValues::default(),
            flip: false,
        };
        self.start_fillet_dialog(cx, Uuid::new_v4(), dialog, false);
    }

    pub(super) fn edit_fillet(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if Self::sketch_shape_open(&cx.read()) {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(step, _)| Self::drafting(&cx.read(), *step))
        else {
            return;
        };
        let Some(fillet) = sketch.fillet(id).cloned() else {
            return;
        };
        let dialog = FilletDialog {
            shape: fillet.shape,
            corners: fillet.corners.iter().map(|c| c.sharp).collect(),
            values: stored_values(&sketch, id),
            flip: false,
        };
        self.selected_constraint = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_selection.clear();
            });
        self.start_fillet_dialog(cx, id, dialog, true);
    }

    fn start_fillet_dialog(
        &mut self,
        cx: &mut Cx<'_>,
        id: Uuid,
        dialog: FilletDialog,
        existing: bool,
    ) {
        if Self::session(&cx.read()).active_tool != SketchTool::Select {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
        }
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        self.fillet_picking = true;
        self.fillet_curve = None;
        self.fillet_typing = None;
        self.fillet_target = None;
        let edit = FilletDraft {
            id,
            opened: dialog.clone(),
            dialog,
            existing,
            texts: BTreeMap::new(),
            history,
            preview_from: None,
        };
        if existing {
            Self::commit_session(cx, SessionChange::SetSketchFillet(Some(edit)));
        } else {
            Self::write_fillet(cx, edit);
        }
    }

    /// Changes the open dialog, previewing it in the sketch when what it makes changed.
    fn change_fillet(cx: &mut Cx<'_>, change: impl FnOnce(&mut FilletDraft)) {
        let Some(before) = Self::fillet_draft(&cx.read()).cloned() else {
            return;
        };
        let mut edit = before.clone();
        change(&mut edit);
        if edit.dialog != before.dialog {
            Self::write_fillet(cx, edit);
        } else if edit != before {
            Self::commit_session(cx, SessionChange::SetSketchFillet(Some(edit)));
        }
    }

    /// Writes the dialog's fillet into the draft in place of its previous preview.
    fn write_fillet(cx: &mut Cx<'_>, mut edit: FilletDraft) {
        if edit
            .preview_from
            .is_some_and(|at| Self::draft(&cx.read()).is_some_and(|d| d.history.len() == at + 1))
        {
            Self::commit_session(cx, SessionChange::UndoDraft);
        }
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        edit.preview_from = build(&sketch, &edit).ok().map(|changes| {
            Self::edit_sketch(cx, step, changes);
            history
        });
        Self::commit_session(cx, SessionChange::SetSketchFillet(Some(edit)));
    }

    /// Keeps the fillet and binds the expressions typed into its fields to its dimensions.
    fn accept_fillet(&mut self, cx: &mut Cx<'_>) {
        if self.fillet_blocker(&cx.read()).is_some() {
            return;
        }
        let Some(edit) = Self::fillet_draft(&cx.read()).cloned() else {
            return;
        };
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        for (value, text) in &edit.texts {
            if !FilletValue::of(edit.dialog.shape).contains(value) {
                continue;
            }
            let expression = Self::typed_expression(&cx.read(), text);
            for dimension in value_dimensions(&sketch, edit.id, *value) {
                Self::set_step_expression(
                    cx,
                    step,
                    Input::Dimension(dimension),
                    expression.clone(),
                );
            }
        }
        let opened = Self::draft(&cx.read())
            .and_then(|draft| draft.history.get(edit.history))
            .and_then(|checkpoint| match &checkpoint.snapshot.operation {
                ModelingOperation::Sketch(opened) => Some(opened.clone()),
                _ => None,
            });
        if let Some(opened) = opened {
            let owned = owned_constraints(&opened, &[edit.id]);
            let removed = opened
                .constraints
                .iter()
                .filter(|(id, c)| {
                    !owned.contains(id)
                        && !opened.is_automatic(*id)
                        && !matches!(c, SketchConstraint::Coincident { .. })
                        && sketch.constraints.iter().all(|(i, _)| i != id)
                })
                .map(|(id, _)| *id)
                .collect();
            let name = fillet_name(&sketch, edit.id, edit.dialog.shape);
            self.name_removed(cx, step, &opened, removed, &name);
        }
        self.close_fillet_dialog(cx);
    }

    /// Names in a notice the user constraints and dimensions the fillet deletes in `changes` drop from `sketch`.
    pub(crate) fn name_fillet_drops(
        &mut self,
        cx: &Cx<'_>,
        step: Uuid,
        sketch: &Sketch,
        changes: &[SketchChange],
    ) {
        let deleted: Vec<Uuid> = changes
            .iter()
            .filter_map(|change| match change {
                SketchChange::DeleteFillet { id } => Some(*id),
                _ => None,
            })
            .collect();
        let owned = owned_constraints(sketch, &deleted);
        let removed = modeling_module::operation::sketch_edit::dropped(sketch, changes)
            .into_iter()
            .filter(|id| !owned.contains(id))
            .collect();
        let what = match deleted[..] {
            [] => return,
            [id] => sketch.fillet(id).map_or_else(
                || "Deleting the fillet".to_string(),
                |f| format!("Deleting {}", fillet_name(sketch, id, f.shape)),
            ),
            _ => "Deleting the fillets".to_string(),
        };
        self.name_removed(cx, step, sketch, removed, &what);
    }

    /// The number of the open dialog that typing goes to: the one Tab moved to, else the first.
    fn fillet_typing_target(&self, edit: &FilletDraft) -> FilletValue {
        let values = FilletValue::of(edit.dialog.shape);
        self.fillet_target
            .filter(|v| values.contains(v))
            .unwrap_or(values[0])
    }

    /// Whether the field of `value` shows that typing goes into it.
    pub(crate) fn fillet_field_ready(&self, cx: &ViewCx<'_>, value: FilletValue) -> bool {
        self.fillet_typing.is_none()
            && Self::fillet_draft(cx).is_some_and(|edit| self.fillet_typing_target(edit) == value)
    }

    /// Typing into the field of `value` starts, remembering the dialog to go back to.
    pub(crate) fn note_fillet_typing(&mut self, cx: &ViewCx<'_>, value: FilletValue) {
        if self
            .fillet_typing
            .as_ref()
            .is_some_and(|(v, _)| *v == value)
        {
            return;
        }
        self.fillet_typing = Self::fillet_draft(cx).map(|edit| (value, edit.clone()));
    }

    /// A digit, `.` or `-` typed outside text fields while the dialog is open: replaces its number that takes typing.
    pub(crate) fn type_fillet(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        let edit = Self::fillet_draft(&cx.read())?.clone();
        let (value, typed) = match &self.fillet_typing {
            Some((value, _)) => (
                *value,
                format!(
                    "{}{text}",
                    edit.texts.get(value).cloned().unwrap_or_default()
                ),
            ),
            None => (self.fillet_typing_target(&edit), text.to_string()),
        };
        self.note_fillet_typing(&cx.read(), value);
        self.update_number_text(cx, Field::SketchFillet(value), typed);
        cx.request(workspace::Request::ShowDialogInputs);
        let id = fillet_field_id(value);
        Some(
            icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id)),
        )
    }

    /// Enter: keeps what was typed, or accepts the dialog when nothing was.
    pub(crate) fn submit_fillet(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if self.fillet_typing.take().is_some() {
            self.params.typing = None;
            return crate::value_box::unfocus();
        }
        self.accept_fillet(cx);
        iced::Task::none()
    }

    /// Esc while typing: puts the dialog back as typing found it. Returns whether it was typed into.
    pub(crate) fn cancel_fillet_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some((_, before)) = self.fillet_typing.take() else {
            return false;
        };
        Self::change_fillet(cx, |edit| {
            edit.texts = before.texts;
            edit.dialog.values = before.dialog.values;
        });
        self.params.typing = None;
        true
    }

    /// Tab: keeps what was typed and moves typing to the dialog's next number.
    pub(crate) fn tab_fillet(&mut self, cx: &ViewCx<'_>) -> Option<iced::Task<Message>> {
        let edit = Self::fillet_draft(cx)?;
        let values = FilletValue::of(edit.dialog.shape);
        let current = self
            .fillet_typing
            .as_ref()
            .map_or_else(|| self.fillet_typing_target(edit), |(v, _)| *v);
        let index = values.iter().position(|v| *v == current).unwrap_or(0);
        self.fillet_target = Some(values[(index + 1) % values.len()]);
        self.params.typing = None;
        Some(if self.fillet_typing.take().is_some() {
            crate::value_box::unfocus()
        } else {
            iced::Task::none()
        })
    }

    /// Whether the open fillet dialog differs from what it opened with.
    pub(crate) fn fillet_changed(cx: &ViewCx<'_>) -> bool {
        Self::fillet_draft(cx)
            .is_some_and(|edit| edit.dialog != edit.opened || !edit.texts.is_empty())
    }

    fn cancel_fillet(&mut self, cx: &mut Cx<'_>) {
        let Some(history) = Self::fillet_draft(&cx.read()).map(|e| e.history) else {
            return;
        };
        Self::commit_session(cx, SessionChange::RevertDraft(history));
        self.close_fillet_dialog(cx);
    }

    fn close_fillet_dialog(&mut self, cx: &mut Cx<'_>) {
        self.fillet_picking = false;
        self.fillet_curve = None;
        self.fillet_typing = None;
        self.fillet_target = None;
        if Self::fillet_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchFillet(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted.clear());
    }

    /// Toggles the corner of `pick` in the open dialog, or tells why it makes none.
    fn pick_corner(
        &mut self,
        cx: &mut Cx<'_>,
        sketch: &Sketch,
        edit: &FilletDraft,
        pick: SketchPick,
    ) {
        let base = sketch.without_fillet(edit.id);
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
        let owned_corner = (sketch.fillet_owning(id) == Some(edit.id))
            .then(|| sketch.fillet(edit.id))
            .flatten()
            .and_then(|f| {
                f.corners.iter().find(|c| {
                    c.curve == id
                        || c.sides.iter().any(|s| s.end == id)
                        || matches!(sketch.entity(c.curve), Some(SketchEntity::Arc { center, .. }) if center == id)
                })
            })
            .map(|c| c.sharp);
        let shape = edit.dialog.shape;
        let corner = if let Some(sharp) =
            owned_corner.or_else(|| edit.dialog.corners.contains(&id).then_some(id))
        {
            Ok(sharp)
        } else {
            match pick {
                SketchPick::Point(point) => base
                    .corner_at(point)
                    .and_then(|c| c.for_shape(&base, shape))
                    .map(|c| c.sharp),
                SketchPick::Entity(curve) => match self.fillet_curve.take() {
                    Some(first) if first == curve => return,
                    Some(first) => base
                        .corner_of(first, curve)
                        .and_then(|c| c.for_shape(&base, shape))
                        .map(|c| c.sharp),
                    None => {
                        if matches!(
                            base.entity(curve),
                            Some(SketchEntity::Line { .. } | SketchEntity::Arc { .. })
                        ) {
                            self.fillet_curve = Some(curve);
                            return;
                        }
                        Err(CornerError::NotACorner)
                    }
                },
            }
        };
        match corner {
            Ok(sharp) => Self::change_fillet(cx, |edit| {
                if let Some(at) = edit.dialog.corners.iter().position(|c| *c == sharp) {
                    edit.dialog.corners.remove(at);
                } else {
                    edit.dialog.corners.push(sharp);
                }
            }),
            Err(error) => {
                self.notify(bent_curve_at(&base, pick).map_or_else(
                    || corner_error(&base, error),
                    |name| {
                        let article = if name.starts_with('e') { "an" } else { "a" };
                        format!("A corner with {article} {name} can't be rounded here. Round the edge of the solid with Fillet.")
                    },
                ));
                self.blink_prompt();
            }
        }
    }

    /// Routes clicked sketch geometry to the dialog's corners. Runs after every message.
    pub(crate) fn apply_fillet_picks(&mut self, cx: &mut Cx<'_>) {
        if Self::fillet_draft(&cx.read()).is_some()
            && Self::session(&cx.read())
                .active_sketch
                .is_none_or(|id| !Self::drafting(&cx.read(), id))
        {
            self.close_fillet_dialog(cx);
            return;
        }
        if Self::fillet_draft(&cx.read()).is_none() {
            return;
        }
        if !self.fillet_picking {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.sketch_selection.clear();
                    s.tools.sketch_boxed = false;
                });
            return;
        }
        let picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        for pick in picks {
            let (Some(edit), Some((_, sketch))) = (
                Self::fillet_draft(&cx.read()).cloned(),
                Self::active_sketch(&cx.read()),
            ) else {
                return;
            };
            self.pick_corner(cx, &sketch, &edit, pick);
        }
    }

    /// Shows the dialog's corners and the curve waiting for its partner. Runs after every message.
    pub(crate) fn sync_fillet_highlight(&self, cx: &ViewCx<'_>) {
        let Some(edit) = Self::fillet_draft(cx) else {
            return;
        };
        let mut picks: Vec<SketchPick> =
            Self::active_sketch(cx).map_or_default(|(_, sketch)| fillet_picks(&sketch, edit.id));
        picks.extend(self.fillet_curve.map(SketchPick::Entity));
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted = picks);
    }

    /// Why the fillet dialog cannot be accepted, `None` when it can.
    pub(crate) fn fillet_blocker(&self, cx: &ViewCx<'_>) -> Option<String> {
        let edit = Self::fillet_draft(cx)?;
        if edit.texts.iter().any(|(value, text)| {
            self.parse_field(cx, Field::SketchFillet(*value), text)
                .is_none()
        }) {
            return Some("Fix the values first.".into());
        }
        let (step, sketch) = Self::active_sketch(cx)?;
        if let Some((judged, dialog, blocker)) = &*self.fillet_blocked.borrow() {
            if *judged == sketch && dialog == edit {
                return blocker.clone();
            }
        }
        let blocker = build(&sketch, edit).err().or_else(|| {
            let solves = |sketch: &Sketch| {
                solve_sketch(sketch, None).status == sketch_solver::SolveStatus::Converged
            };
            let before = edit
                .preview_from
                .and_then(|at| Self::draft(cx)?.history.get(at))
                .and_then(|checkpoint| match &checkpoint.snapshot.operation {
                    ModelingOperation::Sketch(before) => {
                        Some(Self::shown_sketch(cx, step, before.clone()))
                    }
                    _ => None,
                });
            (!solves(&sketch) && before.is_some_and(|before| solves(&before)))
                .then(|| "This would over define the sketch.".to_string())
        });
        *self.fillet_blocked.borrow_mut() = Some((sketch, edit.clone(), blocker.clone()));
        blocker
    }

    /// The text a fillet number field shows: what was typed, its expression, else its value.
    pub(crate) fn fillet_field_text(cx: &ViewCx<'_>, value: FilletValue) -> Option<String> {
        let edit = Self::fillet_draft(cx)?;
        if let Some(text) = edit.texts.get(&value) {
            return Some(text.clone());
        }
        let expression = Self::active_sketch(cx).and_then(|(_, sketch)| {
            let dimension = *value_dimensions(&sketch, edit.id, value).first()?;
            Self::draft(cx)?
                .item
                .expressions
                .iter()
                .find(|(i, _)| *i == Input::Dimension(dimension))
                .map(|(_, e)| e.text.clone())
        });
        expression.or_else(|| {
            let shown = edit.dialog.values.get(value);
            Some(match fillet_unit(value) {
                Unit::Degree => Self::value_text(cx, Unit::Degree, shown.to_degrees()),
                unit => Self::value_text(cx, unit, shown),
            })
        })
    }

    /// Takes typed text of a fillet number field, previewing it when it evaluates.
    pub(crate) fn fillet_number_input(&self, cx: &mut Cx<'_>, value: FilletValue, text: String) {
        let parsed = self.parse_field(&cx.read(), Field::SketchFillet(value), &text);
        Self::change_fillet(cx, |edit| {
            edit.texts.insert(value, text);
            if let Some(shown) = parsed {
                let stored = if value == FilletValue::Angle {
                    shown.to_radians()
                } else {
                    shown
                };
                edit.dialog.values.set(value, stored);
            }
        });
    }

    /// The fillet dialog in place of the Sketch dialog.
    pub(crate) fn fillet_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use icara::caption;
        use iced::widget::{column, row};

        let edit = Self::fillet_draft(cx)?;
        let (step, sketch) = Self::active_sketch(cx)?;
        let blocker = self.fillet_blocker(cx);
        let prompt = if self.fillet_curve.is_some() {
            "Pick the second curve of the corner.".to_string()
        } else if let Some(why) = blocker.clone().filter(|_| !edit.dialog.corners.is_empty()) {
            why
        } else if self.fillet_picking || edit.dialog.corners.is_empty() {
            "Pick corners or the two curves meeting there.".to_string()
        } else {
            "Set the size, then Accept.".to_string()
        };
        let message = Message::SketchFillet;
        let mut body = column![].spacing(8);
        if let CornerShape::Chamfer(kind) = edit.dialog.shape {
            let segment = |label, of: ChamferKind| {
                icara::segment_button(label, kind == of, Some(message(FilletMessage::SetKind(of))))
            };
            body = body.push(caption(
                "Type",
                row![
                    segment("Equal", ChamferKind::Equal),
                    segment("Two", ChamferKind::TwoDistances),
                    segment("Angle", ChamferKind::DistanceAngle),
                ],
            ));
        }
        let summary = match edit.dialog.corners.as_slice() {
            [] => None,
            [_] => corners_of(
                &sketch,
                &sketch.without_fillet(edit.id),
                edit.id,
                &edit.dialog,
            )
            .first()
            .map(|c| {
                format!(
                    "Corner of {} and {}",
                    element_name(&sketch, SketchPick::Entity(c.sides[0].0)),
                    element_name(&sketch, SketchPick::Entity(c.sides[1].0))
                )
            }),
            many => Some(format!("{} corners", many.len())),
        };
        body = body.push(
            icara::selection_field("Corners", summary, "nothing picked")
                .active(self.fillet_picking)
                .on_activate(message(FilletMessage::Activate))
                .on_clear(message(FilletMessage::Clear)),
        );
        let body = body.push(self.fillet_numbers(cx, edit));
        let body = column![
            iced::widget::container(icara::prompt_line(prompt, self.prompt_blink.is_some()))
                .padding(iced::Padding::default().bottom(8)),
            Self::step(cx, step).map(|step| self.step_status(cx, &step)),
            body
        ];
        let mut named = sketch;
        if named.fillet(edit.id).is_none() {
            named.fillets.push((
                edit.id,
                modeling_module::operation::sketch_fillet::SketchFillet {
                    shape: edit.dialog.shape,
                    corners: vec![],
                },
            ));
        }
        let hints = self.number_hints(
            cx,
            FilletValue::of(edit.dialog.shape).iter().map(|value| {
                (
                    Field::SketchFillet(*value),
                    value.label(),
                    Self::fillet_field_text(cx, *value),
                )
            }),
        );
        Some(
            icara::Dialog::new(fillet_name(&named, edit.id, edit.dialog.shape), body)
                .hint(hints)
                .actions(
                    ("Cancel", Some(message(FilletMessage::Cancel))),
                    (
                        "Accept",
                        blocker.is_none().then_some(message(FilletMessage::Accept)),
                    ),
                ),
        )
    }

    /// The dialog's number fields, the first beside Flip where the chamfer's values differ.
    fn fillet_numbers<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        edit: &FilletDraft,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};

        let message = Message::SketchFillet;
        let flips = matches!(
            edit.dialog.shape,
            CornerShape::Chamfer(ChamferKind::TwoDistances | ChamferKind::DistanceAngle)
        );
        let mut body = column![].spacing(8);
        for (i, value) in FilletValue::of(edit.dialog.shape).iter().enumerate() {
            let field = self.number_field(
                cx,
                Field::SketchFillet(*value),
                value.label(),
                Self::fillet_field_text(cx, *value).unwrap_or_default(),
                Some(Message::Number(NumberMessage::Submit)),
                Some(fillet_field_id(*value)),
            );
            body = body.push(if flips && i == 0 {
                row![
                    iced::widget::container(field).width(iced::Length::Fill),
                    icara::segment_button(
                        "Flip",
                        edit.dialog.flip,
                        Some(message(FilletMessage::Flip))
                    ),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Top)
                .into()
            } else {
                field
            });
        }
        body.into()
    }

    /// Debug summary of the fillets of the active sketch and the open dialog.
    pub(crate) fn fillet_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return String::new();
        };
        let fillets: Vec<String> = sketch
            .fillets
            .iter()
            .map(|(id, f)| {
                format!(
                    "{} shape={:?} corners={} constraints={}",
                    fillet_name(&sketch, *id, f.shape),
                    f.shape,
                    f.corners.len(),
                    f.corners.iter().map(|c| c.constraints.len()).sum::<usize>()
                )
            })
            .collect();
        let dialog = Self::fillet_draft(cx).map(|e| {
            format!(
                "dialog={:?} existing={} picking={} corners={} flip={} values={:?} blocker={:?}",
                e.dialog.shape,
                e.existing,
                self.fillet_picking,
                e.dialog.corners.len(),
                e.dialog.flip,
                e.dialog.values,
                self.fillet_blocker(cx)
            )
        });
        format!("fillets=[{}] {dialog:?}", fillets.join("; "))
    }

    /// Deletes what a fillet owns as the whole fillet, and refuses its dimensions alone.
    pub(crate) fn fillet_deletes(
        sketch: &Sketch,
        picks: &mut Vec<SketchPick>,
    ) -> Vec<SketchChange> {
        let mut fillets: Vec<Uuid> = Vec::new();
        picks.retain(|pick| {
            let (SketchPick::Point(id) | SketchPick::Entity(id)) = *pick;
            let sharp_of = || {
                sketch
                    .fillets
                    .iter()
                    .find(|(_, f)| f.corners.iter().any(|c| c.sharp == id))
                    .map(|(fillet, _)| *fillet)
            };
            let owner = sketch.fillet_owning(id).or_else(sharp_of);
            if let Some(owner) = owner.filter(|o| !fillets.contains(o)) {
                fillets.push(owner);
            }
            owner.is_none()
        });
        fillets
            .into_iter()
            .map(|id| SketchChange::DeleteFillet { id })
            .collect()
    }

    /// Tells that a fillet's dimension stays with it, `true` when `id` is one.
    pub(crate) fn refuse_fillet_dimension(&mut self, sketch: &Sketch, id: Uuid) -> bool {
        let Some(owner) = sketch.fillet_owning(id) else {
            return false;
        };
        let Some(fillet) = sketch.fillet(owner) else {
            return false;
        };
        let what = match sketch.constraints.iter().find(|(i, _)| *i == id) {
            Some((_, SketchConstraint::Radius { .. })) => "radius",
            Some((_, SketchConstraint::Angle { .. })) => "angle",
            _ => "distance",
        };
        self.notify(format!(
            "The {what} belongs to {}. Delete it or take control of it.",
            fillet_name(sketch, owner, fillet.shape)
        ));
        true
    }
}

/// The unit of a fillet dialog value.
pub const fn fillet_unit(value: FilletValue) -> Unit {
    match value {
        FilletValue::Angle => Unit::Degree,
        _ => Unit::Millimeter,
    }
}
