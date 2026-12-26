//! Sketch patterns: the Pattern toolbar group, the pattern dialog and its live preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::numbers::{Field, Input};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRow, PatternValue, SketchPattern,
};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::profile::build_profile;
use modeling_module::session_data::{PatternDraft, SessionChange};
use modeling_module::tool::sizes::Rounding;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;
use workspace_kit::views::open_dialog_tip;

/// A pick input of the pattern dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternField {
    Curves,
    Direction,
    SecondDirection,
    Center,
    MirrorLine,
}

impl PatternField {
    const fn label(self) -> &'static str {
        match self {
            Self::Curves => "Curves",
            Self::Direction => "Direction",
            Self::SecondDirection => "Direction 2",
            Self::Center => "Center",
            Self::MirrorLine => "Mirror line",
        }
    }
}

/// What the pattern dialog last judged, see `judge_pattern`.
#[derive(Debug)]
pub struct JudgedPattern {
    sketch: Sketch,
    id: Uuid,
    /// Why the pattern can't be accepted, `None` when the sketch solves with it.
    unsolved: Option<&'static str>,
    /// The source the offset's distance is too large for.
    too_large: Option<Uuid>,
}

/// The kind of sketch pattern a dialog makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternType {
    Mirror,
    Linear,
    Circular,
    Offset,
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

pub const fn type_of(kind: &PatternKind) -> PatternType {
    match kind {
        PatternKind::Mirror { .. } => PatternType::Mirror,
        PatternKind::Linear { .. } => PatternType::Linear,
        PatternKind::Circular { .. } => PatternType::Circular,
        PatternKind::Offset { .. } => PatternType::Offset,
    }
}

/// Where the layout of a type the dialog switches between is kept, `None` for an offset.
const fn slot(kind: PatternType) -> Option<usize> {
    match kind {
        PatternType::Mirror => Some(0),
        PatternType::Linear => Some(1),
        PatternType::Circular => Some(2),
        PatternType::Offset => None,
    }
}

const fn default_layouts(rounding: Rounding) -> [PatternKind; 3] {
    [
        PatternKind::Mirror { axis: Uuid::nil() },
        PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count: 3,
                spacing: rounding.size(10.0, 0.5),
            },
            second: None,
        },
        PatternKind::Circular {
            center: ORIGIN,
            count: 6,
            angle: std::f64::consts::TAU,
            spread: AngleSpread::Total,
        },
    ]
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

/// "Linear pattern 2", numbered among patterns of the same type.
pub fn pattern_name(sketch: &Sketch, id: Uuid, kind: &PatternKind) -> String {
    let name = match kind {
        PatternKind::Mirror { .. } => "Mirror",
        PatternKind::Linear { .. } => "Linear pattern",
        PatternKind::Circular { .. } => "Circular pattern",
        PatternKind::Offset { .. } => "Offset",
    };
    let number = sketch
        .patterns
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, p)| type_of(&p.kind) == type_of(kind))
        .count()
        + 1;
    format!("{name} {number}")
}

/// Whether every reference of the pattern is picked and it has curves to copy.
fn complete(pattern: &SketchPattern) -> bool {
    !pattern.sources.is_empty() && pattern.kind.references().iter().all(|r| !r.is_nil())
}

fn filled(pattern: &SketchPattern, field: PatternField) -> bool {
    match field {
        PatternField::Curves => !pattern.sources.is_empty(),
        _ => reference(&pattern.kind, field).is_some_and(|id| !id.is_nil()),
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
        if kind == PatternType::Offset {
            self.open_offset(cx);
            return;
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let layouts = default_layouts(Self::rounding(&cx.read()));
        let Some(at) = slot(kind) else {
            return;
        };
        let mut pattern = SketchPattern::new(Vec::new(), layouts[at].clone());
        let mut picks: Vec<Uuid> = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) => Some(id),
                SketchPick::Point(_) => None,
            })
            .collect();
        // A selected construction line is the mirror line, as construction lines rarely get copied.
        let axis = (kind == PatternType::Mirror)
            .then(|| {
                picks.iter().rev().copied().find(|id| {
                    sketch.construction.contains(id)
                        && matches!(sketch.entity(*id), Some(SketchEntity::Line { .. }))
                })
            })
            .flatten();
        if let Some(axis) = axis {
            picks.retain(|id| *id != axis);
            pattern.kind = PatternKind::Mirror { axis };
        }
        let refused = picks
            .iter()
            .find_map(|id| curve_refusal(&sketch, &pattern, *id));
        add_curves(&sketch, &mut pattern, picks);
        let field = if pattern.sources.is_empty() || axis.is_some() {
            PatternField::Curves
        } else {
            match kind {
                PatternType::Mirror => PatternField::MirrorLine,
                PatternType::Linear => PatternField::Direction,
                PatternType::Circular => PatternField::Center,
                PatternType::Offset => PatternField::Curves,
            }
        };
        self.start_pattern_dialog(cx, Uuid::new_v4(), pattern, layouts, Some(field));
        if let Some(reason) = refused {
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
        let stored = sketch.pattern(edit.id);
        if stored.is_none_or(|p| p.sources != edit.pattern.sources) {
            edit.pattern.resolve_offset_sides(&sketch, stored);
        }
        let change = if complete(&edit.pattern) {
            (stored != Some(&edit.pattern)).then(|| SketchChange::SetPattern {
                id: edit.id,
                pattern: edit.pattern.clone(),
            })
        } else {
            stored.map(|_| SketchChange::DeletePattern { id: edit.id })
        };
        let expressions = Self::pattern_expressions(&cx.read(), step, &edit);
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        let written = match change {
            Some(change) => {
                Self::edit_sketch(cx, step, vec![change]);
                true
            }
            None if !expressions.is_empty() => {
                Self::commit_session(cx, SessionChange::CheckpointDraft);
                true
            }
            None => false,
        };
        // The expressions join the pattern's undo step, so its preview reads them and a revert drops them.
        for edit in expressions {
            Self::commit_session(cx, SessionChange::EditDraft(edit));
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
        let Some(draft) = Self::draft(cx).filter(|d| d.item.id == step) else {
            return Vec::new();
        };
        PatternValue::of(&edit.pattern.kind)
            .iter()
            .filter_map(|value| {
                let input = Input::SketchPattern {
                    pattern: edit.id,
                    value: *value,
                };
                let expression = Self::typed_expression(cx, edit.texts.get(value)?);
                let held = draft
                    .item
                    .expressions
                    .iter()
                    .find(|(i, _)| *i == input)
                    .map(|(_, e)| e);
                (held != expression.as_ref()).then_some(
                    modeling_module::persistent_data::ModelingTransaction::SetExpression {
                        step_id: step,
                        input,
                        expression,
                        settled: None,
                    },
                )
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
            let mut toggled = false;
            let mut follows = false;
            let mut added = false;
            Self::change_pattern(cx, |edit| {
                let mut pattern = edit.pattern.clone();
                toggled = pattern.toggle_region(&sketch, &profile, &boundary)
                    && !branches(&sketch, &pattern);
                follows = pattern
                    .sources
                    .iter()
                    .any(|c| offsets_itself(&sketch, edit, *c));
                toggled &= !follows;
                added = toggled && pattern.sources.len() > edit.pattern.sources.len();
                if toggled {
                    edit.pattern = pattern;
                }
            });
            let grew = Self::pattern_draft(&cx.read()).is_some_and(|edit| {
                matches!(edit.pattern.kind, PatternKind::Offset { .. })
                    && before
                        .as_ref()
                        .is_some_and(|b| b.sources.len() < edit.pattern.sources.len())
            });
            let text = boundary
                .iter()
                .map(|key| key.entity)
                .find(|id| never_offset(&sketch, *id));
            if let Some(text) = text.filter(|_| grew) {
                self.notify(text_left_out(&sketch, text));
            }
            if follows {
                self.notify(follows_refusal(field));
                self.blink_prompt();
            } else if !toggled {
                let refused = Self::pattern_draft(&cx.read())
                    .filter(|edit| {
                        edit.pattern
                            .region_curves(&sketch, &profile, &boundary)
                            .is_empty()
                    })
                    .and_then(|edit| {
                        boundary
                            .iter()
                            .find_map(|key| curve_refusal(&sketch, &edit.pattern, key.entity))
                    });
                if let Some(reason) = refused {
                    self.notify(reason);
                }
                self.blink_prompt();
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
            let mut follows = false;
            Self::change_pattern(cx, |edit| {
                let (left, taken): (Vec<Uuid>, Vec<Uuid>) =
                    entities(picks).partition(|id| offsets_itself(&sketch, edit, *id));
                follows = !left.is_empty();
                add_curves(&sketch, &mut edit.pattern, taken);
            });
            // The box says so, since such a curve looks like any other.
            if follows {
                self.notify(follows_refusal(field));
                self.blink_prompt();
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
            let pick = match Self::pattern_draft(&cx.read())
                .map(|edit| taken_pick(&sketch, edit, field, pick))
            {
                Some(Ok(pick)) => pick,
                refused => {
                    if !boxed {
                        if let Some(Err(Some(reason))) = refused {
                            self.notify(reason);
                        }
                        self.blink_prompt();
                    }
                    continue;
                }
            };
            let mut taken = true;
            Self::change_pattern(cx, |edit| match (field, pick) {
                (PatternField::Curves, SketchPick::Entity(id))
                    if matches!(edit.pattern.kind, PatternKind::Offset { .. }) =>
                {
                    taken = toggle_chain(&sketch, edit, id);
                }
                (PatternField::Curves, SketchPick::Entity(id)) => {
                    let set = edit.pattern.copy_set(&sketch, id);
                    if set.iter().all(|c| edit.pattern.sources.contains(c)) {
                        edit.pattern.sources.retain(|s| !set.contains(s));
                    } else {
                        for curve in set {
                            if !edit.pattern.sources.contains(&curve) {
                                edit.pattern.sources.push(curve);
                            }
                        }
                    }
                }
                (_, SketchPick::Entity(id) | SketchPick::Point(id)) => {
                    set_reference(&mut edit.pattern.kind, field, id);
                    filled = true;
                }
            });
            if !taken {
                self.blink_prompt();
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

    /// Opens the Offset dialog, its curves taken from the selected curves.
    fn open_offset(&mut self, cx: &mut Cx<'_>) {
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let mut pattern = SketchPattern::new(
            Vec::new(),
            PatternKind::Offset {
                distance: Self::rounding(&cx.read()).size(5.0, 0.25),
                right: Vec::new(),
            },
        );
        let selected = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.tools.sketch_selection)
            })
            .unwrap_or_default();
        let refused = selected.iter().find_map(|pick| match pick {
            SketchPick::Entity(id) => curve_refusal(&sketch, &pattern, *id),
            SketchPick::Point(_) => None,
        });
        add_curves(&sketch, &mut pattern, entities(selected));
        let field = pattern.sources.is_empty().then_some(PatternField::Curves);
        let layouts = default_layouts(Self::rounding(&cx.read()));
        self.start_pattern_dialog(cx, Uuid::new_v4(), pattern, layouts, field);
        if let Some(reason) = refused {
            self.notify(reason);
        }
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
        let offset = matches!(edit.pattern.kind, PatternKind::Offset { .. });
        if edit.pattern.sources.is_empty() {
            return Some(if offset {
                "Pick the curves or regions to offset."
            } else {
                "Pick the curves or regions to copy."
            });
        }
        if !complete(&edit.pattern) {
            return Some(match edit.pattern.kind {
                PatternKind::Mirror { .. } => "Pick the mirror line.",
                PatternKind::Linear { .. } => "Pick a line for the direction.",
                PatternKind::Circular { .. } => "Pick the center point.",
                PatternKind::Offset { .. } => "Pick the curves or regions to offset.",
            });
        }
        if edit.texts.iter().any(|(value, text)| {
            self.parse_field(cx, Field::SketchPattern(*value), text)
                .is_none()
        }) {
            return Some("Fix the values first.");
        }
        let (_, sketch) = Self::active_sketch(cx)?;
        let judged = self.judge_pattern(sketch, edit.id);
        if judged.unsolved.is_some() {
            return judged.unsolved;
        }
        if judged.too_large.is_some() {
            return Some("The distance is too large for a curve.");
        }
        None
    }

    /// How `sketch` takes its pattern `id`, judged again only once one of them changed.
    fn judge_pattern(&self, sketch: Sketch, id: Uuid) -> std::cell::Ref<'_, JudgedPattern> {
        let known = self
            .judged_pattern
            .borrow()
            .as_ref()
            .is_some_and(|judged| judged.id == id && judged.sketch == sketch);
        if !known {
            let unsolved = if sketch.too_many_copies() {
                Some("The patterns of this sketch would make too many copies.")
            } else {
                crate::sketch_dialog::unsolved(solve_sketch(&sketch, None).status)
            };
            *self.judged_pattern.borrow_mut() = Some(JudgedPattern {
                unsolved,
                too_large: sketch.offset_too_large(id),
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
        let curve = judged.too_large?;
        Some(format!(
            "The distance is too large for {}.",
            crate::glyphs::element_name(&judged.sketch, SketchPick::Entity(curve))
        ))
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
        let prompt = match self
            .pattern_field
            .filter(|field| !filled(&edit.pattern, *field))
        {
            Some(PatternField::Curves) if offset => "Pick the curves or regions to offset.",
            Some(PatternField::Curves) => "Pick the curves or regions to copy.",
            Some(PatternField::Direction | PatternField::SecondDirection) => {
                "Pick a line for the direction."
            }
            Some(PatternField::Center) => "Pick the center point.",
            Some(PatternField::MirrorLine) => "Pick the line to mirror across.",
            None => self
                .pattern_blocker(cx)
                .unwrap_or("Set the values, then press Accept."),
        };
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
        if let Some(refusal) = Self::copies_refusal(sketch, picks) {
            self.notify(refusal);
        }
    }

    /// What an edit that skips the copies among `picks` says, `None` when it skips none.
    pub(crate) fn copies_refusal(sketch: &Sketch, picks: &[SketchPick]) -> Option<String> {
        let copy = picks.iter().find_map(|pick| {
            let (SketchPick::Entity(id) | SketchPick::Point(id)) = *pick;
            sketch.pattern_copy(id)
        })?;
        let pattern = sketch.pattern(copy.pattern)?;
        Some(format!(
            "Copies belong to {}. Edit or delete the pattern.",
            pattern_name(sketch, copy.pattern, &pattern.kind)
        ))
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
                crate::glyphs::element_name(sketch, pick)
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

/// The picked line or point of a reference field.
fn reference(kind: &PatternKind, field: PatternField) -> Option<Uuid> {
    match (kind, field) {
        (PatternKind::Linear { first, .. }, PatternField::Direction) => Some(first.direction),
        (PatternKind::Linear { second, .. }, PatternField::SecondDirection) => {
            second.map(|r| r.direction)
        }
        (PatternKind::Circular { center, .. }, PatternField::Center) => Some(*center),
        (PatternKind::Mirror { axis }, PatternField::MirrorLine) => Some(*axis),
        _ => None,
    }
}

const fn set_reference(kind: &mut PatternKind, field: PatternField, id: Uuid) {
    match (kind, field) {
        (PatternKind::Linear { first, .. }, PatternField::Direction) => first.direction = id,
        (
            PatternKind::Linear {
                second: Some(row), ..
            },
            PatternField::SecondDirection,
        ) => {
            row.direction = id;
        }
        (PatternKind::Circular { center, .. }, PatternField::Center) => *center = id,
        (PatternKind::Mirror { axis }, PatternField::MirrorLine) => *axis = id,
        _ => {}
    }
}

/// Whether `edit` is an offset and curve `id`, not yet one of its curves, moves with its copies. The
/// copy of a corner lies on the offsets of both curves there, so it would be placed from itself.
fn offsets_itself(sketch: &Sketch, edit: &PatternDraft, id: Uuid) -> bool {
    matches!(edit.pattern.kind, PatternKind::Offset { .. })
        && !edit.pattern.sources.contains(&id)
        && sketch.follows_copies_of(id, edit.id)
}

/// Why `field` takes no pick that moves with the pattern's own copies.
fn follows_refusal(field: PatternField) -> String {
    format!(
        "{} can't move with the copies this pattern makes.",
        field.label()
    )
}

/// Adds the chain of curve `id` to an offset, without curves that move with its copies, or drops it once the offset holds all of it. `false` when the pick changes nothing.
fn toggle_chain(sketch: &Sketch, edit: &mut PatternDraft, id: Uuid) -> bool {
    let coverings = sketch.coverings();
    let id = coverings.of(id).unwrap_or(id);
    let closed = matches!(
        sketch.entity(id),
        Some(SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. })
    );
    let mut chain = if closed {
        vec![id]
    } else {
        // A projected edge under another curve would branch the chain of that one.
        let mut uncovered = sketch.clone();
        uncovered
            .entities
            .retain(|(id, _)| coverings.of(*id).is_none());
        uncovered.connected_chain(id)
    };
    let copyable = edit.pattern.copyable(sketch);
    chain.retain(|c| copyable.contains(c) && !offsets_itself(sketch, edit, *c));
    let pattern = &mut edit.pattern;
    let before = pattern.sources.clone();
    if pattern.sources.contains(&id) {
        pattern.sources.retain(|s| !chain.contains(s));
    } else {
        pattern
            .sources
            .extend(chain.into_iter().filter(|c| !before.contains(c)));
        if branches(sketch, pattern) {
            pattern.sources = before;
            return false;
        }
    }
    pattern.sources != before
}

/// Adds each of `picks` the pattern may copy to its curves, but no projected edge another curve covers and none that would branch an offset.
fn add_curves(sketch: &Sketch, pattern: &mut SketchPattern, picks: impl IntoIterator<Item = Uuid>) {
    if branches(sketch, pattern) {
        return;
    }
    let offset = matches!(pattern.kind, PatternKind::Offset { .. });
    let coverings = sketch.coverings();
    let mut ends = curve_ends(sketch, &pattern.sources);
    for pick in picks {
        if !pattern.can_copy(sketch, pick) || coverings.of(pick).is_some() {
            continue;
        }
        for curve in pattern.copy_set(sketch, pick) {
            if pattern.sources.contains(&curve) {
                continue;
            }
            let held = ends.len();
            ends.extend(curve_ends(sketch, &[curve]));
            // Only ends beside those of the new curve can have become too many.
            let (_, new) = ends.split_at(held);
            let beside = |at: &&Point2D| new.iter().any(|n| n.distance(**at) <= 1e-6);
            if offset && ends.iter().filter(beside).any(|at| crowded(&ends, *at)) {
                ends.truncate(held);
                continue;
            }
            pattern.sources.push(curve);
        }
    }
}

/// The curves among `picks`.
fn entities(picks: Vec<SketchPick>) -> impl Iterator<Item = Uuid> {
    picks.into_iter().filter_map(|pick| match pick {
        SketchPick::Entity(id) => Some(id),
        SketchPick::Point(_) => None,
    })
}

/// Where the open ones among `curves` end.
fn curve_ends(sketch: &Sketch, curves: &[Uuid]) -> Vec<Point2D> {
    curves
        .iter()
        .filter_map(|id| sketch.end_points(*id))
        .flatten()
        .filter_map(|end| sketch.point_position(end))
        .collect()
}

/// Whether three or more of `ends` lie at `at`.
fn crowded(ends: &[Point2D], at: Point2D) -> bool {
    ends.iter().filter(|b| at.distance(**b) <= 1e-6).count() > 2
}

/// Whether `id` is a text, whose letters Offset can't follow.
fn never_offset(sketch: &Sketch, id: Uuid) -> bool {
    sketch.text(id).is_some()
}

/// That an offset passed over text `id`.
fn text_left_out(sketch: &Sketch, id: Uuid) -> String {
    format!(
        "Offset can't follow letters. {} is left out.",
        crate::glyphs::element_name(sketch, SketchPick::Entity(id))
    )
}

/// Whether three or more of an offset's curves share one end, which it cannot join.
fn branches(sketch: &Sketch, pattern: &SketchPattern) -> bool {
    if !matches!(pattern.kind, PatternKind::Offset { .. }) {
        return false;
    }
    let ends = curve_ends(sketch, &pattern.sources);
    ends.iter().any(|at| crowded(&ends, *at))
}

/// The names of a pattern's curves, a polygon it copies whole named once as the polygon.
pub fn source_names(sketch: &Sketch, pattern: &SketchPattern) -> Vec<String> {
    let mut names = Vec::new();
    let mut polygons: Vec<Uuid> = Vec::new();
    for source in &pattern.sources {
        let whole = sketch.polygon_of(*source).map(|(p, _)| p).filter(|_| {
            let set = pattern.copy_set(sketch, *source);
            set.len() > 1 && set.iter().all(|c| pattern.sources.contains(c))
        });
        match whole {
            Some(polygon) if polygons.contains(&polygon) => {}
            Some(polygon) => {
                polygons.push(polygon);
                names.push(crate::sketch_polygons::polygon_name(sketch, polygon));
            }
            None => names.push(crate::glyphs::element_name(
                sketch,
                SketchPick::Entity(*source),
            )),
        }
    }
    names
}

/// Why the pattern takes no curve `id` as a curve to copy, `None` when it takes it or has no reason to give.
fn curve_refusal(sketch: &Sketch, pattern: &SketchPattern, id: Uuid) -> Option<String> {
    if sketch.pattern_copy(id).is_some() {
        return Some("A pattern's copies can't be copied again. Pick the curves they copy.".into());
    }
    (never_offset(sketch, id) && matches!(pattern.kind, PatternKind::Offset { .. }))
        .then(|| text_left_out(sketch, id))
}

/// What a click fills `field` of the dialog `edit` with: curves to copy, or a line or point outside the pattern.
/// A refused line or point of the right kind carries the reason to show.
fn taken_pick(
    sketch: &Sketch,
    edit: &PatternDraft,
    field: PatternField,
    pick: SketchPick,
) -> Result<SketchPick, Option<String>> {
    let pattern = &edit.pattern;
    let follows = |target| {
        let follows = sketch.follows_copies_of(target, edit.id);
        follows.then(|| follows_refusal(field))
    };
    let taken = match (field, pick) {
        (PatternField::Curves, SketchPick::Entity(target)) => {
            if let Some(reason) = curve_refusal(sketch, pattern, target) {
                return Err(Some(reason));
            }
            if offsets_itself(sketch, edit, target) {
                return Err(Some(follows_refusal(field)));
            }
            pattern.can_copy(sketch, target)
        }
        (PatternField::Center, SketchPick::Point(target)) => {
            return pattern
                .center_pick(sketch, edit.id, target)
                .map(SketchPick::Point)
                .ok_or_else(|| {
                    let copy = sketch.pattern_copy(target).is_some();
                    follows(target).filter(|_| !copy)
                });
        }
        (
            PatternField::Direction | PatternField::SecondDirection | PatternField::MirrorLine,
            SketchPick::Entity(target),
        ) if matches!(sketch.entity(target), Some(SketchEntity::Line { .. })) => {
            // A polygon's side leaves the copy, since the polygon goes into Curves whole.
            if pattern.sources.contains(&target) && pattern.copy_set(sketch, target).len() < 2 {
                return Err(Some(format!(
                    "{} can't also be in Curves. Remove it from Curves first.",
                    field.label()
                )));
            }
            if sketch.pattern_copy(target).is_some() {
                return Err(Some(format!("{} can't be a pattern copy.", field.label())));
            }
            if let Some(reason) = follows(target) {
                return Err(Some(reason));
            }
            true
        }
        _ => false,
    };
    if taken {
        Ok(pick)
    } else {
        Err(None)
    }
}
