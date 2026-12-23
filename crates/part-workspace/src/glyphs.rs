//! Constraint glyphs beside the geometry they hold, shown while that geometry is hovered or selected.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::free_curve::Chain;
use modeling_module::operation::sketch_spline::named_by_curves;
use modeling_module::oval::OvalPart;

use crate::constraint_tool::{constraint_icon, constraint_label, ConstraintMessage};
use crate::dimension;
use crate::sketch::SketchMessage;
use crate::sketch_fillets::{fillet_name, fillet_picks, FilletMessage};
use crate::sketch_patterns::{
    pattern_name, pattern_picks, pattern_symbol, type_of, PatternMessage,
};

use icara::Icon;
use modeling_module::operation::sketch::{
    Point2D, ResolvedFrame, Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_fillet::CornerShape;
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::session_data::ConstraintKind;
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Where an annotation plate sits relative to its anchor on the geometry.
pub const PLATE_OFFSET: iced::Vector = iced::Vector::new(6.0, -24.0);

/// Whether a glyph plate anchored at `plate`, 20 px square, touches the 24 px high pill showing `label` at `pill`.
#[allow(clippy::cast_possible_truncation)]
fn plate_touches_pill(plate: iced::Point, pill: iced::Point, label: &str) -> bool {
    let half = dimension_layout::pill_width(label) as f32 / 2.0;
    (pill.x - half - 26.0..pill.x + half - 6.0).contains(&plate.x)
        && (pill.y - 8.0..pill.y + 36.0).contains(&plate.y)
}

/// One glyph plate of a constraint.
pub struct Glyph {
    pub id: Uuid,
    pub icon: Icon,
    pub at: iced::Point,
    /// What the constraint is and which geometry it holds.
    pub tip: String,
    /// The constraint takes part in a contradiction just reported.
    pub alert: bool,
    /// Inference added the constraint, so a drag can pull it off.
    pub automatic: bool,
}

/// The sketch elements a constraint references.
pub fn constraint_picks(sketch: &Sketch, constraint: &SketchConstraint) -> Vec<SketchPick> {
    constraint
        .refs()
        .into_iter()
        .map(|id| {
            if sketch.entity(id).is_some() {
                SketchPick::Entity(id)
            } else {
                SketchPick::Point(id)
            }
        })
        .collect()
}

/// "Line 3", "Circle 1", "Point 2", numbered among elements of the same kind.
pub fn element_name(sketch: &Sketch, pick: SketchPick) -> String {
    let kind = |entity: &SketchEntity| match entity {
        SketchEntity::Line { .. } => "Line",
        SketchEntity::Circle { .. } => "Circle",
        SketchEntity::Arc { .. } => "Arc",
        SketchEntity::Ellipse { .. } => "Ellipse",
        SketchEntity::EllipticalArc { .. } => "Elliptical arc",
        SketchEntity::Spline { .. } => "Spline",
        SketchEntity::Curve(_) => "Curve",
        SketchEntity::Text(_) => "Text",
        SketchEntity::Projected { .. } => "Projected edge",
    };
    match pick {
        SketchPick::Point(id) if id == ORIGIN => "Origin".into(),
        SketchPick::Entity(id) if id == X_AXIS => "X axis".into(),
        SketchPick::Entity(id) if id == Y_AXIS => "Y axis".into(),
        SketchPick::Point(id) | SketchPick::Entity(id) if sketch.arm_of(id).is_some() => {
            let own = sketch.arm_of(id).and_then(|arm| {
                let point = sketch.spline_points(arm.spline)?.get(arm.index)?.point;
                Some(element_name(sketch, SketchPick::Point(point)))
            });
            format!("Arm of {}", own.unwrap_or_default())
        }
        SketchPick::Point(id) => {
            let number = sketch.drawn_points().take_while(|(i, _)| *i != id).count() + 1;
            format!("Point {number}")
        }
        SketchPick::Entity(id) => {
            let Some((_, entity)) = sketch.entities.iter().find(|(i, _)| *i == id) else {
                return String::new();
            };
            let number = sketch
                .entities
                .iter()
                .take_while(|(i, _)| *i != id)
                .filter(|(_, e)| kind(e) == kind(entity))
                .count()
                + 1;
            format!("{} {number}", kind(entity))
        }
    }
}

/// Where a glyph sits: beside a line's midpoint, a circle's rim, or a point.
fn anchor(sketch: &Sketch, pick: SketchPick) -> Option<Point2D> {
    let id = match pick {
        SketchPick::Point(id) => return sketch.point_position(id),
        SketchPick::Entity(id) => id,
    };
    match sketch.entity(id)? {
        SketchEntity::Line { start, end } => {
            let (a, b) = (sketch.point_position(start)?, sketch.point_position(end)?);
            Some(Point2D::new(
                f64::midpoint(a.x, b.x),
                f64::midpoint(a.y, b.y),
            ))
        }
        SketchEntity::Circle { center, radius } => {
            let c = sketch.point_position(center)?;
            let half = radius * std::f64::consts::FRAC_1_SQRT_2;
            Some(Point2D::new(c.x - half, c.y + half))
        }
        SketchEntity::Arc { center, .. } => sketch.point_position(center),
        curve @ SketchEntity::Ellipse { .. } => Some(
            OvalPart::of(sketch, &curve)?
                .oval
                .at(0.75 * std::f64::consts::PI),
        ),
        curve @ SketchEntity::EllipticalArc { .. } => {
            let part = OvalPart::of(sketch, &curve)?;
            Some(part.at(part.sweep / 2.0))
        }
        curve @ (SketchEntity::Spline { .. } | SketchEntity::Curve(_)) => {
            let chain = Chain::of(sketch, &curve)?;
            #[allow(clippy::cast_precision_loss)]
            let middle = chain.pieces().len() as f64 / 2.0;
            Some(chain.at(middle))
        }
        // Its glyphs stand at its line.
        SketchEntity::Text(_) | SketchEntity::Projected { .. } => None,
    }
}

/// The icon of a geometric constraint, for a Coincident only when `automatic`.
pub const fn glyph_icon(constraint: &SketchConstraint, automatic: bool) -> Option<Icon> {
    use ConstraintKind as K;
    use SketchConstraint as C;
    Some(match constraint {
        C::Horizontal { .. } | C::HorizontalPoints { .. } => constraint_icon(K::Horizontal),
        C::Vertical { .. } | C::VerticalPoints { .. } => constraint_icon(K::Vertical),
        C::Parallel { .. } => constraint_icon(K::Parallel),
        C::Perpendicular { .. } => constraint_icon(K::Perpendicular),
        C::EqualLength { .. } | C::EqualRadius { .. } | C::EqualDistance { .. } => {
            constraint_icon(K::Equal)
        }
        C::Tangent { .. } => constraint_icon(K::Tangent),
        C::Concentric { .. } => constraint_icon(K::Concentric),
        C::PointOnEntity { .. } => Icon::PointOnCurve,
        C::Symmetric { .. } => constraint_icon(K::Symmetric),
        C::Midpoint { .. } | C::MidpointBetween { .. } => constraint_icon(K::Midpoint),
        // Coincident points share a dot, which already shows a user one. An automatic one needs a glyph to keep it by.
        C::Coincident { .. } if automatic => constraint_icon(K::Coincident),
        C::Coincident { .. }
        | C::Distance { .. }
        | C::PointLineDistance { .. }
        | C::Radius { .. }
        | C::Angle { .. } => return None,
    })
}

/// The glyph of a geometric constraint and the elements it sits beside.
fn glyph_of(
    sketch: &Sketch,
    constraint: &SketchConstraint,
    automatic: bool,
) -> Option<(Icon, Vec<SketchPick>)> {
    use SketchConstraint as C;
    let icon = glyph_icon(constraint, automatic)?;
    let picks = constraint_picks(sketch, constraint);
    let beside = match constraint {
        C::PointOnEntity { .. }
        | C::Symmetric { .. }
        | C::Midpoint { .. }
        | C::MidpointBetween { .. }
        | C::Coincident { .. } => picks
            .into_iter()
            .filter(|p| matches!(p, SketchPick::Point(_)))
            .take(1)
            .collect(),
        C::HorizontalPoints { .. } | C::VerticalPoints { .. } => picks,
        C::EqualDistance { a, b } => vec![SketchPick::Point(a[1]), SketchPick::Point(b[1])],
        _ => picks
            .into_iter()
            .filter(|p| matches!(p, SketchPick::Entity(_)))
            .collect(),
    };
    Some((icon, beside))
}

impl PartWorkspace {
    /// Glyphs of the constraints on hovered or selected geometry, or all of them with Show all.
    pub(crate) fn constraint_glyphs(&self, cx: &ViewCx<'_>) -> Vec<Glyph> {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return vec![];
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = state.view.last_sketch_frame.clone() else {
            return vec![];
        };
        let bounds = cx.viewport.bounds();
        let conflicts = self.shown_conflicts(cx);
        let focus: Vec<SketchPick> = state
            .tools
            .sketch_hover
            .into_iter()
            .chain(state.tools.sketch_selection.iter().copied())
            .chain(state.tools.constraint_picks.iter().copied())
            .collect();
        // Automatic constraints on the ends of a focused curve show too, so every one can be found and kept.
        let ends: Vec<SketchPick> = focus
            .iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) => sketch.entity(*id),
                SketchPick::Point(_) => None,
            })
            .flat_map(|entity| entity.points())
            .map(SketchPick::Point)
            .collect();
        let mut out = Vec::new();
        for (id, constraint) in &sketch.constraints {
            // A fillet shows one glyph for the constraints it owns.
            if sketch.fillet_owning(*id).is_some() {
                continue;
            }
            let automatic = sketch.is_automatic(*id);
            let constraint = &named_by_curves(&sketch, constraint);
            let Some((plate, beside)) = glyph_of(&sketch, constraint, automatic) else {
                continue;
            };
            let picks = constraint_picks(&sketch, constraint);
            let plates: Vec<iced::Point> = beside
                .into_iter()
                .filter_map(|pick| {
                    let world = frame.lift(anchor(&sketch, pick)?);
                    state
                        .view
                        .camera
                        .world_to_screen([world.x(), world.y(), world.z()], bounds)
                })
                .collect();
            // Glyphs stay while the cursor moves from the geometry onto them.
            let under_cursor = plates.iter().any(|at| {
                let plate = *at + PLATE_OFFSET + iced::Vector::new(8.0, 8.0);
                plate.distance(state.view.cursor_position) < 20.0
            });
            let visible = cx.shared.show_constraints
                || conflicts.contains(id)
                || under_cursor
                || self.hovered_glyph == Some(*id)
                || self.selected_constraint == Some(*id)
                || picks.iter().any(|p| focus.contains(p))
                || (automatic && picks.iter().any(|p| ends.contains(p)));
            if !visible {
                continue;
            }
            let names: Vec<String> = picks.iter().map(|p| element_name(&sketch, *p)).collect();
            let mut tip = format!("{}: {}", constraint_label(constraint), names.join(", "));
            if automatic {
                tip.push_str(&icara::pointer::tap_word(
                    "\nAutomatic: a drag can pull it off. Click to keep or remove it.",
                ));
            }
            out.extend(plates.into_iter().map(|at| Glyph {
                id: *id,
                icon: plate,
                at,
                tip: tip.clone(),
                alert: conflicts.contains(id),
                automatic,
            }));
        }
        out.extend(self.pattern_glyphs(cx, &sketch, &state, &frame, &focus));
        out.extend(self.fillet_glyphs(cx, &sketch, &state, &frame, &focus));
        out
    }

    /// One glyph per fillet beside its first corner's curve, shown like constraint glyphs.
    fn fillet_glyphs(
        &self,
        cx: &ViewCx<'_>,
        sketch: &Sketch,
        state: &ModelingViewportState,
        frame: &ResolvedFrame,
        focus: &[SketchPick],
    ) -> Vec<Glyph> {
        let bounds = cx.viewport.bounds();
        let mut out = Vec::new();
        for (id, fillet) in &sketch.fillets {
            let picks = fillet_picks(sketch, *id);
            let Some(at) = picks
                .first()
                .and_then(|first| anchor(sketch, *first))
                .and_then(|p| {
                    let world = frame.lift(p);
                    state
                        .view
                        .camera
                        .world_to_screen([world.x(), world.y(), world.z()], bounds)
                })
            else {
                continue;
            };
            let plate = at + PLATE_OFFSET + iced::Vector::new(8.0, 8.0);
            let visible = cx.shared.show_constraints
                || plate.distance(state.view.cursor_position) < 20.0
                || self.hovered_glyph == Some(*id)
                || self.selected_constraint == Some(*id)
                || picks.iter().any(|p| focus.contains(p));
            if !visible {
                continue;
            }
            let icon = match fillet.shape {
                CornerShape::Fillet => Icon::Fillet,
                CornerShape::Chamfer(_) => Icon::Chamfer,
            };
            let corners = match fillet.corners.len() {
                1 => "1 corner".to_string(),
                n => format!("{n} corners"),
            };
            out.push(Glyph {
                id: *id,
                icon,
                at,
                tip: format!("{}: {corners}", fillet_name(sketch, *id, fillet.shape)),
                alert: false,
                automatic: false,
            });
        }
        out
    }

    /// One glyph per pattern beside its first curve, shown like constraint glyphs.
    fn pattern_glyphs(
        &self,
        cx: &ViewCx<'_>,
        sketch: &Sketch,
        state: &ModelingViewportState,
        frame: &ResolvedFrame,
        focus: &[SketchPick],
    ) -> Vec<Glyph> {
        let bounds = cx.viewport.bounds();
        let mut out = Vec::new();
        for (id, pattern) in &sketch.patterns {
            let picks = pattern_picks(sketch, *id);
            let Some(at) = pattern
                .sources
                .first()
                .and_then(|first| anchor(sketch, SketchPick::Entity(*first)))
                .and_then(|p| {
                    let world = frame.lift(p);
                    state
                        .view
                        .camera
                        .world_to_screen([world.x(), world.y(), world.z()], bounds)
                })
            else {
                continue;
            };
            let plate = at + PLATE_OFFSET + iced::Vector::new(8.0, 8.0);
            let visible = cx.shared.show_constraints
                || plate.distance(state.view.cursor_position) < 20.0
                || self.hovered_glyph == Some(*id)
                || self.selected_constraint == Some(*id)
                || picks.iter().any(|p| focus.contains(p));
            if !visible {
                continue;
            }
            let names = crate::sketch_patterns::source_names(sketch, pattern);
            let layout = match &pattern.kind {
                PatternKind::Mirror { .. } => String::new(),
                PatternKind::Linear { first, second } => second.as_ref().map_or_else(
                    || format!("{} of ", first.count),
                    |row| format!("{} x {} of ", first.count, row.count),
                ),
                PatternKind::Circular { count, .. } => format!("{count} of "),
                PatternKind::Offset { distance, .. } => format!(
                    "{} of ",
                    Self::measure_label(
                        cx,
                        modeling_workspace::viewport::ruler::Measure::Length,
                        distance.abs()
                    )
                ),
            };
            out.push(Glyph {
                id: *id,
                icon: pattern_symbol(type_of(&pattern.kind)).0,
                at,
                tip: format!(
                    "{}: {layout}{}",
                    pattern_name(sketch, *id, &pattern.kind),
                    names.join(", ")
                ),
                alert: false,
                automatic: false,
            });
        }
        out
    }

    pub(crate) fn set_show_constraints(cx: &mut Cx<'_>, show: bool) {
        cx.shared.show_constraints = show;
        let root = storage::layout::projects_root();
        if let Err(e) = workspace_kit::ui::library::set_show_constraints(&root, show) {
            cx.request(workspace::Request::FileError(format!(
                "Saving the constraint setting failed. {e}"
            )));
        }
    }

    /// Highlights the geometry of the hovered glyph.
    pub(crate) fn hover_glyph(&mut self, cx: &ViewCx<'_>, id: Option<Uuid>) {
        self.hovered_glyph = id;
        let highlight = id
            .and_then(|id| {
                let (_, sketch) = Self::active_sketch(cx)?;
                match sketch.constraints.iter().find(|(i, _)| *i == id) {
                    Some((_, constraint)) => Some(constraint_picks(
                        &sketch,
                        &named_by_curves(&sketch, constraint),
                    )),
                    None if sketch.fillet(id).is_some() => Some(fillet_picks(&sketch, id)),
                    None => Some(pattern_picks(&sketch, id)),
                }
            })
            .unwrap_or_default();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted = highlight);
    }

    /// The name of constraint `id` beside its glyph while a refused constraint names it as a conflict.
    fn refusal_caption<'a>(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<iced::Element<'a, Message>> {
        if !self.sketch_notice.as_ref()?.conflicts.contains(&id) {
            return None;
        }
        let (step_id, sketch) = Self::active_sketch(cx)?;
        Some(icara::alert_caption(Self::conflict_name(
            cx, step_id, &sketch, id,
        )))
    }

    /// The distance pills of the active sketch's offsets, all but the one its dialog edits.
    fn offset_labels(cx: &ViewCx<'_>) -> Vec<(Uuid, String, iced::Point)> {
        let Some((step_id, sketch)) = Self::active_sketch(cx) else {
            return vec![];
        };
        let step = Self::step(cx, step_id);
        let open = Self::pattern_draft(cx).map(|e| e.id);
        Self::dimension_layout(cx, &sketch)
            .into_iter()
            .filter(|placed| sketch.pattern(placed.id).is_some() && Some(placed.id) != open)
            .filter_map(|placed| {
                let at = Self::dimension_anchor(cx, &placed.ruler, placed.at)?;
                let label = Self::offset_pill_text(cx, step.as_ref(), placed.id, &placed.ruler);
                Some((placed.id, label, at))
            })
            .collect()
    }

    /// Sketch annotations: dimension pills and constraint glyphs, nudged
    /// apart so overlapping anchors stay readable.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass lays out every kind of annotation"
    )]
    pub(crate) fn annotation_overlays<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Vec<iced::Element<'a, Message>> {
        use iced::widget::container;

        enum Plate {
            Dimension(String, bool),
            Offset(String),
            Glyph(Glyph),
        }
        let mut annotations: Vec<(Uuid, iced::Point, Plate)> = Self::dimension_labels(cx)
            .into_iter()
            .map(|(id, label, pos, driven)| (id, pos, Plate::Dimension(label, driven)))
            .collect();
        annotations.extend(
            Self::offset_labels(cx)
                .into_iter()
                .map(|(id, label, pos)| (id, pos, Plate::Offset(label))),
        );
        annotations.extend(
            self.constraint_glyphs(cx)
                .into_iter()
                .map(|g| (g.id, g.at, Plate::Glyph(g))),
        );
        for i in 1..annotations.len() {
            let (before, after) = annotations.split_at_mut(i);
            let (_, pos, plate) = &mut after[0];
            if matches!(plate, Plate::Dimension(..) | Plate::Offset(_)) {
                continue;
            }
            while before.iter().any(|(_, p, other)| match other {
                Plate::Dimension(label, _) | Plate::Offset(label) => {
                    plate_touches_pill(*pos, *p, label)
                }
                Plate::Glyph(_) => (p.x - pos.x).abs() < 34.0 && (p.y - pos.y).abs() < 14.0,
            }) {
                pos.y += 16.0;
            }
        }
        let conflicts = self.shown_conflicts(cx);
        let bar_shown = self.bar_shown(cx);
        let mut overlays = Vec::new();
        for (id, pos, plate) in annotations {
            let mut row = iced::widget::row![].spacing(2);
            let mut offset = PLATE_OFFSET;
            let mut pill_width = None;
            match plate {
                Plate::Dimension(..)
                    if self.dimension_edit.as_ref().and_then(|e| e.existing) == Some(id) =>
                {
                    continue;
                }
                Plate::Dimension(label, driven) => {
                    offset = dimension::pill_offset(&label);
                    pill_width = Some(dimension::drawn_pill_width(&label));
                    let select = Some(Message::Constraint(ConstraintMessage::SelectDimension(id)));
                    let pill: iced::Element<'_, Message> = if driven {
                        icara::tooltip(
                            icara::quiet_pill_button(label, select),
                            "Driven dimension: shows the measured value",
                        )
                    } else if conflicts.contains(&id) {
                        icara::alert_pill_button(label, select).into()
                    } else {
                        icara::pill_button(label, select).into()
                    };
                    row = row.push(icara::grab(
                        pill,
                        Message::Constraint(ConstraintMessage::GrabDimension(id)),
                        Message::Constraint(ConstraintMessage::ReleaseDimension),
                    ));
                }
                Plate::Offset(label) => {
                    offset = dimension::pill_offset(&label);
                    pill_width = Some(dimension::drawn_pill_width(&label));
                    row = row.push(icara::pill_button(
                        label,
                        Some(Message::SketchPattern(PatternMessage::Edit(id))),
                    ));
                }
                Plate::Glyph(glyph) => {
                    let selected = self.selected_constraint == Some(id);
                    let plate = icara::glyph_button(
                        glyph.icon,
                        Some(Message::Constraint(ConstraintMessage::SelectConstraint(id))),
                    )
                    .selected(selected || self.hovered_glyph == Some(id))
                    .alert(glyph.alert)
                    .muted(glyph.automatic);
                    row = row.push(icara::tooltip(
                        iced::widget::mouse_area(plate)
                            .on_enter(Message::Sketch(SketchMessage::HoverGlyph(Some(id))))
                            .on_exit(Message::Sketch(SketchMessage::HoverGlyph(None))),
                        glyph.tip,
                    ));
                    row = row.push(self.refusal_caption(cx, id));
                    if selected {
                        let owner = Self::active_sketch(cx)
                            .map_or(Owner::Constraint, |(_, sketch)| Owner::of(&sketch, id));
                        row = row.extend(glyph_actions(id, owner, glyph.automatic));
                    }
                }
            }
            if let Some(width) = pill_width {
                overlays.push(dimension::inside_view(
                    cx,
                    row.into(),
                    pos + offset,
                    width,
                    icara::density::height(24.0),
                    bar_shown,
                ));
                continue;
            }
            overlays.push(
                container(row)
                    .padding(iced::Padding {
                        top: (pos.y + offset.y).max(0.0),
                        left: (pos.x + offset.x).max(0.0),
                        right: 0.0,
                        bottom: 0.0,
                    })
                    .into(),
            );
        }
        overlays
    }
}

/// What a glyph stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Constraint,
    Pattern,
    Fillet,
}

impl Owner {
    fn of(sketch: &Sketch, id: Uuid) -> Self {
        if sketch.pattern(id).is_some() {
            Self::Pattern
        } else if sketch.fillet(id).is_some() {
            Self::Fillet
        } else {
            Self::Constraint
        }
    }
}

/// The buttons beside a selected glyph: Edit for a pattern, Edit and Take control for a fillet, Keep and Remove for an automatic constraint, else delete.
fn glyph_actions<'a>(id: Uuid, owner: Owner, automatic: bool) -> Vec<iced::Element<'a, Message>> {
    let mut actions = vec![];
    match owner {
        Owner::Pattern => actions.push(
            icara::pill_button(
                "Edit",
                Some(Message::SketchPattern(PatternMessage::Edit(id))),
            )
            .into(),
        ),
        Owner::Fillet => {
            actions.push(
                icara::pill_button("Edit", Some(Message::SketchFillet(FilletMessage::Edit(id))))
                    .into(),
            );
            actions.push(
                icara::pill_button(
                    "Take control",
                    Some(Message::SketchFillet(FilletMessage::Release(id))),
                )
                .into(),
            );
        }
        Owner::Constraint => {}
    }
    let delete = Some(Message::Constraint(ConstraintMessage::DeleteConstraint));
    if automatic {
        actions.push(
            icara::pill_button(
                "Keep",
                Some(Message::Constraint(ConstraintMessage::KeepConstraint)),
            )
            .into(),
        );
        actions.push(icara::pill_button("Remove", delete).into());
    } else {
        actions.push(icara::tooltip(
            icara::icon_pill_button(Icon::Delete, delete),
            "Delete constraint",
        ));
    }
    actions
}
