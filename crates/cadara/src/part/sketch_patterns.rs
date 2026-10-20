//! Sketch patterns: the Pattern toolbar group, the pattern dialog and its live preview.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::numbers::{Field, Input};
use crate::part::params::PatternKind as PatternType;
use modeling_module::operation::sketch::{
    Sketch, SketchChange, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{
    AngleSpread, PatternKind, PatternRow, PatternValue, SketchPattern,
};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::profile::build_profile;
use modeling_module::session_data::SessionChange;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;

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
    Accept,
    Cancel,
}

/// The open pattern dialog.
#[derive(Debug, Clone)]
pub struct PatternEdit {
    pub sketch: Uuid,
    pub id: Uuid,
    pub pattern: SketchPattern,
    /// The pattern as the dialog opened with it.
    opened: SketchPattern,
    /// The dialog edits a stored pattern, whose type stays since its copies derive from it.
    existing: bool,
    /// Each type's layout, kept while the type changes.
    layouts: [PatternKind; 3],
    pub field: Option<PatternField>,
    /// Text typed into the number fields.
    texts: BTreeMap<PatternValue, String>,
    /// Draft undo steps when the dialog opened, Cancel undoes back to it.
    history: usize,
    /// Draft undo steps before the dialog's newest preview step, `None` while the draft shows no preview.
    preview_from: Option<usize>,
}

pub const fn type_of(kind: &PatternKind) -> PatternType {
    match kind {
        PatternKind::Mirror { .. } => PatternType::Mirror,
        PatternKind::Linear { .. } => PatternType::Linear,
        PatternKind::Circular { .. } => PatternType::Circular,
    }
}

const fn slot(kind: PatternType) -> usize {
    match kind {
        PatternType::Mirror => 0,
        PatternType::Linear => 1,
        PatternType::Circular => 2,
    }
}

const fn default_layouts() -> [PatternKind; 3] {
    [
        PatternKind::Mirror { axis: Uuid::nil() },
        PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count: 3,
                spacing: 10.0,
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
    }
}

/// "Linear pattern 2", numbered among patterns of the same type.
pub fn pattern_name(sketch: &Sketch, id: Uuid, kind: &PatternKind) -> String {
    let name = match kind {
        PatternKind::Mirror { .. } => "Mirror",
        PatternKind::Linear { .. } => "Linear pattern",
        PatternKind::Circular { .. } => "Circular pattern",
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
    /// The Pattern group of the sketch toolbar.
    pub(crate) fn pattern_group(&self) -> icara::ToolGroup<Message> {
        let open = self
            .sketch_pattern
            .as_ref()
            .map(|e| (type_of(&e.pattern.kind), e.existing));
        icara::ToolGroup::new(
            "Pattern",
            [
                PatternType::Mirror,
                PatternType::Linear,
                PatternType::Circular,
            ]
            .into_iter()
            .map(|kind| {
                let (icon, label) = pattern_symbol(kind);
                let fixed = open.is_some_and(|(open, existing)| existing && open != kind);
                icara::Tool::new(
                    icon,
                    label,
                    open.is_some_and(|(open, _)| open == kind),
                    (!fixed).then_some(Message::SketchPattern(PatternMessage::Open(kind))),
                )
                .tip(fixed.then_some("A stored pattern keeps its type."))
            })
            .collect(),
        )
    }

    pub(crate) fn update_sketch_pattern(&mut self, cx: &mut Cx<'_>, message: PatternMessage) {
        match message {
            PatternMessage::Open(kind) => self.open_pattern(cx, kind),
            PatternMessage::Edit(id) => self.edit_pattern(cx, id),
            PatternMessage::Accept => self.accept_pattern(cx),
            PatternMessage::Cancel => self.cancel_pattern(cx),
            PatternMessage::Activate(field) => {
                if let Some(edit) = &mut self.sketch_pattern {
                    edit.field = (edit.field != Some(field)).then_some(field);
                }
            }
            PatternMessage::Clear(field) => self.change_pattern(cx, |pattern, _| match field {
                PatternField::Curves => pattern.sources.clear(),
                _ => set_reference(&mut pattern.kind, field, Uuid::nil()),
            }),
            PatternMessage::SetType(kind) => {
                if self.sketch_pattern.as_ref().is_some_and(|e| e.existing) {
                    return;
                }
                if let Some(edit) = &mut self.sketch_pattern {
                    let current = type_of(&edit.pattern.kind);
                    edit.layouts[slot(current)] = edit.pattern.kind.clone();
                    edit.texts.clear();
                    edit.field = None;
                }
                self.change_pattern(cx, |pattern, layouts| {
                    pattern.kind = layouts[slot(kind)].clone();
                });
            }
            PatternMessage::Flip => self.change_pattern(cx, |pattern, _| match &mut pattern.kind {
                PatternKind::Linear { first, .. } => first.spacing = -first.spacing,
                PatternKind::Circular { angle, .. } => *angle = -*angle,
                PatternKind::Mirror { .. } => {}
            }),
            PatternMessage::SecondDirection(on) => {
                self.change_pattern(cx, |pattern, _| {
                    if let PatternKind::Linear { second, .. } = &mut pattern.kind {
                        *second = on.then_some(PatternRow {
                            direction: Y_AXIS,
                            count: 2,
                            spacing: 10.0,
                        });
                    }
                });
                if let Some(edit) = &mut self.sketch_pattern {
                    edit.texts.remove(&PatternValue::SecondCount);
                    edit.texts.remove(&PatternValue::SecondSpacing);
                }
            }
            PatternMessage::Spread(spread) => self.change_pattern(cx, |pattern, _| {
                if let PatternKind::Circular { spread: s, .. } = &mut pattern.kind {
                    *s = spread;
                }
            }),
        }
    }

    fn open_pattern(&mut self, cx: &mut Cx<'_>, kind: PatternType) {
        if self.sketch_pattern.is_some() {
            self.update_sketch_pattern(cx, PatternMessage::SetType(kind));
            return;
        }
        let Some((step, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let layouts = default_layouts();
        let mut pattern = SketchPattern {
            sources: Vec::new(),
            kind: layouts[slot(kind)].clone(),
        };
        pattern.sources = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.sketch_selection)
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) if pattern.can_copy(&sketch, id) => Some(id),
                _ => None,
            })
            .collect();
        let field = if pattern.sources.is_empty() {
            PatternField::Curves
        } else {
            match kind {
                PatternType::Mirror => PatternField::MirrorLine,
                PatternType::Linear => PatternField::Direction,
                PatternType::Circular => PatternField::Center,
            }
        };
        self.start_pattern_dialog(cx, step, Uuid::new_v4(), pattern, layouts, Some(field));
    }

    fn edit_pattern(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.sketch_pattern.is_some() {
            return;
        }
        let Some((step, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let Some(pattern) = sketch.pattern(id).cloned() else {
            return;
        };
        let mut layouts = default_layouts();
        layouts[slot(type_of(&pattern.kind))] = pattern.kind.clone();
        self.selected_constraint = None;
        self.start_pattern_dialog(cx, step, id, pattern, layouts, None);
    }

    fn start_pattern_dialog(
        &mut self,
        cx: &mut Cx<'_>,
        sketch: Uuid,
        id: Uuid,
        pattern: SketchPattern,
        layouts: [PatternKind; 3],
        field: Option<PatternField>,
    ) {
        let existing =
            Self::active_sketch(&cx.read()).is_some_and(|(_, stored)| stored.pattern(id).is_some());
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        self.sketch_pattern = Some(PatternEdit {
            sketch,
            id,
            opened: pattern.clone(),
            existing,
            pattern,
            layouts,
            field,
            texts: BTreeMap::new(),
            history,
            preview_from: None,
        });
        self.write_pattern(cx);
    }

    /// Changes the dialog's pattern and previews it in the sketch.
    fn change_pattern(
        &mut self,
        cx: &mut Cx<'_>,
        change: impl FnOnce(&mut SketchPattern, &[PatternKind; 3]),
    ) {
        let Some(edit) = &mut self.sketch_pattern else {
            return;
        };
        let before = edit.pattern.clone();
        change(&mut edit.pattern, &edit.layouts);
        if edit.pattern != before {
            self.write_pattern(cx);
        }
    }

    /// Writes the dialog's pattern into the draft in place of its previous preview, so values typed on the way delete nothing.
    fn write_pattern(&mut self, cx: &mut Cx<'_>) {
        let Some(edit) = &self.sketch_pattern else {
            return;
        };
        let (step, preview_from) = (edit.sketch, edit.preview_from);
        if preview_from
            .is_some_and(|at| Self::draft(&cx.read()).is_some_and(|d| d.history.len() == at + 1))
        {
            Self::commit_session(cx, SessionChange::UndoDraft);
        }
        let Some(edit) = &self.sketch_pattern else {
            return;
        };
        let Some((_, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let stored = sketch.pattern(edit.id);
        let change = if complete(&edit.pattern) {
            (stored != Some(&edit.pattern)).then(|| SketchChange::SetPattern {
                id: edit.id,
                pattern: edit.pattern.clone(),
            })
        } else {
            stored.map(|_| SketchChange::DeletePattern { id: edit.id })
        };
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        let preview_from = change.map(|change| {
            Self::edit_sketch(cx, step, vec![change]);
            history
        });
        if let Some(edit) = &mut self.sketch_pattern {
            edit.preview_from = preview_from;
        }
    }

    /// Keeps the pattern and stores the expressions typed into its fields.
    fn accept_pattern(&mut self, cx: &mut Cx<'_>) {
        if self.pattern_blocker(&cx.read()).is_some() {
            return;
        }
        let Some(edit) = self.sketch_pattern.clone() else {
            return;
        };
        for (value, text) in &edit.texts {
            if PatternValue::of(&edit.pattern.kind).contains(value) {
                let input = Input::SketchPattern {
                    pattern: edit.id,
                    value: *value,
                };
                Self::set_step_expression(
                    cx,
                    edit.sketch,
                    input,
                    Self::typed_expression(&cx.read(), text),
                );
            }
        }
        self.close_pattern_dialog(&cx.read());
    }

    /// Whether the open pattern dialog's pattern or typed values differ from what it opened with.
    pub(crate) fn pattern_changed(&self) -> bool {
        self.sketch_pattern
            .as_ref()
            .is_some_and(|edit| edit.pattern != edit.opened || !edit.texts.is_empty())
    }

    fn cancel_pattern(&mut self, cx: &mut Cx<'_>) {
        let Some(edit) = &self.sketch_pattern else {
            return;
        };
        Self::commit_session(cx, SessionChange::RevertDraft(edit.history));
        self.close_pattern_dialog(&cx.read());
    }

    fn close_pattern_dialog(&mut self, cx: &ViewCx<'_>) {
        self.sketch_pattern = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.highlighted.clear();
                s.sketch_region_curves = None;
                s.sketch_region_hover.clear();
            });
    }

    /// Routes clicked sketch geometry to the active field. Runs after every message.
    pub(crate) fn apply_pattern_picks(&mut self, cx: &mut Cx<'_>) {
        if let Some(edit) = &self.sketch_pattern {
            if Self::session(&cx.read()).active_sketch != Some(edit.sketch)
                || !Self::drafting(&cx.read(), edit.sketch)
            {
                self.close_pattern_dialog(&cx.read());
                return;
            }
        }
        let region = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.sketch_region_clicked.take())
            .flatten();
        let Some(field) = self.sketch_pattern.as_ref().and_then(|e| e.field) else {
            return;
        };
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        if let Some(boundary) = region.filter(|_| field == PatternField::Curves) {
            let profile = build_profile(step, &sketch);
            let mut toggled = false;
            self.change_pattern(cx, |pattern, _| {
                toggled = pattern.toggle_region(&sketch, &profile, &boundary);
            });
            if !toggled {
                self.blink_prompt();
            }
        }
        let picks = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.sketch_selection)
            })
            .unwrap_or_default();
        for pick in picks {
            let accepted = self
                .sketch_pattern
                .as_ref()
                .is_some_and(|edit| accepts_pick(&sketch, &edit.pattern, field, pick));
            if !accepted {
                self.blink_prompt();
                continue;
            }
            self.change_pattern(cx, |pattern, _| match (field, pick) {
                (PatternField::Curves, SketchPick::Entity(id)) => {
                    if let Some(at) = pattern.sources.iter().position(|s| *s == id) {
                        pattern.sources.remove(at);
                    } else {
                        pattern.sources.push(id);
                    }
                }
                (_, SketchPick::Entity(id) | SketchPick::Point(id)) => {
                    set_reference(&mut pattern.kind, field, id);
                }
            });
        }
    }

    /// Shows the dialog's curves and references in the view. Runs after every message.
    pub(crate) fn sync_pattern_highlight(&self, cx: &ViewCx<'_>) {
        let Some(edit) = &self.sketch_pattern else {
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
        let region_curves = (edit.field == Some(PatternField::Curves))
            .then(|| Self::active_sketch(cx))
            .flatten()
            .map(|(_, sketch)| {
                sketch
                    .entities
                    .iter()
                    .map(|(id, _)| *id)
                    .filter(|id| edit.pattern.can_copy(&sketch, *id))
                    .collect::<Vec<Uuid>>()
            });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.highlighted = picks;
                if region_curves.is_none() {
                    s.sketch_region_hover.clear();
                }
                s.sketch_region_curves = region_curves;
            });
    }

    /// Why the pattern dialog cannot be accepted, `None` when it can.
    pub(crate) fn pattern_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let edit = self.sketch_pattern.as_ref()?;
        if edit.pattern.sources.is_empty() {
            return Some("Pick the curves or regions to copy.");
        }
        if !complete(&edit.pattern) {
            return Some(match edit.pattern.kind {
                PatternKind::Mirror { .. } => "Pick the mirror line.",
                PatternKind::Linear { .. } => "Pick a line for the direction.",
                PatternKind::Circular { .. } => "Pick the center point.",
            });
        }
        if edit.texts.iter().any(|(value, text)| {
            self.parse_field(cx, Field::SketchPattern(*value), text)
                .is_none()
        }) {
            return Some("Fix the values first.");
        }
        let (_, sketch) = Self::active_sketch(cx)?;
        if solve_sketch(&sketch, None).status != sketch_solver::SolveStatus::Converged {
            return Some("This would over define the sketch.");
        }
        None
    }

    /// Whether the open dialog's pattern stays within the instance cap with `value` set to `shown`.
    pub(crate) fn pattern_fits(&self, value: PatternValue, shown: f64) -> bool {
        self.sketch_pattern.as_ref().is_none_or(|edit| {
            let mut kind = edit.pattern.kind.clone();
            value.set(&mut kind, shown);
            kind.fits()
        })
    }

    /// The text a pattern number field shows: what was typed, its expression, else its value.
    pub(crate) fn pattern_field_text(
        &self,
        cx: &ViewCx<'_>,
        value: PatternValue,
    ) -> Option<String> {
        let edit = self.sketch_pattern.as_ref()?;
        if let Some(text) = edit.texts.get(&value) {
            return Some(text.clone());
        }
        let input = Input::SketchPattern {
            pattern: edit.id,
            value,
        };
        let expression = Self::draft(cx).and_then(|d| {
            d.step
                .expressions
                .iter()
                .find(|(i, _)| *i == input)
                .map(|(_, e)| e.text.clone())
        });
        expression.or_else(|| {
            value
                .get(&edit.pattern.kind)
                .map(|v| Self::value_text(cx, value.number().unit(), v))
        })
    }

    /// Takes typed text of a pattern number field, previewing it when it evaluates.
    pub(crate) fn pattern_number_input(
        &mut self,
        cx: &mut Cx<'_>,
        value: PatternValue,
        text: String,
    ) {
        let parsed = self.parse_field(&cx.read(), Field::SketchPattern(value), &text);
        let Some(edit) = &mut self.sketch_pattern else {
            return;
        };
        edit.texts.insert(value, text);
        if let Some(shown) = parsed {
            self.change_pattern(cx, |pattern, _| value.set(&mut pattern.kind, shown));
        }
    }

    /// The pattern dialog in place of the Sketch dialog.
    pub(crate) fn pattern_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use icara::caption;
        use iced::widget::{column, row};

        let edit = self.sketch_pattern.as_ref()?;
        let (step, sketch) = Self::active_sketch(cx)?;
        let kind = type_of(&edit.pattern.kind);
        let prompt = match edit.field {
            Some(PatternField::Curves) => "Pick the curves or regions to copy.",
            Some(PatternField::Direction | PatternField::SecondDirection) => {
                "Pick a line for the direction."
            }
            Some(PatternField::Center) => "Pick the center point.",
            Some(PatternField::MirrorLine) => "Pick the line to mirror across.",
            None => self
                .pattern_blocker(cx)
                .unwrap_or("Set the values, then Accept."),
        };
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
        let body = column![
            caption("Type", types),
            pick_field(&sketch, edit, PatternField::Curves),
            self.pattern_layout(cx, &sketch, edit),
            icara::dialog_footer(
                (
                    "Cancel",
                    Some(Message::SketchPattern(PatternMessage::Cancel))
                ),
                (
                    "Accept",
                    self.pattern_blocker(cx)
                        .is_none()
                        .then_some(Message::SketchPattern(PatternMessage::Accept)),
                ),
            ),
        ]
        .spacing(8);
        // An always present status slot keeps the fields' widget state when a line comes or goes.
        let body = column![
            iced::widget::container(icara::prompt_line(prompt, self.prompt_blink.is_some()))
                .padding(iced::Padding::default().bottom(8)),
            Self::step(cx, step).map(|step| self.step_status(cx, &step)),
            body
        ];
        let mut named = sketch.clone();
        if named.pattern(edit.id).is_none() {
            named.patterns.push((edit.id, edit.pattern.clone()));
        }
        Some(
            icara::panel(pattern_name(&named, edit.id, &edit.pattern.kind), body)
                .style(icara::theme::panel_translucent_style)
                .width(crate::DIALOG_WIDTH)
                .into(),
        )
    }

    /// The fields of the dialog's pattern type below its curves.
    fn pattern_layout<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        sketch: &Sketch,
        edit: &PatternEdit,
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
            .align_y(iced::alignment::Vertical::Center)
        };
        let mut body = column![].spacing(8);
        match &edit.pattern.kind {
            PatternKind::Mirror { .. } => {
                body = body.push(pick_field(sketch, edit, PatternField::MirrorLine));
            }
            PatternKind::Linear { second, .. } => {
                body = body
                    .push(pick_field(sketch, edit, PatternField::Direction))
                    .push(self.pattern_number(cx, PatternValue::Count))
                    .push(flipped(PatternValue::Spacing))
                    .push(icara::checkbox(
                        "Second direction",
                        second.is_some(),
                        move |on| message(PatternMessage::SecondDirection(on)),
                    ));
                if second.is_some() {
                    body = body
                        .push(pick_field(sketch, edit, PatternField::SecondDirection))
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
                    .push(pick_field(sketch, edit, PatternField::Center))
                    .push(self.pattern_number(cx, PatternValue::Count))
                    .push(flipped(PatternValue::Angle))
                    .push(caption(
                        "Spread",
                        row![
                            spread_button("Total", AngleSpread::Total),
                            spread_button("Step", AngleSpread::Step),
                        ],
                    ));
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
            self.pattern_field_text(cx, value).unwrap_or_default(),
            Some(Message::SketchPattern(PatternMessage::Accept)),
            None,
        )
    }

    /// Tells that picked copies stay, since they follow their pattern.
    pub(crate) fn notify_copies(&mut self, sketch: &Sketch, picks: &[SketchPick]) {
        let copy = picks.iter().find_map(|pick| {
            let (SketchPick::Entity(id) | SketchPick::Point(id)) = *pick;
            sketch.pattern_copy(id)
        });
        if let Some(pattern) = copy.and_then(|c| Some((c.pattern, sketch.pattern(c.pattern)?))) {
            let name = pattern_name(sketch, pattern.0, &pattern.1.kind);
            self.notify(format!(
                "Copies belong to {name}. Edit or delete the pattern."
            ));
        }
    }

    /// Debug summary of the patterns of the active sketch and the open dialog.
    pub(crate) fn pattern_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return String::new();
        };
        let patterns: Vec<String> = sketch
            .patterns
            .iter()
            .map(|(id, p)| {
                format!(
                    "{} sources={} copies={}",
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
        let dialog = self.sketch_pattern.as_ref().map(|e| {
            format!(
                "dialog={:?} existing={} field={:?} sources={} blocker={:?}",
                type_of(&e.pattern.kind),
                e.existing,
                e.field,
                e.pattern.sources.len(),
                self.pattern_blocker(cx)
            )
        });
        format!("patterns=[{}] {dialog:?}", patterns.join("; "))
    }
}

/// The selection field of one pick input of the pattern dialog.
fn pick_field<'a>(
    sketch: &Sketch,
    edit: &PatternEdit,
    field: PatternField,
) -> iced::Element<'a, Message> {
    let summary = match field {
        PatternField::Curves => match edit.pattern.sources.len() {
            0 => None,
            1 => Some(crate::part::glyphs::element_name(
                sketch,
                SketchPick::Entity(edit.pattern.sources[0]),
            )),
            n => Some(format!("{n} selected")),
        },
        _ => reference(&edit.pattern.kind, field)
            .filter(|id| !id.is_nil())
            .map(|id| {
                let pick = if field == PatternField::Center {
                    SketchPick::Point(id)
                } else {
                    SketchPick::Entity(id)
                };
                crate::part::glyphs::element_name(sketch, pick)
            }),
    };
    let placeholder = match field {
        PatternField::Curves => "nothing picked",
        PatternField::Center => "pick a point",
        _ => "pick a line",
    };
    icara::selection_field(field.label(), summary, placeholder)
        .active(edit.field == Some(field))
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

/// Whether a click may fill `field`: curves to copy, or a line or point outside the pattern.
fn accepts_pick(
    sketch: &Sketch,
    pattern: &SketchPattern,
    field: PatternField,
    pick: SketchPick,
) -> bool {
    let own = |target: Uuid| {
        pattern.sources.contains(&target)
            || pattern.source_points(sketch).contains(&target)
            || sketch.pattern_copy(target).is_some()
    };
    match (field, pick) {
        (PatternField::Curves, SketchPick::Entity(target)) => pattern.can_copy(sketch, target),
        (PatternField::Center, SketchPick::Point(target)) => !own(target),
        (
            PatternField::Direction | PatternField::SecondDirection | PatternField::MirrorLine,
            SketchPick::Entity(target),
        ) => matches!(sketch.entity(target), Some(SketchEntity::Line { .. })) && !own(target),
        _ => false,
    }
}
