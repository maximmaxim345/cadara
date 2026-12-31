//! Sketch patterns: the Pattern toolbar group, the pattern dialog and its live preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::tool::sketch_delete::copies_refusal;
use modeling_module::tool::sketch_names::{element_name, pattern_name};
use workspace::Read;

use crate::numbers::{Field, Input};
use modeling_module::operation::sketch::{Sketch, Y_AXIS};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRow, PatternValue, SketchPattern,
};
use modeling_module::profile::build_profile;
use modeling_module::session_data::{PatternDraft, SessionChange};
use modeling_module::tool::expressions;
use modeling_module::tool::sketch_pattern::{
    self as tool, complete, default_layouts, filled, reference, set_reference, slot, source_names,
    type_of, PatternField, PatternType,
};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;
use workspace_kit::views::open_dialog_tip;

/// What the pattern dialog last judged, see `judge_pattern`.
#[derive(Debug)]
pub struct JudgedPattern {
    sketch: Sketch,
    id: Uuid,
    judged: tool::Judged,
}

#[derive(Debug, Clone, Copy)]
pub enum PatternMessage {
    Open(PatternType),
    Edit(Uuid),
    SetType(PatternType),
    Activate(PatternField),
    Clear(PatternField),
    Flip,
    SecondDirection(bool),
    Spread(AngleSpread),
    /// Opens the box beside the handle of this value for typing.
    EditBox(PatternValue),
    /// Enter or a press outside the box keeps what was typed.
    CommitBox,
    Accept,
    Cancel,
}

/// The icon and the name of a pattern type.
pub const fn pattern_symbol(kind: PatternType) -> (icara::Icon, &'static str) {
    match kind {
        PatternType::Mirror => (icara::Icon::Mirror, "Mirror"),
        PatternType::Linear => (icara::Icon::LinearPattern, "Linear"),
        PatternType::Circular => (icara::Icon::CircularPattern, "Circular"),
        PatternType::Offset => (icara::Icon::Offset, "Offset"),
    }
}

/// Sources, references and copies of `id`, the geometry a pattern glyph stands for.
pub fn pattern_picks(sketch: &Sketch, id: Uuid) -> Vec<SketchPick> {
    let Some(pattern) = sketch.pattern(id) else {
        return vec![];
    };
    pattern
        .sources
        .iter()
        .copied()
        .chain(
            sketch
                .pattern_copies()
                .into_iter()
                .filter(|(copy, c)| c.pattern == id && sketch.entity(*copy).is_some())
                .map(|(copy, _)| copy),
        )
        .map(SketchPick::Entity)
        .collect()
}

impl PartWorkspace {
    /// The open pattern dialog.
    pub(crate) fn pattern_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v PatternDraft> {
        Self::session(cx).sketch_pattern.as_ref()
    }

    /// The Pattern group of the sketch toolbar.
    pub(crate) fn pattern_group(cx: &ViewCx<'_>) -> icara::ToolGroup<Message> {
        icara::ToolGroup::new(
            "Pattern",
            [
                PatternType::Mirror,
                PatternType::Linear,
                PatternType::Circular,
            ]
            .into_iter()
            .map(|kind| Self::pattern_tool(cx, kind))
            .collect(),
        )
    }

    /// The toolbar button opening the dialog on `kind`, greyed while the open dialog keeps another kind.
    pub(crate) fn pattern_tool(cx: &ViewCx<'_>, kind: PatternType) -> icara::Tool<Message> {
        let open = Self::pattern_draft(cx).map(|e| (type_of(&e.pattern.kind), e.existing));
        let (icon, label) = pattern_symbol(kind);
        let other_dialog = Self::fillet_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || Self::text_draft(cx).is_some();
        let fixed = other_dialog
            || open.is_some_and(|(open, existing)| {
                open != kind
                    && (existing || open == PatternType::Offset || kind == PatternType::Offset)
            });
        let tip = match open {
            _ if other_dialog => Some(open_dialog_tip()),
            Some((open, _))
                if fixed && (open == PatternType::Offset) != (kind == PatternType::Offset) =>
            {
                Some(open_dialog_tip())
            }
            _ if fixed => Some("A stored pattern keeps its type."),
            _ => None,
        };
        let tool = icara::Tool::new(
            icon,
            label,
            open.is_some_and(|(open, _)| open == kind),
            (!fixed).then_some(Message::SketchPattern(PatternMessage::Open(kind))),
        );
        let tool = match kind {
            PatternType::Linear => tool.title("Linear pattern"),
            PatternType::Circular => tool.title("Circular pattern"),
            PatternType::Mirror | PatternType::Offset => tool,
        };
        tool.search_names(match kind {
            PatternType::Mirror => &["pattern"],
            PatternType::Linear => &["linear pattern", "rectangular pattern", "array"],
            PatternType::Circular => &["circular pattern", "polar pattern", "array"],
            PatternType::Offset => &["inset"],
        })
        .help(Some(crate::sketch_help::pattern_help(kind)))
        .tip(tip)
    }

    pub(crate) fn update_sketch_pattern(&mut self, cx: &mut Cx<'_>, message: PatternMessage) {
        match message {
            PatternMessage::Open(kind) => self.open_pattern(cx, kind),
            PatternMessage::Edit(id) => self.edit_pattern(cx, id),
            PatternMessage::Accept => self.accept_pattern(cx),
            PatternMessage::EditBox(_) => {}
            PatternMessage::CommitBox => {
                self.pattern_edit = None;
                self.apply_typed_numbers(cx);
                self.params.typing = None;
            }
            PatternMessage::Cancel => self.cancel_pattern(cx),
            PatternMessage::Activate(field) => {
                if let Some(edit) = Self::pattern_draft(&cx.read()) {
                    if self.pattern_field != Some(field) {
                        self.pattern_field = Some(field);
                    } else if filled(&edit.pattern, field) {
                        self.pattern_field = None;
                    }
                }
            }
            PatternMessage::Clear(field) => Self::change_pattern(cx, |edit| match field {
                PatternField::Curves => edit.pattern.sources.clear(),
                _ => set_reference(&mut edit.pattern.kind, field, Uuid::nil()),
            }),
            PatternMessage::SetType(kind) => {
                let Some(current) = Self::pattern_draft(&cx.read())
                    .filter(|e| !e.existing)
                    .and_then(|e| slot(type_of(&e.pattern.kind)))
                else {
                    return;
                };
                let Some(target) = slot(kind) else {
                    return;
                };
                self.pattern_field = None;
                Self::change_pattern(cx, |edit| {
                    edit.layouts[current] = edit.pattern.kind.clone();
                    edit.texts.clear();
                    edit.pattern.kind = edit.layouts[target].clone();
                });
            }
            PatternMessage::Flip => {
                let Some(edit) = Self::pattern_draft(&cx.read()).cloned() else {
                    return;
                };
                let value = match edit.pattern.kind {
                    PatternKind::Linear { .. } => PatternValue::Spacing,
                    PatternKind::Circular { .. } => PatternValue::Angle,
                    PatternKind::Offset { .. } => PatternValue::Distance,
                    PatternKind::Mirror { .. } => return,
                };
                let expression = Self::pattern_field_text(&cx.read(), value).map(|text| {
                    modeling_module::expression::Expression::new(text, Self::units(&cx.read()))
                });
                if let Some(e) = expression.filter(|e| !e.is_plain()) {
                    self.pattern_number_input(cx, value, e.negated().text);
                } else {
                    let number = value.get(&edit.pattern.kind).unwrap_or_default();
                    Self::set_pattern_value(cx, edit.id, value, -number);
                }
            }
            PatternMessage::SecondDirection(on) => {
                let spacing = Self::rounding(&cx.read()).size(10.0, 0.5);
                Self::change_pattern(cx, |edit| {
                    if let PatternKind::Linear { second, .. } = &mut edit.pattern.kind {
                        *second = on.then_some(PatternRow {
                            direction: Y_AXIS,
                            count: 2,
                            spacing,
                        });
                    }
                    edit.texts.remove(&PatternValue::SecondCount);
                    edit.texts.remove(&PatternValue::SecondSpacing);
                });
            }
            PatternMessage::Spread(spread) => Self::change_pattern(cx, |edit| {
                if let PatternKind::Circular { spread: s, .. } = &mut edit.pattern.kind {
                    *s = spread;
                }
            }),
        }
    }

    fn open_pattern(&mut self, cx: &mut Cx<'_>, kind: PatternType) {
        if Self::pattern_draft(&cx.read()).is_some() {
            self.update_sketch_pattern(cx, PatternMessage::SetType(kind));
            return;
        }
        if Self::sketch_dialog_open(&cx.read()) || !self.clear_for_dialog(cx) {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let selected = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        let opened = tool::opened(&sketch, kind, Self::rounding(&cx.read()), selected);
        self.start_pattern_dialog(
            cx,
            Uuid::new_v4(),
            opened.pattern,
            opened.layouts,
            opened.field,
        );
        if let Some(reason) = opened.refused {
            self.notify(reason);
        }
    }

    pub(super) fn edit_pattern(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if Self::sketch_dialog_open(&cx.read()) || !self.clear_for_dialog(cx) {
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let Some(pattern) = sketch.pattern(id).cloned() else {
            return;
        };
        let mut layouts = default_layouts(Self::rounding(&cx.read()));
        if let Some(at) = slot(type_of(&pattern.kind)) {
            layouts[at] = pattern.kind.clone();
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_selection.clear();
            });
        self.start_pattern_dialog(cx, id, pattern, layouts, None);
    }

    pub(crate) fn start_pattern_dialog(
        &mut self,
        cx: &mut Cx<'_>,
        id: Uuid,
        pattern: SketchPattern,
        layouts: [PatternKind; 3],
        field: Option<PatternField>,
    ) {
        let existing =
            Self::active_sketch(&cx.read()).is_some_and(|(_, stored)| stored.pattern(id).is_some());
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        self.pattern_field = field;
        Self::write_pattern(
            cx,
            PatternDraft {
                id,
                opened: pattern.clone(),
                existing,
                pattern,
                layouts,
                texts: BTreeMap::new(),
                history,
                preview_from: None,
            },
        );
    }

    /// Changes the open dialog, previewing its pattern in the sketch when that changed.
    pub(crate) fn change_pattern(cx: &mut Cx<'_>, change: impl FnOnce(&mut PatternDraft)) {
        let Some(before) = Self::pattern_draft(&cx.read()).cloned() else {
            return;
        };
        let mut edit = before.clone();
        change(&mut edit);
        if let Some((_, sketch)) = Self::active_sketch(&cx.read()) {
            edit.pattern
                .keep_polygons_whole(&sketch, &before.pattern.kind);
        }
        if edit.pattern != before.pattern {
            Self::write_pattern(cx, edit);
        } else if edit != before {
            Self::commit_session(cx, SessionChange::SetSketchPattern(Some(edit)));
        }
    }

    /// Writes the dialog's pattern into the draft in place of its previous preview, so values typed on the way delete nothing.
    fn write_pattern(cx: &mut Cx<'_>, mut edit: PatternDraft) {
        if let Some(at) = edit
            .preview_from
            .filter(|at| Self::draft(&cx.read()).is_some_and(|d| d.history.len() == at + 1))
        {
            Self::commit_session(cx, SessionChange::RevertDraft(at));
        }
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let change = tool::change(&sketch, edit.id, &mut edit.pattern);
        let expressions = Self::pattern_expressions(&cx.read(), step, &edit);
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        let changed = change.is_some();
        let written = changed || !expressions.is_empty();
        if let Some(change) = change {
            Self::edit_sketch(cx, step, vec![change]);
        }
        // The expressions join the pattern's undo step, so its preview reads them and a revert drops them.
        let write = if changed {
            expressions::edits
        } else {
            expressions::undo_step
        };
        if !expressions.is_empty() {
            let writes = write(Self::persistent(&cx.read()), true, expressions);
            Self::commit_writes(cx, writes);
        }
        edit.preview_from = written.then_some(history);
        Self::commit_session(cx, SessionChange::SetSketchPattern(Some(edit)));
    }

    /// The draft step's expressions of the values typed into the dialog, where they differ from what the step holds.
    fn pattern_expressions(
        cx: &ViewCx<'_>,
        step: Uuid,
        edit: &PatternDraft,
    ) -> Vec<modeling_module::persistent_data::ModelingTransaction> {
        PatternValue::of(&edit.pattern.kind)
            .iter()
            .filter_map(|value| {
                let input = Input::SketchPattern {
                    pattern: edit.id,
                    value: *value,
                };
                let expression = Self::typed_expression(cx, edit.texts.get(value)?);
                Self::tool(cx).expression_edit(step, input, expression)
            })
            .collect()
    }

    /// Keeps the pattern and stores the expressions typed into its fields.
    fn accept_pattern(&mut self, cx: &mut Cx<'_>) {
        if self.pattern_blocker(&cx.read()).is_some() {
            return;
        }
        let Some(edit) = Self::pattern_draft(&cx.read()).cloned() else {
            return;
        };
        let Some((sketch, now)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let opened = Self::sketch_opened(&cx.read(), edit.history).cloned();
        if let Some(opened) = opened {
            let name = pattern_name(&now, edit.id, &edit.pattern.kind);
            self.name_losses(cx, sketch, [&opened, &now], &[edit.id], &name);
        }
        for (value, text) in &edit.texts {
            if PatternValue::of(&edit.pattern.kind).contains(value) {
                let input = Input::SketchPattern {
                    pattern: edit.id,
                    value: *value,
                };
                Self::set_step_expression(
                    cx,
                    sketch,
                    input,
                    Self::typed_expression(&cx.read(), text),
                );
            }
        }
        self.close_pattern_dialog(cx);
    }

    /// The picking field of the open pattern dialog, `None` while it holds no pick.
    pub(crate) fn pattern_field_filled(&self, cx: &ViewCx<'_>) -> Option<PatternField> {
        self.pattern_field
            .filter(|field| Self::pattern_draft(cx).is_some_and(|e| filled(&e.pattern, *field)))
    }

    /// Whether the open pattern dialog's pattern or typed values differ from what it opened with.
    pub(crate) fn pattern_changed(cx: &ViewCx<'_>) -> bool {
        Self::pattern_draft(cx)
            .is_some_and(|edit| edit.pattern != edit.opened || !edit.texts.is_empty())
    }

    fn cancel_pattern(&mut self, cx: &mut Cx<'_>) {
        let Some(history) = Self::pattern_draft(&cx.read()).map(|e| e.history) else {
            return;
        };
        Self::commit_session(cx, SessionChange::RevertDraft(history));
        self.close_pattern_dialog(cx);
    }

    fn close_pattern_dialog(&mut self, cx: &mut Cx<'_>) {
        self.pattern_field = None;
        self.focused_pattern = None;
        self.pattern_edit = None;
        self.pattern_target = None;
        if Self::pattern_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchPattern(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.highlighted.clear();
                s.inbox.sketch_region_curves = None;
                s.inbox.sketch_curves_only = false;
                s.tools.sketch_region_hover.clear();
            });
    }

    /// Routes clicked sketch geometry to the active field. Runs after every message.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn apply_pattern_picks(&mut self, cx: &mut Cx<'_>) {
        if Self::pattern_draft(&cx.read()).is_some()
            && Self::session(&cx.read())
                .active_sketch
                .is_none_or(|id| !Self::drafting(&cx.read(), id))
        {
            self.close_pattern_dialog(cx);
            return;
        }
        let region = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .take(|request| match request {
                        ViewRequest::RegionClicked(region) => Some(region.clone()),
                        _ => None,
                    })
                    .pop()
            })
            .flatten();
        if Self::pattern_draft(&cx.read()).is_none() {
            return;
        }
        let Some(field) = self.pattern_field else {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.tools.sketch_selection.clear();
                    s.tools.sketch_boxed = false;
                });
            return;
        };
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let before = Self::pattern_draft(&cx.read()).map(|edit| edit.pattern.clone());
        let region_clicked = region.is_some();
        if let Some(boundary) = region.filter(|_| field == PatternField::Curves) {
            let profile = build_profile(step, &sketch);
            let mut taken = Err(None);
            Self::change_pattern(cx, |edit| {
                taken = tool::take_region(&sketch, edit.id, &mut edit.pattern, &profile, &boundary);
            });
            match taken {
                Ok(left_out) => {
                    if let Some(left_out) = left_out {
                        self.notify(left_out);
                    }
                }
                Err(reason) => self.refuse_pattern_pick(reason),
            }
        }
        // A box adds what the field takes and passes over the rest, a click toggles its pick.
        let (mut picks, boxed) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                (
                    std::mem::take(&mut s.tools.sketch_selection),
                    std::mem::take(&mut s.tools.sketch_boxed),
                )
            })
            .unwrap_or_default();
        if boxed && field == PatternField::Curves {
            let picks = std::mem::take(&mut picks);
            let mut refused = None;
            Self::change_pattern(cx, |edit| {
                refused = tool::take_box(&sketch, edit.id, &mut edit.pattern, picks);
            });
            if refused.is_some() {
                self.refuse_pattern_pick(refused);
            }
        }
        if boxed && !picks.is_empty() {
            // A box takes the curve over a projected edge alone, as a click does.
            let coverings = sketch.coverings();
            picks.retain(
                |pick| !matches!(pick, SketchPick::Entity(id) if coverings.of(*id).is_some()),
            );
        }
        let mut filled = false;
        for pick in picks {
            let mut taken = Ok(());
            Self::change_pattern(cx, |edit| {
                taken = tool::take(&sketch, edit.id, &mut edit.pattern, field, pick);
            });
            match taken {
                Ok(()) => filled |= field != PatternField::Curves,
                Err(_) if boxed => {}
                Err(reason) => self.refuse_pattern_pick(reason),
            }
        }
        // A field that holds one pick ends picking once a click fills it, like the step dialogs.
        if filled {
            self.pattern_field = None;
        }
        let after = Self::pattern_draft(&cx.read()).map(|edit| &edit.pattern);
        if after.is_some_and(|pattern| complete(pattern) && Some(pattern) != before.as_ref()) {
            self.pattern_fit_pending = true;
        }
        // A region or a box picks a whole set of curves at once, so a Mirror goes on to its line like after a preselection.
        let set_added = field == PatternField::Curves
            && (region_clicked || boxed)
            && after
                .zip(before.as_ref())
                .is_some_and(|(after, before)| after.sources.len() > before.sources.len());
        if set_added
            && after
                .is_some_and(|p| matches!(p.kind, PatternKind::Mirror { axis } if axis.is_nil()))
        {
            self.pattern_field = Some(PatternField::MirrorLine);
        }
    }

    /// Tells why the open dialog took no pick, as far as there is a reason to give.
    fn refuse_pattern_pick(&mut self, reason: Option<String>) {
        if let Some(reason) = reason {
            self.notify(reason);
        }
        self.blink_prompt();
    }

    /// Shows the dialog's curves and references in the view. Runs after every message.
    pub(crate) fn sync_pattern_highlight(&self, cx: &ViewCx<'_>) {
        let Some(edit) = Self::pattern_draft(cx) else {
            return;
        };
        let mut picks: Vec<SketchPick> = edit
            .pattern
            .sources
            .iter()
            .map(|id| SketchPick::Entity(*id))
            .collect();
        for reference in edit.pattern.kind.references() {
            picks.push(match edit.pattern.kind {
                PatternKind::Circular { .. } => SketchPick::Point(reference),
                _ => SketchPick::Entity(reference),
            });
        }
        let region_curves = (self.pattern_field == Some(PatternField::Curves))
            .then(|| Self::active_sketch(cx))
            .flatten()
            .map(|(_, sketch)| edit.pattern.copyable(&sketch));
        let curves_only = self
            .pattern_field
            .is_some_and(|field| field != PatternField::Center);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.highlighted = picks;
                if region_curves.is_none() {
                    s.tools.sketch_region_hover.clear();
                }
                s.inbox.sketch_region_curves = region_curves;
                s.inbox.sketch_curves_only = curves_only;
            });
    }

    /// Why the pattern dialog cannot be accepted, `None` when it can.
    pub(crate) fn pattern_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let edit = Self::pattern_draft(cx)?;
        let missing = tool::missing(&edit.pattern);
        if missing.is_some() {
            return missing;
        }
        if edit.texts.iter().any(|(value, text)| {
            self.parse_field(cx, Field::SketchPattern(*value), text)
                .is_none()
        }) {
            return Some("Fix the values first.");
        }
        let (_, sketch) = Self::active_sketch(cx)?;
        self.judge_pattern(sketch, edit.id).judged.refusal()
    }

    /// How `sketch` takes its pattern `id`, judged again only once one of them changed.
    fn judge_pattern(&self, sketch: Sketch, id: Uuid) -> std::cell::Ref<'_, JudgedPattern> {
        let known = self
            .judged_pattern
            .borrow()
            .as_ref()
            .is_some_and(|judged| judged.id == id && judged.sketch == sketch);
        if !known {
            *self.judged_pattern.borrow_mut() = Some(JudgedPattern {
                judged: tool::judge(&sketch, id),
                id,
                sketch,
            });
        }
        std::cell::Ref::map(self.judged_pattern.borrow(), |judged| {
            judged.as_ref().expect("judged above")
        })
    }

    /// Whether the prompt of the open pattern dialog already says `message`: that there are too many copies, or the too large offset warning of only the offset it names.
    pub(crate) fn prompts_warning(cx: &ViewCx<'_>, message: &str) -> bool {
        use modeling_module::operation::sketch_pattern::{OFFSET_TOO_LARGE, TOO_MANY_COPIES};
        if message == TOO_MANY_COPIES {
            return Self::pattern_draft(cx).is_some_and(|edit| complete(&edit.pattern));
        }
        if message != OFFSET_TOO_LARGE {
            return false;
        }
        let (Some(edit), Some((_, sketch))) = (Self::pattern_draft(cx), Self::active_sketch(cx))
        else {
            return false;
        };
        let mut too_large = sketch
            .patterns
            .iter()
            .filter(|(id, _)| sketch.offset_too_large(*id).is_some())
            .map(|(id, _)| *id);
        too_large.next() == Some(edit.id) && too_large.next().is_none()
    }

    /// The prompt naming the curve an offset's distance is too large for.
    fn offset_trouble(&self, cx: &ViewCx<'_>) -> Option<String> {
        let edit = Self::pattern_draft(cx).filter(|edit| !edit.pattern.sources.is_empty())?;
        let (_, sketch) = Self::active_sketch(cx)?;
        let judged = self.judge_pattern(sketch, edit.id);
        judged.judged.too_large_for(&judged.sketch)
    }

    /// Whether the open dialog's pattern stays within the instance cap with `value` set to `shown`.
    pub(crate) fn pattern_fits(cx: &ViewCx<'_>, value: PatternValue, shown: f64) -> bool {
        Self::pattern_draft(cx).is_none_or(|edit| {
            let mut kind = edit.pattern.kind.clone();
            value.set(&mut kind, shown);
            kind.fits()
        })
    }

    /// The text a pattern number field shows: what was typed, its expression, else its value.
    pub(crate) fn pattern_field_text(cx: &ViewCx<'_>, value: PatternValue) -> Option<String> {
        let edit = Self::pattern_draft(cx)?;
        if let Some(text) = edit.texts.get(&value) {
            return Some(text.clone());
        }
        let input = Input::SketchPattern {
            pattern: edit.id,
            value,
        };
        let expression = Self::draft(cx).and_then(|d| {
            d.item
                .expressions
                .iter()
                .find(|(i, _)| *i == input)
                .map(|(_, e)| Self::formula_text(cx, e, value.number().unit()))
        });
        expression.or_else(|| {
            value
                .get(&edit.pattern.kind)
                .map(|v| Self::value_text(cx, value.number().unit(), v))
        })
    }

    /// `value` of the open dialog when typing into it started and as it is now, in mm or degrees.
    pub(crate) fn pattern_started_and_now(
        &self,
        cx: &ViewCx<'_>,
        value: PatternValue,
    ) -> [Option<f64>; 2] {
        let typing = self.pattern_edit.as_ref().filter(|e| e.value == value);
        let now = Self::pattern_draft(cx).and_then(|edit| value.get(&edit.pattern.kind));
        [typing.and_then(|edit| value.get(&edit.kind)), now]
    }

    /// Sets `value` of the open pattern `id` to a plain number, in place of what was typed or the expression it read.
    pub(crate) fn set_pattern_value(cx: &mut Cx<'_>, id: Uuid, value: PatternValue, number: f64) {
        let text = Self::value_text(&cx.read(), value.number().unit(), number);
        Self::change_pattern(cx, |edit| {
            if edit.id == id {
                edit.texts.insert(value, text);
                value.set(&mut edit.pattern.kind, number);
            }
        });
    }

    /// Writes a handle drag's `number` into `value` of the open pattern `id`, skipping numbers the pattern can't take, and remembers what the drag found for Esc.
    pub(crate) fn drag_pattern_value(
        &mut self,
        cx: &mut Cx<'_>,
        id: Uuid,
        value: PatternValue,
        number: f64,
        first: bool,
    ) {
        if first || self.pattern_drag_start.is_none() {
            self.pattern_drag_start = PatternEdit::of(&cx.read(), value);
        }
        let number = Self::pattern_draft(&cx.read())
            .map_or(number, |edit| edit.pattern.kind.capped(value, number));
        if value.accepts(number) && Self::pattern_fits(&cx.read(), value, number) {
            Self::set_pattern_value(cx, id, value, number);
        }
    }

    /// Takes typed text of a pattern number field, previewing it when it evaluates.
    pub(crate) fn pattern_number_input(&self, cx: &mut Cx<'_>, value: PatternValue, text: String) {
        // Text the field refuses applies nothing, so the value goes back to the one typing started from.
        let parsed = self
            .parse_field(&cx.read(), Field::SketchPattern(value), &text)
            .or_else(|| {
                self.pattern_edit
                    .as_ref()
                    .filter(|edit| edit.value == value)
                    .and_then(|edit| value.get(&edit.kind))
            });
        Self::change_pattern(cx, |edit| {
            edit.texts.insert(value, text);
            if let Some(shown) = parsed {
                value.set(&mut edit.pattern.kind, shown);
            }
        });
    }

    /// The pattern dialog in place of the Sketch dialog.
    pub(crate) fn pattern_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use icara::caption;
        use iced::widget::{column, row};

        let edit = Self::pattern_draft(cx)?;
        let (step, sketch) = Self::active_sketch(cx)?;
        let kind = type_of(&edit.pattern.kind);
        let offset = kind == PatternType::Offset;
        let picking = self
            .pattern_field
            .filter(|field| !filled(&edit.pattern, *field));
        let prompt = picking.map_or_else(
            || {
                self.pattern_blocker(cx)
                    .unwrap_or("Set the values, then press Accept.")
            },
            |field| tool::pick_prompt(&edit.pattern.kind, field),
        );
        let prompt = self
            .offset_trouble(cx)
            .unwrap_or_else(|| prompt.to_string());
        let segment = |label, kind_of| {
            icara::segment_button(
                label,
                kind == kind_of,
                Some(Message::SketchPattern(PatternMessage::SetType(kind_of))),
            )
        };
        let types: iced::Element<'a, Message> = if edit.existing {
            iced::widget::text(pattern_symbol(kind).1)
                .size(icara::theme::TEXT_BODY)
                .into()
        } else {
            row![
                segment("Mirror", PatternType::Mirror),
                segment("Linear", PatternType::Linear),
                segment("Circular", PatternType::Circular),
            ]
            .into()
        };
        let body = column![]
            .push((!offset).then(|| caption("Type", types)))
            .push(pick_field(
                &sketch,
                edit,
                self.pattern_field,
                PatternField::Curves,
            ))
            .push(self.pattern_layout(cx, &sketch, edit))
            .spacing(8);
        let accept = self
            .pattern_blocker(cx)
            .is_none()
            .then_some(Message::SketchPattern(PatternMessage::Accept));
        // An always present status slot keeps the fields' widget state when a line comes or goes.
        let body = column![
            Self::step(cx, step).map(|step| self.step_status(cx, &step)),
            body
        ];
        let mut named = sketch.clone();
        if named.pattern(edit.id).is_none() {
            named.patterns.push((edit.id, edit.pattern.clone()));
        }
        let hints = self.number_hints(
            cx,
            PatternValue::of(&edit.pattern.kind).iter().map(|value| {
                (
                    Field::SketchPattern(*value),
                    value.label(),
                    Self::pattern_field_text(cx, *value),
                )
            }),
        );
        Some(
            icara::Dialog::new(pattern_name(&named, edit.id, &edit.pattern.kind), body)
                .hint(Some(self.prompt_above_footer(prompt, hints)))
                .hold(&edit.id)
                .actions(
                    (
                        "Cancel",
                        Some(Message::SketchPattern(PatternMessage::Cancel)),
                    ),
                    ("Accept", accept),
                ),
        )
    }

    /// The fields of the dialog's pattern type below its curves.
    fn pattern_layout<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sketch: &Sketch,
        edit: &PatternDraft,
    ) -> iced::Element<'a, Message> {
        use icara::caption;
        use iced::widget::{column, row};

        let message = Message::SketchPattern;
        let flipped = |value| {
            row![
                iced::widget::container(self.pattern_number(cx, value)).width(iced::Length::Fill),
                icara::segment_button("Flip", false, Some(message(PatternMessage::Flip))),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Top)
        };
        let mut body = column![].spacing(8);
        match &edit.pattern.kind {
            PatternKind::Mirror { .. } => {
                body = body.push(pick_field(
                    sketch,
                    edit,
                    self.pattern_field,
                    PatternField::MirrorLine,
                ));
            }
            PatternKind::Linear { second, .. } => {
                body = body
                    .push(pick_field(
                        sketch,
                        edit,
                        self.pattern_field,
                        PatternField::Direction,
                    ))
                    .push(self.pattern_number(cx, PatternValue::Count))
                    .push(flipped(PatternValue::Spacing))
                    .push(icara::checkbox(
                        "Second direction",
                        second.is_some(),
                        move |on| message(PatternMessage::SecondDirection(on)),
                    ));
                if second.is_some() {
                    body = body
                        .push(pick_field(
                            sketch,
                            edit,
                            self.pattern_field,
                            PatternField::SecondDirection,
                        ))
                        .push(self.pattern_number(cx, PatternValue::SecondCount))
                        .push(self.pattern_number(cx, PatternValue::SecondSpacing));
                }
            }
            PatternKind::Circular { spread, .. } => {
                let spread_button = |label, value: AngleSpread| {
                    icara::segment_button(
                        label,
                        *spread == value,
                        Some(message(PatternMessage::Spread(value))),
                    )
                };
                body = body
                    .push(pick_field(
                        sketch,
                        edit,
                        self.pattern_field,
                        PatternField::Center,
                    ))
                    .push(self.pattern_number(cx, PatternValue::Count))
                    .push(flipped(PatternValue::Angle))
                    .push(caption(
                        "Angle is",
                        row![
                            spread_button("In total", AngleSpread::Total),
                            spread_button("Per copy", AngleSpread::Step),
                        ],
                    ));
            }
            PatternKind::Offset { .. } => {
                body = body.push(flipped(PatternValue::Distance));
            }
        }
        body.into()
    }

    fn pattern_number<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        value: PatternValue,
    ) -> iced::Element<'a, Message> {
        self.number_field(
            cx,
            Field::SketchPattern(value),
            value.label(),
            Self::pattern_field_text(cx, value).unwrap_or_default(),
            Some(Message::Number(crate::numbers::NumberMessage::Submit)),
            Some(pattern_field_id(value)),
        )
    }

    /// The number of the open pattern dialog that typing goes to: the one Tab moved to, else the first.
    pub(crate) fn pattern_typing_target(&self, cx: &ViewCx<'_>) -> Option<PatternValue> {
        let values = PatternValue::of(&Self::pattern_draft(cx)?.pattern.kind);
        self.pattern_target
            .filter(|value| values.contains(value))
            .or_else(|| values.first().copied())
    }

    /// Remembers what the pattern held before typing into `value`, unless typing into it already started.
    pub(crate) fn note_pattern_edit(&mut self, cx: &ViewCx<'_>, value: PatternValue) {
        if self.pattern_edit.as_ref().is_some_and(|e| e.value == value) {
            return;
        }
        self.pattern_edit = PatternEdit::of(cx, value);
    }

    /// Esc while typing into a pattern number: puts back what it held when typing started.
    pub(crate) fn cancel_pattern_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(edit) = self.pattern_edit.take() else {
            return false;
        };
        Self::restore_pattern(cx, edit);
        true
    }

    /// Puts back what the pattern and the text of `edit`'s value held when `edit` was noted.
    pub(crate) fn restore_pattern(cx: &mut Cx<'_>, edit: PatternEdit) {
        Self::change_pattern(cx, |draft| {
            draft.pattern.kind = edit.kind;
            match edit.text {
                Some(text) => draft.texts.insert(edit.value, text),
                None => draft.texts.remove(&edit.value),
            };
        });
    }

    /// The numbers of the open pattern dialog, none without one.
    pub(crate) fn pattern_values(cx: &ViewCx<'_>) -> Vec<PatternValue> {
        Self::pattern_draft(cx)
            .map_or_default(|draft| PatternValue::of(&draft.pattern.kind).to_vec())
    }

    /// The number of the open pattern dialog that is typed into, else the one typing goes to.
    pub(crate) fn current_pattern_value(&self, cx: &ViewCx<'_>) -> Option<PatternValue> {
        self.pattern_edit
            .as_ref()
            .map(|edit| edit.value)
            .or(self.focused_pattern)
            .or_else(|| self.pattern_typing_target(cx))
            .filter(|_| Self::pattern_draft(cx).is_some())
    }

    /// A character typed outside text fields: replaces the dialog's number that takes typing with `text`, or adds it to the number already typed into, and opens it for more, in its box while it shows.
    pub(crate) fn type_pattern_key(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        let target = self.pattern_typing_target(&cx.read())?;
        let value = self.pattern_edit.as_ref().map(|edit| edit.value);
        let held = value.and_then(|value| Self::pattern_field_text(&cx.read(), value));
        let typed = format!("{}{text}", held.unwrap_or_default());
        let value = value.unwrap_or(target);
        self.note_pattern_edit(&cx.read(), value);
        self.update_number_text(cx, Field::SketchPattern(value), typed);
        let in_box = self.pattern_box_takes(&cx.read(), value);
        if let Some(edit) = &mut self.pattern_edit {
            edit.in_box = in_box;
        }
        let id = if in_box {
            iced::widget::Id::new(crate::pattern_boxes::PATTERN_BOX_FIELD)
        } else {
            self.focused_pattern = Some(value);
            cx.request(workspace::Request::ShowDialogInputs);
            pattern_field_id(value)
        };
        Some(
            icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id)),
        )
    }

    /// Tells that picked copies stay, since they follow their pattern.
    pub(crate) fn notify_copies(&mut self, sketch: &Sketch, picks: &[SketchPick]) {
        if let Some(refusal) = copies_refusal(sketch, picks) {
            self.notify(refusal);
        }
    }

    /// Debug summary of the patterns of the active sketch and the open dialog.
    #[cfg(debug_driver)]
    pub(crate) fn pattern_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return String::new();
        };
        let patterns: Vec<String> = sketch
            .patterns
            .iter()
            .map(|(id, p)| {
                let distance = match p.kind {
                    PatternKind::Offset { distance, .. } => format!(" distance={distance}"),
                    _ => String::new(),
                };
                format!(
                    "{} sources={} copies={}{distance}",
                    pattern_name(&sketch, *id, &p.kind),
                    p.sources.len(),
                    sketch
                        .pattern_copies()
                        .iter()
                        .filter(|(c, copy)| copy.pattern == *id && sketch.entity(*c).is_some())
                        .count()
                )
            })
            .collect();
        let dialog = Self::pattern_draft(cx).map(|e| {
            format!(
                "dialog={:?} existing={} field={:?} sources={} blocker={:?} curves={:?}",
                type_of(&e.pattern.kind),
                e.existing,
                self.pattern_field,
                e.pattern.sources.len(),
                self.pattern_blocker(cx),
                source_names(&sketch, &e.pattern)
            )
        });
        format!("patterns=[{}] {dialog:?}", patterns.join("; "))
    }
}

/// A number of the pattern dialog being typed into, with what the pattern held when typing started.
#[derive(Debug, Clone)]
pub struct PatternEdit {
    pub(crate) value: PatternValue,
    kind: PatternKind,
    text: Option<String>,
    /// Whether the text goes into the offset box rather than the dialog field.
    pub(crate) in_box: bool,
}

impl PatternEdit {
    /// What the open pattern dialog holds now for `value`.
    pub(crate) fn of(cx: &ViewCx<'_>, value: PatternValue) -> Option<Self> {
        PartWorkspace::pattern_draft(cx).map(|draft| Self {
            value,
            kind: draft.pattern.kind.clone(),
            text: draft.texts.get(&value).cloned(),
            in_box: false,
        })
    }
}

/// The id of the pattern dialog's field of `value`.
pub fn pattern_field_id(value: PatternValue) -> iced::widget::Id {
    iced::widget::Id::from(format!("pattern-number-{}", value.label()))
}

/// The selection field of one pick input of the pattern dialog.
fn pick_field<'a>(
    sketch: &Sketch,
    edit: &PatternDraft,
    active: Option<PatternField>,
    field: PatternField,
) -> iced::Element<'a, Message> {
    let summary = match field {
        PatternField::Curves => {
            let mut names = source_names(sketch, &edit.pattern);
            match names.len() {
                0 => None,
                1 => names.pop(),
                n => Some(format!("{n} selected")),
            }
        }
        _ => reference(&edit.pattern.kind, field)
            .filter(|id| !id.is_nil())
            .map(|id| {
                let pick = if field == PatternField::Center {
                    SketchPick::Point(id)
                } else {
                    SketchPick::Entity(id)
                };
                element_name(sketch, pick)
            }),
    };
    let placeholder = match field {
        PatternField::Curves => "Pick curves",
        PatternField::Center => "Pick a point",
        _ => "Pick a line",
    };
    icara::selection_field(field.label(), summary, placeholder)
        .active(active == Some(field))
        .on_activate(Message::SketchPattern(PatternMessage::Activate(field)))
        .on_clear(Message::SketchPattern(PatternMessage::Clear(field)))
        .into()
}
