//! The Constrain toolbar group and adding constraints from either direction.

use crate::part::glyphs::{element_name, glyph_icon};
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use icara::Icon;
use workspace::Read;

use iced::time::{Duration, Instant};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchConstraint};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_scale::{first_dimension_scale, part_fixes_size, scaled};
use modeling_module::operation::sketch_solve::{
    classify_addition, classify_typed, implying_automatic, taking_freedom, Addition,
};
use modeling_module::operation::Operation;
use modeling_module::session_data::{ConstraintKind, SessionChange, SketchTool};
use modeling_workspace::viewport::constrain::{self, Fit};
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::inference::ModelSnaps;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::ruler::{self, Ruler};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Toolbar order of the Constrain group.
pub const KINDS: [ConstraintKind; 11] = [
    ConstraintKind::Dimension,
    ConstraintKind::Coincident,
    ConstraintKind::Concentric,
    ConstraintKind::Horizontal,
    ConstraintKind::Vertical,
    ConstraintKind::Parallel,
    ConstraintKind::Perpendicular,
    ConstraintKind::Tangent,
    ConstraintKind::Equal,
    ConstraintKind::Midpoint,
    ConstraintKind::Symmetric,
];

/// How long a notice stays in the sketch dialog.
const NOTICE_TIME: Duration = Duration::from_millis(1500);
/// A refusal naming its conflicts stays longer, so the names can be found in the view.
const CONFLICT_NOTICE_TIME: Duration = Duration::from_millis(4000);
/// How long the prompt stays highlighted after a rejected pick.
const BLINK_TIME: Duration = Duration::from_millis(400);

/// What adding constraints wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    /// The sketch refused them or already held them.
    Nothing,
    /// Several constraints, or automatic ones kept as user ones.
    Changes,
    Constraint(Uuid),
}

/// A message the sketch dialog shows for a while, with the constraints it flashes.
#[derive(Debug, Clone)]
pub struct SketchNotice {
    pub text: String,
    pub conflicts: Vec<Uuid>,
    pub until: Instant,
}

pub const fn constraint_icon(kind: ConstraintKind) -> Icon {
    match kind {
        ConstraintKind::Dimension => Icon::Dimension,
        ConstraintKind::Coincident => Icon::Coincident,
        ConstraintKind::Concentric => Icon::Concentric,
        ConstraintKind::Horizontal => Icon::Horizontal,
        ConstraintKind::Vertical => Icon::Vertical,
        ConstraintKind::Parallel => Icon::Parallel,
        ConstraintKind::Perpendicular => Icon::Perpendicular,
        ConstraintKind::Tangent => Icon::Tangent,
        ConstraintKind::Equal => Icon::Equal,
        ConstraintKind::Midpoint => Icon::Midpoint,
        ConstraintKind::Symmetric => Icon::Symmetric,
    }
}

/// The notice for a constraint the sketch already has.
fn already(kind: ConstraintKind) -> String {
    match kind {
        ConstraintKind::Dimension => "Already dimensioned".into(),
        ConstraintKind::Midpoint => "Already at the midpoint".into(),
        _ => format!("Already {}", constrain::name(kind).to_ascii_lowercase()),
    }
}

/// What a constraint is called in notices and tips.
pub const fn constraint_label(constraint: &SketchConstraint) -> &'static str {
    match constraint {
        SketchConstraint::Coincident { .. } => "Coincident",
        SketchConstraint::Horizontal { .. } | SketchConstraint::HorizontalPoints { .. } => {
            "Horizontal"
        }
        SketchConstraint::Vertical { .. } | SketchConstraint::VerticalPoints { .. } => "Vertical",
        SketchConstraint::Distance { .. } | SketchConstraint::PointLineDistance { .. } => {
            "Distance"
        }
        SketchConstraint::Radius { .. } => "Radius",
        SketchConstraint::Parallel { .. } => "Parallel",
        SketchConstraint::Perpendicular { .. } => "Perpendicular",
        SketchConstraint::Angle { .. } => "Angle",
        SketchConstraint::EqualLength { .. } | SketchConstraint::EqualRadius { .. } => "Equal",
        SketchConstraint::EqualDistance { .. } => "Equal distance",
        SketchConstraint::Tangent { .. } => "Tangent",
        SketchConstraint::PointOnEntity { .. } => "Point on curve",
        SketchConstraint::Symmetric { .. } => "Symmetric",
        SketchConstraint::Midpoint { .. } | SketchConstraint::MidpointBetween { .. } => "Midpoint",
        SketchConstraint::Concentric { .. } => "Concentric",
    }
}

/// Display name of a constraint, numbered among constraints of its type.
fn constraint_name(sketch: &Sketch, id: Uuid) -> String {
    let Some((_, constraint)) = sketch.constraints.iter().find(|(i, _)| *i == id) else {
        return String::new();
    };
    let name = constraint_label(constraint);
    let number = sketch
        .constraints
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, c)| constraint_label(c) == name)
        .count()
        + 1;
    format!("{name} {number}")
}

/// The refusal of a change that would collapse `collapse`: "That would collapse Line 3".
pub fn collapse_notice(sketch: &Sketch, collapse: &Collapse) -> String {
    match collapse {
        Collapse::Curve(id) => format!(
            "That would collapse {}",
            element_name(sketch, SketchPick::Entity(*id))
        ),
        Collapse::Region(lines) => {
            let mut names: Vec<String> = lines
                .iter()
                .map(|id| element_name(sketch, SketchPick::Entity(*id)))
                .collect();
            let last = names.pop().unwrap_or_default();
            format!(
                "That would collapse the region inside {} and {last}",
                names.join(", ")
            )
        }
        Collapse::Folded { curve, fillet } => format!(
            "That would fold {} back past {}",
            element_name(sketch, SketchPick::Entity(*curve)),
            sketch.fillet(*fillet).map_or_default(|f| {
                crate::part::sketch_fillets::fillet_name(sketch, *fillet, f.shape)
            })
        ),
    }
}

impl PartWorkspace {
    /// How an over defined sketch names its constraint `id`: "Vertical 2", or "Distance 20 mm" for a dimension.
    pub(crate) fn conflict_name(
        cx: &ViewCx<'_>,
        step_id: Uuid,
        sketch: &Sketch,
        id: Uuid,
    ) -> String {
        let step = Self::step(cx, step_id);
        sketch
            .constraints
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, constraint)| {
                let ruler = ruler::of_stored(sketch, id, constraint)?;
                let value = Self::dimension_pill_text(cx, step.as_ref(), sketch, id, &ruler);
                Some(format!("{} {value}", constraint_label(constraint)))
            })
            .unwrap_or_else(|| constraint_name(sketch, id))
    }

    /// The constraints shown as conflicting: those over defining the sketch and those a refused one conflicts with.
    pub(crate) fn shown_conflicts(&self, cx: &ViewCx<'_>) -> Vec<Uuid> {
        let mut conflicts = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.sketch_conflicts.clone());
        if let Some(notice) = &self.sketch_notice {
            conflicts.extend(&notice.conflicts);
        }
        conflicts
    }
}

/// Constraint messages, see `PartWorkspace::update_constraints`.
#[derive(Debug, Clone)]
pub enum ConstraintMessage {
    /// A Constrain toolbar button.
    ConstraintButton(modeling_module::session_data::ConstraintKind),
    SelectDimension(Uuid),
    /// A press on a dimension's pill, which a drag moves and a release in place opens.
    GrabDimension(Uuid),
    /// A release over a dimension's pill, which opens it when the viewport saw the release before the press.
    ReleaseDimension,
    /// Leaves a dimension's value at a window point, like a drag of its pill.
    #[cfg(debug_driver)]
    MoveDimension(Uuid, iced::Point),
    SelectConstraint(Uuid),
    /// Makes the selected automatic constraint a user one.
    KeepConstraint,
    DeleteConstraint,
    DeleteDimension,
}

impl PartWorkspace {
    pub(crate) fn armed_constraint(cx: &ViewCx<'_>) -> Option<ConstraintKind> {
        match Self::session(cx).active_tool {
            SketchTool::Constrain(kind) => Some(kind),
            _ => None,
        }
    }

    pub(crate) fn sketch_picks(cx: &ViewCx<'_>) -> (Vec<SketchPick>, Vec<SketchPick>) {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| (s.sketch_selection.clone(), s.constraint_picks.clone()))
    }

    /// The model vertices and edges the constraint picks can take, stored by the constraint that uses them.
    pub(crate) fn model_picks(cx: &ViewCx<'_>) -> ModelSnaps {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.model_picks.clone())
    }

    pub(crate) fn set_sketch_picks(
        cx: &ViewCx<'_>,
        selection: Vec<SketchPick>,
        picks: Vec<SketchPick>,
    ) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.sketch_selection = selection;
                s.constraint_picks = picks;
            });
    }

    /// A Constrain button: applies to a complete selection, else arms the constraint with it.
    pub(crate) fn press_constraint(&mut self, cx: &mut Cx<'_>, kind: ConstraintKind) {
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let armed = Self::armed_constraint(&cx.read());
        if armed == Some(kind) {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
            return;
        }
        let (selection, picks) = Self::sketch_picks(&cx.read());
        let source = if armed.is_some() { picks } else { selection };
        let sketch = Self::model_picks(&cx.read()).onto(&sketch);
        match constrain::evaluate(kind, &sketch, &source) {
            // A complete Dimension still waits for the user to place its value.
            Fit::Complete(_) if kind == ConstraintKind::Dimension => {
                Self::set_sketch_picks(&cx.read(), vec![], source);
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.dimension_from_selection = true;
                    });
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Constrain(kind)));
            }
            Fit::Complete(constraints) => {
                Self::set_sketch_picks(&cx.read(), vec![], vec![]);
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
                self.add_constraints(cx, kind, constraints);
            }
            Fit::Prefix => {
                Self::set_sketch_picks(&cx.read(), vec![], source);
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Constrain(kind)));
            }
            Fit::Invalid(_) if armed.is_none() && !source.is_empty() => {}
            Fit::Invalid(_) => {
                Self::set_sketch_picks(&cx.read(), vec![], vec![]);
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Constrain(kind)));
            }
        }
    }

    /// Adds complete constraints unless they repeat or contradict the sketch, returning whether it wrote anything.
    pub(crate) fn add_constraints(
        &mut self,
        cx: &mut Cx<'_>,
        kind: ConstraintKind,
        constraints: Vec<SketchConstraint>,
    ) -> bool {
        self.add_constraints_placed(cx, kind, constraints, None, false) != Added::Nothing
    }

    /// Adds constraints, placing a single added dimension at `placed`, a `typed` first length scaling the sketch.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn add_constraints_placed(
        &mut self,
        cx: &mut Cx<'_>,
        kind: ConstraintKind,
        constraints: Vec<SketchConstraint>,
        placed: Option<Point2D>,
        typed: bool,
    ) -> Added {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return Added::Nothing;
        };
        let model = Self::model_picks(&cx.read());
        let sketch = model.onto(&sketch);
        if self.refuse_own_mirror(&sketch, &constraints) {
            return Added::Nothing;
        }
        let kept = constrain::keep_changes(&sketch, &constraints);
        let added: Vec<SketchChange> = constraints
            .into_iter()
            .filter(|c| !sketch.has_equivalent(c))
            .map(|constraint| SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint,
            })
            .collect();
        let (changes, settled) = if kind == ConstraintKind::Dimension || added.len() < 2 {
            (added.clone(), None)
        } else {
            let (kept, contradicts) = taking_freedom(&sketch, added.clone());
            (kept, (!contradicts).then_some(Addition::Constrains))
        };
        // A repeat of what automatic constraints hold keeps them as user ones, which drags never break.
        let implying = || -> Vec<SketchChange> {
            kept.iter()
                .cloned()
                .chain(
                    implying_automatic(&sketch, &added)
                        .into_iter()
                        .map(|id| SketchChange::SetAutomatic { id, snapped: None }),
                )
                .collect()
        };
        if changes.is_empty() {
            return self.keep_implied(cx, step_id, kind, &sketch, implying());
        }
        let classify = if kind == ConstraintKind::Dimension {
            classify_typed
        } else {
            classify_addition
        };
        let typed = typed
            && Self::draft(&cx.read())
                .is_some_and(|draft| !part_fixes_size(draft, &Self::steps(&cx.read())));
        let scale = typed_scale(&sketch, &changes, typed);
        let solved = scale.as_ref().map_or(&sketch, |(_, _, scaled)| scaled);
        match settled.unwrap_or_else(|| classify(solved, &changes)) {
            Addition::Constrains => {
                let label = match (&changes[..], placed) {
                    ([SketchChange::AddConstraint { id, constraint }], Some(at)) => {
                        Ruler::of(&sketch, constraint).map(|ruler| {
                            let at = ruler.click_placement(at);
                            SketchChange::PlaceDimension {
                                id: *id,
                                at: scale.as_ref().map_or(at, |(f, ..)| scaled(at, *f)),
                            }
                        })
                    }
                    _ => None,
                };
                let added = match &changes[..] {
                    [SketchChange::AddConstraint { id, .. }] => Added::Constraint(*id),
                    _ => Added::Changes,
                };
                let changes = scale
                    .into_iter()
                    .flat_map(|(_, scaling, _)| scaling)
                    .chain(changes)
                    .chain(label)
                    .chain(kept)
                    .collect();
                if let Some(collapse) =
                    Self::edit_sketch_keeping_shape(cx, step_id, model.stored_in(changes))
                {
                    self.notify(collapse_notice(&sketch, &collapse));
                    return Added::Nothing;
                }
                return added;
            }
            Addition::Implied => {
                return self.keep_implied(cx, step_id, kind, &sketch, implying());
            }
            Addition::Inconsistent => self.notify(
                "The sketch is over defined. Remove a conflicting constraint first.".into(),
            ),
            Addition::Conflicts(conflicts) => {
                let names: Vec<String> = conflicts
                    .iter()
                    .map(|id| Self::conflict_name(&cx.read(), step_id, &sketch, *id))
                    .collect();
                let text = if names.is_empty() {
                    "This would over define the sketch".to_string()
                } else {
                    format!(
                        "This would over define the sketch (conflicts with {})",
                        names.join(", ")
                    )
                };
                self.notify_conflicts(text, conflicts);
            }
        }
        Added::Nothing
    }

    /// Refuses a Symmetric whose mirror line runs through one of its points, naming it.
    fn refuse_own_mirror(&mut self, sketch: &Sketch, constraints: &[SketchConstraint]) -> bool {
        let Some(point) = constraints
            .iter()
            .find_map(|c| constrain::on_mirror_line(sketch, c))
        else {
            return false;
        };
        let name = element_name(sketch, SketchPick::Point(point));
        self.notify(format!(
            "{name} is on the mirror line and can only mirror onto itself"
        ));
        true
    }

    /// Answers a constraint the sketch already holds, keeping the automatic constraints `kept` that hold it and naming them.
    fn keep_implied(
        &mut self,
        cx: &mut Cx<'_>,
        step_id: Uuid,
        kind: ConstraintKind,
        sketch: &Sketch,
        kept: Vec<SketchChange>,
    ) -> Added {
        let mut names: Vec<&str> = vec![];
        for change in &kept {
            let label = sketch.constraints.iter().find_map(|(id, constraint)| {
                matches!(change, SketchChange::SetAutomatic { id: kept, .. } if kept == id)
                    .then(|| constraint_label(constraint))
            });
            if let Some(label) = label.filter(|label| !names.contains(label)) {
                names.push(label);
            }
        }
        let Some(last) = names.pop() else {
            self.notify(already(kind));
            return Added::Nothing;
        };
        let names = if names.is_empty() {
            last.to_string()
        } else {
            format!("{} and {last}", names.join(", "))
        };
        self.notify(format!("{names} kept"));
        Self::edit_sketch(cx, step_id, kept);
        Added::Changes
    }

    /// Makes the automatic constraint `id` a user one, as Keep beside its selected glyph does.
    pub(crate) fn keep_constraint(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let Some((step_id, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return;
        };
        let Some((_, constraint)) = sketch
            .constraints
            .iter()
            .find(|(i, _)| *i == id && sketch.is_automatic(id))
        else {
            return;
        };
        self.notify(format!("{} kept", constraint_label(constraint)));
        Self::edit_sketch(
            cx,
            step_id,
            vec![SketchChange::SetAutomatic { id, snapped: None }],
        );
    }

    pub(crate) fn notify(&mut self, text: String) {
        self.notify_conflicts(text, vec![]);
    }

    pub(crate) fn notify_conflicts(&mut self, text: String, conflicts: Vec<Uuid>) {
        let time = crate::history::notice_time(
            &text,
            if conflicts.is_empty() {
                NOTICE_TIME
            } else {
                CONFLICT_NOTICE_TIME
            },
        );
        self.sketch_notice = Some(SketchNotice {
            text,
            conflicts,
            until: Instant::now() + time,
        });
    }

    /// Highlights the prompt for a while, after a rejected pick.
    pub(crate) fn blink_prompt(&mut self) {
        self.prompt_blink = Some(Instant::now() + BLINK_TIME);
    }

    /// Drops the notice and prompt highlight whose time ran out.
    pub(crate) fn expire_notices(&mut self) {
        let now = Instant::now();
        if self.prompt_blink.is_some_and(|until| now >= until) {
            self.prompt_blink = None;
        }
        if self.sketch_notice.as_ref().is_some_and(|n| now >= n.until) {
            self.sketch_notice = None;
        }
    }

    /// Applies constraints completed by picking, returning whether it wrote them. Runs after every message.
    pub(crate) fn apply_constraint_picks(&mut self, cx: &mut Cx<'_>) -> bool {
        let (constraints, rejected) = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let constraints = s
                    .outbox
                    .take(|request| match request {
                        ViewRequest::Constraints(constraints) => Some(constraints.clone()),
                        _ => None,
                    })
                    .pop();
                (
                    constraints.unwrap_or_default(),
                    s.outbox
                        .withdraw(|r| matches!(r, ViewRequest::PickRejected)),
                )
            })
            .unwrap_or_default();
        if rejected {
            self.blink_prompt();
        }
        let Some(kind) = Self::armed_constraint(&cx.read()).filter(|_| !constraints.is_empty())
        else {
            return false;
        };
        if !self.add_constraints(cx, kind, constraints) {
            return false;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.constraint_picks.clear());
        true
    }

    /// The dialog prompt: what the armed constraint needs next.
    pub(crate) fn constraint_prompt(
        &self,
        cx: &ViewCx<'_>,
        sketch: &Sketch,
    ) -> Option<(String, bool)> {
        let kind = Self::armed_constraint(cx)?;
        let (_, picks) = Self::sketch_picks(cx);
        let prompt = constrain::prompt(kind, &Self::model_picks(cx).onto(sketch), &picks);
        Some((
            icara::pointer::tap_word(&prompt).into_owned(),
            self.prompt_blink.is_some(),
        ))
    }

    /// Esc with picks of an armed constraint clears them and keeps it armed.
    pub(crate) fn clear_constraint_picks(cx: &ViewCx<'_>) -> bool {
        let (selection, picks) = Self::sketch_picks(cx);
        if Self::armed_constraint(cx).is_none() || picks.is_empty() {
            return false;
        }
        Self::set_sketch_picks(cx, selection, vec![]);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.dimension_from_selection = false;
            });
        true
    }

    /// The Constrain toolbar group, greying only buttons the selection cannot start.
    pub(crate) fn constrain_group(
        cx: &ViewCx<'_>,
        sketch: &Sketch,
        locked: Option<SketchTool>,
    ) -> icara::ToolGroup<Message> {
        let armed = Self::armed_constraint(cx);
        let (selection, _) = Self::sketch_picks(cx);
        let tools = KINDS
            .into_iter()
            .map(|kind| {
                let fit = if armed.is_some() || selection.is_empty() {
                    Fit::Prefix
                } else {
                    constrain::evaluate(kind, sketch, &selection)
                };
                let on_press = (!matches!(fit, Fit::Invalid(_))).then_some(Message::Sketch(
                    crate::part::sketch::SketchMessage::ToolButton(SketchTool::Constrain(kind)),
                ));
                let tip = match fit {
                    Fit::Invalid(needs) => Some(needs),
                    Fit::Complete(_) | Fit::Prefix => None,
                };
                let tool = icara::Tool::new(
                    constraint_icon(kind),
                    constrain::name(kind),
                    armed == Some(kind),
                    on_press,
                )
                .locked(locked == Some(SketchTool::Constrain(kind)))
                .search_names(match kind {
                    ConstraintKind::Dimension => {
                        &["distance", "length", "radius", "diameter", "angle"]
                    }
                    ConstraintKind::Midpoint => &["middle"],
                    ConstraintKind::Symmetric => &["symmetry"],
                    _ => &[],
                })
                .tip(tip)
                .fit(if matches!(fit, Fit::Complete(_)) {
                    icara::Fit::Complete
                } else {
                    icara::Fit::Partial
                });
                if kind == ConstraintKind::Dimension {
                    tool.key("D")
                } else {
                    tool
                }
            })
            .collect();
        icara::ToolGroup::new("Constrain", tools)
    }

    /// Where the cursor tip of `size` sits at `at`, stepped below the value pills it would cover, like the constraint glyphs.
    fn below_pills(cx: &ViewCx<'_>, mut at: iced::Point, size: iced::Size) -> iced::Point {
        let pills: Vec<iced::Rectangle> = Self::dimension_labels(cx)
            .into_iter()
            .map(|(_, label, pos, _)| {
                #[allow(clippy::cast_possible_truncation)]
                let width = dimension_layout::pill_width(&label) as f32;
                iced::Rectangle::new(
                    pos + crate::part::dimension::pill_offset(&label),
                    iced::Size::new(width, 24.0),
                )
            })
            .collect();
        while let Some(pill) = pills.iter().find(|pill| {
            pill.intersects(&iced::Rectangle::new(
                at + iced::Vector::new(14.0, 18.0),
                size,
            ))
        }) {
            at.y = pill.y + pill.height - 16.0;
        }
        at
    }

    /// Glyphs of what the next drawing click or the point drag adds, and of the automatic constraint holding the dragged point or curve.
    pub(crate) fn inference_tip<'a>(cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        Self::session(cx).active_sketch?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let at_screen = |at: iced::Point| iced::Padding {
            top: at.y + 18.0,
            left: at.x + 14.0,
            right: 0.0,
            bottom: 0.0,
        };
        let drag = state.point_drag.as_ref().filter(|_| state.dragging);
        let hints: Vec<(Icon, bool)> = drag.map_or_else(
            || {
                state
                    .tool_state
                    .hints
                    .iter()
                    .filter_map(|c| Some((glyph_icon(c, true)?, false)))
                    .collect()
            },
            |drag| {
                drag.held
                    .iter()
                    .filter_map(|(id, c)| Some((glyph_icon(c, true)?, drag.dropping.contains(id))))
                    .collect()
            },
        );
        let mut tips: Vec<iced::Element<'a, Message>> = vec![];
        if !hints.is_empty() {
            #[allow(clippy::cast_precision_loss)]
            let size = iced::Size::new(20.0f32.mul_add(hints.len() as f32, 8.0), 22.0);
            let at = Self::below_pills(cx, state.cursor_position, size);
            tips.push(
                iced::widget::container(icara::icon_tip(hints))
                    .padding(at_screen(at))
                    .into(),
            );
        }
        let sketch = Self::active_sketch(cx).map(|(_, sketch)| sketch);
        let preview_at = |point: Uuid| {
            state
                .drag_preview
                .iter()
                .find(|(id, _)| *id == point)
                .map(|(_, p)| *p)
                .or_else(|| sketch.as_ref()?.point_position(point))
        };
        // A curve drag shows it at the pulled end farthest from the cursor's pull.
        let curve_drag = state.curve_drag.as_ref().filter(|_| state.dragging);
        let held_back = drag
            .and_then(|drag| {
                let holding = drag.holding.as_ref()?;
                let dropping = drag
                    .held
                    .iter()
                    .any(|(id, c)| c == holding && drag.dropping.contains(id));
                Some((holding, drag.point, dropping))
            })
            .or_else(|| {
                let drag = curve_drag?;
                let gap = |(point, to): &&(Uuid, Point2D)| {
                    preview_at(*point).map_or(0.0, |at| at.distance(*to))
                };
                let (point, _) = drag.pulls.iter().max_by(|a, b| gap(a).total_cmp(&gap(b)))?;
                Some((drag.holding.as_ref()?, *point, false))
            });
        let holding = held_back.and_then(|(holding, point, dropping)| {
            let icon = glyph_icon(holding, true)?;
            let pos = preview_at(point)?;
            let world = state.last_sketch_frame.as_ref()?.lift(pos);
            let at = state
                .camera
                .world_to_screen([world.x(), world.y(), world.z()], cx.viewport.bounds())?;
            Some((icon, dropping, at))
        });
        // Above and left of the point, so it never covers the glyphs at the cursor.
        if let Some((icon, dropping, at)) = holding {
            let tip = if dropping {
                icara::icon_tip([(icon, true)])
            } else {
                icara::accent_icon_tip(icon)
            };
            tips.push(
                iced::widget::container(tip)
                    .padding(iced::Padding {
                        top: (at.y - 28.0).max(0.0),
                        left: (at.x - 26.0).max(0.0),
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into(),
            );
        }
        (!tips.is_empty()).then(|| iced::widget::Stack::with_children(tips).into())
    }
}

/// How a typed first length, the only change in `changes`, scales `sketch`: the factor, the changes and the scaled sketch.
fn typed_scale(
    sketch: &Sketch,
    changes: &[SketchChange],
    typed: bool,
) -> Option<(f64, Vec<SketchChange>, Sketch)> {
    let ([SketchChange::AddConstraint { constraint, .. }], true) = (changes, typed) else {
        return None;
    };
    let (factor, scaling) = first_dimension_scale(sketch, constraint)?;
    let mut scaled = sketch.clone();
    for change in &scaling {
        scaled.apply_change(change.clone());
    }
    Some((factor, scaling, scaled))
}
