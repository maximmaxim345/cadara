//! The Constrain toolbar group and adding constraints from either direction.

use crate::glyphs::{element_name, glyph_icon};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::Icon;
use modeling_module::operation::sketch_spline::named_by_curves;
use workspace::Read;

use iced::time::{Duration, Instant};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchChange, SketchConstraint};
use modeling_module::operation::sketch_collapse::Collapse;
use modeling_module::operation::sketch_commit::{add_constraints, AddError, Adding};
use modeling_module::operation::sketch_scale::part_fixes_size;
use modeling_module::operation::sketch_solve::TOO_LARGE_TO_SOLVE;
use modeling_module::session_data::{ConstraintKind, SessionChange, SketchTool};
use modeling_workspace::viewport::constrain::{self, Fit};
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::inference::ModelSnaps;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::point_drag::PointDrag;
use modeling_workspace::viewport::ruler::{self, Ruler};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Toolbar order of the Constrain group.
pub const KINDS: [ConstraintKind; 13] = [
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
    ConstraintKind::Collinear,
    ConstraintKind::Fix,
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

/// How large the mark of an arm side a dimension holds is on screen.
const LOCK_PX: f32 = 20.0;

pub const fn constraint_icon(kind: ConstraintKind) -> Icon {
    match kind {
        ConstraintKind::Dimension => Icon::Dimension,
        ConstraintKind::Coincident => Icon::Coincident,
        ConstraintKind::Concentric => Icon::Concentric,
        ConstraintKind::Horizontal => Icon::Horizontal,
        ConstraintKind::Vertical => Icon::Vertical,
        ConstraintKind::Parallel => Icon::Parallel,
        ConstraintKind::Collinear => Icon::Collinear,
        ConstraintKind::Perpendicular => Icon::Perpendicular,
        ConstraintKind::Tangent => Icon::Tangent,
        ConstraintKind::Equal => Icon::Equal,
        ConstraintKind::Midpoint => Icon::Midpoint,
        ConstraintKind::Symmetric => Icon::Symmetric,
        ConstraintKind::Fix => Icon::Lock,
    }
}

/// The notice for a constraint the sketch already has.
fn already(kind: ConstraintKind) -> String {
    match kind {
        ConstraintKind::Dimension => "Already dimensioned".into(),
        ConstraintKind::Midpoint => "Already at the midpoint".into(),
        ConstraintKind::Fix => "Already fixed".into(),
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
        SketchConstraint::ArmLength { .. } => "Arm length",
        SketchConstraint::Parallel { .. } => "Parallel",
        SketchConstraint::Collinear { .. } => "Collinear",
        SketchConstraint::Perpendicular { .. } => "Perpendicular",
        SketchConstraint::Angle { .. } => "Angle",
        SketchConstraint::EqualLength { .. } | SketchConstraint::EqualRadius { .. } => "Equal",
        SketchConstraint::EqualDistance { .. } => "Equal distance",
        SketchConstraint::Tangent { .. } => "Tangent",
        SketchConstraint::PointOnEntity { .. } => "Point on curve",
        SketchConstraint::Symmetric { .. } => "Symmetric",
        SketchConstraint::Midpoint { .. } | SketchConstraint::MidpointBetween { .. } => "Midpoint",
        SketchConstraint::Concentric { .. } => "Concentric",
        SketchConstraint::Fix { .. } => "Fix",
    }
}

/// Display name of a constraint, numbered among constraints of its type.
fn constraint_name(sketch: &Sketch, id: Uuid) -> String {
    let Some((_, constraint)) = sketch.constraints.iter().find(|(i, _)| *i == id) else {
        return String::new();
    };
    let label = |c: &SketchConstraint| constraint_label(&named_by_curves(sketch, c));
    let name = label(constraint);
    let number = sketch
        .constraints
        .iter()
        .take_while(|(i, _)| *i != id)
        .filter(|(_, c)| label(c) == name)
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
                crate::sketch_fillets::fillet_name(sketch, *fillet, f.shape)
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
        let sketch = &*sketch.with_anchors_as_fixes();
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
            .map_or_default(|s| s.outbox.sketch_conflicts.clone());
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
            .map_or_default(|s| {
                (
                    s.tools.sketch_selection.clone(),
                    s.tools.constraint_picks.clone(),
                )
            })
    }

    /// The model vertices and edges the constraint picks can take, stored by the constraint that uses them.
    pub(crate) fn model_picks(cx: &ViewCx<'_>) -> ModelSnaps {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.tools.model_picks.clone())
    }

    pub(crate) fn set_sketch_picks(
        cx: &ViewCx<'_>,
        selection: Vec<SketchPick>,
        picks: Vec<SketchPick>,
    ) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.sketch_selection = selection;
                s.tools.constraint_picks = picks;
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
                        s.inbox.dimension_from_selection = true;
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
        let placement = match (&constraints[..], placed) {
            ([constraint], Some(at)) => {
                Ruler::of(&sketch, constraint).map(|ruler| ruler.click_placement(at))
            }
            _ => None,
        };
        let scale = typed
            && Self::session(&cx.read())
                .placed_draft()
                .is_some_and(|draft| !part_fixes_size(&draft, &Self::steps(&cx.read())));
        match add_constraints(&sketch, kind, constraints, placement, scale) {
            Ok(Adding::Constrains { changes, added }) => {
                if let Some(collapse) =
                    Self::edit_sketch_keeping_shape(cx, step_id, model.stored_in(changes))
                {
                    self.notify(collapse_notice(&sketch, &collapse));
                    return Added::Nothing;
                }
                return added.map_or(Added::Changes, Added::Constraint);
            }
            Ok(Adding::Releases(changes)) => {
                Self::edit_sketch(cx, step_id, changes);
                return Added::Changes;
            }
            Ok(Adding::Keeps(kept)) => return self.keep_implied(cx, step_id, kind, &sketch, kept),
            Err(AddError::OnMirrorLine(point)) => {
                let name = element_name(&sketch, SketchPick::Point(point));
                self.notify(format!(
                    "{name} is on the mirror line and can only mirror onto itself"
                ));
            }
            Err(AddError::Already) => self.notify(already(kind)),
            Err(AddError::Inconsistent) => self.notify(
                "The sketch is over defined. Remove a conflicting constraint first.".into(),
            ),
            Err(AddError::TooLarge) => self.notify(TOO_LARGE_TO_SOLVE.into()),
            Err(AddError::Conflicts(conflicts)) => {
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
                    .then(|| constraint_label(&named_by_curves(sketch, constraint)))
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
        let constraint = named_by_curves(&sketch, constraint);
        self.notify(format!("{} kept", constraint_label(&constraint)));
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
        let time = workspace_kit::history::notice_time(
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
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.tools.constraint_picks.clear();
            });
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
                s.inbox.dimension_from_selection = false;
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
                    crate::sketch::SketchMessage::ToolButton(SketchTool::Constrain(kind)),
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
                .help(Some(crate::sketch_help::sketch_help(
                    SketchTool::Constrain(kind),
                )))
                .search_names(match kind {
                    ConstraintKind::Dimension => {
                        &["distance", "length", "radius", "diameter", "angle"]
                    }
                    ConstraintKind::Collinear => &["align", "in line"],
                    ConstraintKind::Midpoint => &["middle"],
                    ConstraintKind::Symmetric => &["symmetry"],
                    ConstraintKind::Fix => &["unfix", "lock", "anchor", "ground"],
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

    /// The screen areas of the values in the edited sketch.
    fn dimension_boxes(cx: &ViewCx<'_>) -> Vec<iced::Rectangle> {
        Self::dimension_labels(cx)
            .into_iter()
            .map(|(_, label, pos, _)| {
                #[allow(clippy::cast_possible_truncation)]
                let width = dimension_layout::pill_width(&label) as f32;
                iced::Rectangle::new(
                    pos + crate::dimension::pill_offset(&label),
                    iced::Size::new(width, icara::density::height(24.0)),
                )
            })
            .collect()
    }

    /// Where a mark `side` wide and high goes beside `at`: above and left of it, or in the first other corner clear of the values and best also of the `points`.
    fn beside(cx: &ViewCx<'_>, at: iced::Point, side: f32, points: &[iced::Point]) -> iced::Point {
        let pills = Self::dimension_boxes(cx);
        let (before, after) = (-side - 8.0, 8.0);
        let corners = [
            (before, before),
            (after, before),
            (before, after),
            (after, after),
        ]
        .map(|(x, y)| iced::Point::new((at.x + x).max(0.0), (at.y + y).max(0.0)));
        let mark = |corner| iced::Rectangle::new(corner, iced::Size::new(side, side));
        let mut clear = corners.to_vec();
        clear.retain(|corner| !pills.iter().any(|pill| pill.intersects(&mark(*corner))));
        let open = clear.iter().find(|corner| {
            let near = mark(**corner).expand(4.0);
            !points.iter().any(|point| near.contains(*point))
        });
        *open.or_else(|| clear.first()).unwrap_or(&corners[0])
    }

    /// Where the cursor tip of `size` sits at `at`, inside the view and stepped below the value
    /// pills it would cover, those of the shape being drawn too, like the constraint glyphs.
    fn below_pills(&self, cx: &ViewCx<'_>, mut at: iced::Point, size: iced::Size) -> iced::Point {
        let mut pills = Self::dimension_boxes(cx);
        pills.extend(self.live_size_boxes(cx));
        let view = cx.viewport.bounds().size();
        at.x =
            at.x.min(view.width - size.width - TIP_OFFSET.x - TIP_MARGIN);
        pills.extend(Self::chain_spots(cx).into_iter().map(|(at, reach)| {
            let corner = at - iced::Vector::new(reach, reach);
            iced::Rectangle::new(corner, iced::Size::new(2.0 * reach, 2.0 * reach))
        }));
        while let Some(pill) = pills
            .iter()
            .find(|pill| pill.intersects(&iced::Rectangle::new(at + TIP_OFFSET, size)))
        {
            at.y = pill.y + pill.height - 16.0;
        }
        at.y =
            at.y.min(view.height - size.height - TIP_OFFSET.y - TIP_MARGIN);
        at
    }

    /// Where the glyphs of what the next drawing click adds show in the window, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn hint_tip_bounds(&self, cx: &ViewCx<'_>) -> Option<iced::Rectangle> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let hints = state
            .tools
            .tool_state
            .hints
            .iter()
            .filter(|c| glyph_icon(c, true).is_some())
            .count();
        let size = (hints > 0).then(|| tip_size(hints))?;
        let at = self.below_pills(cx, state.view.cursor_position, size);
        Some(iced::Rectangle::new(at + TIP_OFFSET, size))
    }

    /// The mark of an arm side a dimension holds, beside its `end` and clear of the points of `sketch`, which show at `preview_at`.
    fn lock_tip<'a>(
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
        end: Point2D,
        sketch: Option<&Sketch>,
        preview_at: impl Fn(Uuid) -> Option<Point2D>,
    ) -> Option<iced::Element<'a, Message>> {
        let on_screen = |pos: Point2D| {
            let world = state.view.last_sketch_frame.as_ref()?.lift(pos);
            let world = [world.x(), world.y(), world.z()];
            let camera = &state.view.camera;
            camera.world_to_screen(world, cx.viewport.bounds())
        };
        let points: Vec<iced::Point> = sketch
            .into_iter()
            .flat_map(Sketch::drawn_points)
            .filter_map(|(id, _)| on_screen(preview_at(*id)?))
            .collect();
        let side = LOCK_PX * state.handle_scale();
        let at = Self::beside(cx, on_screen(end)?, side, &points);
        let mark = iced::widget::container(icara::icon_mark(Icon::Lock, side));
        let padding = iced::Padding {
            top: at.y,
            left: at.x,
            right: 0.0,
            bottom: 0.0,
        };
        Some(mark.padding(padding).into())
    }

    /// Glyphs of what the next drawing click or the point drag adds, and of the automatic constraint holding the dragged point or curve.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn inference_tip<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        Self::session(cx).active_sketch?;
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let at_screen = |at: iced::Point| iced::Padding {
            top: at.y + TIP_OFFSET.y,
            left: at.x + TIP_OFFSET.x,
            right: 0.0,
            bottom: 0.0,
        };
        let drag = state
            .tools
            .point_drag
            .as_ref()
            .filter(|_| state.view.dragging);
        let hints: Vec<(Icon, bool)> = drag.map_or_else(
            || {
                state
                    .tools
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
            let size = tip_size(hints.len());
            let at = self.below_pills(cx, state.view.cursor_position, size);
            tips.push(
                iced::widget::container(icara::icon_tip(hints))
                    .padding(at_screen(at))
                    .into(),
            );
        }
        let sketch = Self::active_sketch(cx).map(|(_, sketch)| sketch);
        let preview_at = |point: Uuid| {
            state
                .tools
                .drag_preview
                .iter()
                .find(|(id, _)| *id == point)
                .map(|(_, p)| *p)
                .or_else(|| sketch.as_ref()?.point_position(point))
        };
        // A curve drag shows it at the pulled end farthest from the cursor's pull.
        let curve_drag = state
            .tools
            .curve_drag
            .as_ref()
            .filter(|_| state.view.dragging);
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
            let world = state.view.last_sketch_frame.as_ref()?.lift(pos);
            let at = state
                .view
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
        let locked = drag.and_then(PointDrag::locked);
        tips.extend(
            locked
                .and_then(|(end, _)| Self::lock_tip(cx, &state, end, sketch.as_ref(), preview_at)),
        );
        (!tips.is_empty()).then(|| iced::widget::Stack::with_children(tips).into())
    }
}

/// Where a cursor tip sits from the cursor.
const TIP_OFFSET: iced::Vector = iced::Vector::new(14.0, 18.0);
/// Space between the cursor tip and the edge of the view.
const TIP_MARGIN: f32 = 4.0;

/// The size of a cursor tip of `glyphs` glyphs.
#[allow(clippy::cast_precision_loss)]
const fn tip_size(glyphs: usize) -> iced::Size {
    iced::Size::new(20.0f32.mul_add(glyphs as f32, 8.0), 22.0)
}
