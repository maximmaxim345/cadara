//! Constraint glyphs beside the geometry they hold, shown while that geometry is hovered or selected.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::inputs::HeldFiles;
use modeling_module::operation::sketch_spline::named_by_curves;

use crate::constraint_tool::{constraint_icon, constraint_label, ConstraintMessage};
use crate::dimension;
use crate::glyph_rows::{self, Beside, Curves, PLATE};
use crate::sketch::SketchMessage;
use crate::sketch_fillets::{fillet_name, fillet_picks, FilletMessage};
use crate::sketch_patterns::{
    pattern_name, pattern_picks, pattern_symbol, type_of, PatternMessage,
};
use workspace_kit::views::open_dialog_tip;

use icara::theme::{DANGER, DISABLED_INK, INK, OUTLINE};
use icara::Icon;
use modeling_module::operation::sketch::{
    Point2D, ResolvedFrame, Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_fillet::CornerShape;
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::session_data::ConstraintKind;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::dimension_layout;
use modeling_workspace::viewport::sketch_mode::{drag_draws, SketchPick};
use modeling_workspace::viewport::state::ModelingViewportState;
use std::cell::{OnceCell, Ref};
use uuid::Uuid;

/// One glyph plate of a constraint, pattern or fillet.
pub struct Glyph {
    pub id: Uuid,
    pub icon: Icon,
    /// What it sits beside, and the row it is in with the other glyphs there.
    #[cfg_attr(not(debug_driver), allow(dead_code))]
    pub beside: SketchPick,
    row: usize,
    /// Its center on screen.
    pub at: iced::Point,
    /// What the constraint is and which geometry it holds.
    pub tip: String,
    /// The constraint takes part in a contradiction just reported.
    pub alert: bool,
    /// Inference added the constraint, so a drag can pull it off.
    pub automatic: bool,
    /// It is selected or belongs to what is hovered or selected, so it lies above the glyphs of other rows.
    raised: bool,
}

/// The glyphs beside one element, or beside points at one place.
struct Row {
    beside: Beside,
    /// The element of each glyph with its place in [`GlyphRows::marks`].
    marks: Vec<(SketchPick, usize)>,
    /// The centers of its glyphs on screen, once something asked for them.
    centers: OnceCell<Vec<iced::Point>>,
}

/// The rows of the active sketch, kept while the pointer moves over it.
#[derive(Default)]
pub struct GlyphRows {
    sketch: Sketch,
    /// The font files of the texts of `sketch`.
    files: HeldFiles,
    curves: Curves,
    marks: Vec<Mark>,
    rows: Vec<Row>,
    view: Option<ShownIn>,
}

/// What the places of the rows of a sketch follow from besides the sketch.
#[derive(PartialEq)]
struct ShownIn {
    camera: Camera,
    frame: ResolvedFrame,
    bounds: iced::Rectangle,
    touch: bool,
    /// The values the rows keep off.
    pills: Vec<iced::Rectangle>,
}

impl GlyphRows {
    /// Drops what no longer holds for `sketch` shown in `view`.
    fn update(&mut self, sketch: &Sketch, files: &HeldFiles, view: ShownIn) {
        if self.sketch != *sketch || self.files != *files {
            let marks = marks(sketch);
            *self = Self {
                rows: rows(sketch, &marks),
                marks,
                curves: Curves::of(sketch, files),
                sketch: sketch.clone(),
                files: files.clone(),
                view: None,
            };
        }
        if self.view.as_ref() != Some(&view) {
            for row in &mut self.rows {
                row.centers.take();
            }
            self.view = Some(view);
        }
    }

    fn marks<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = &'a Mark> {
        row.marks.iter().map(|(_, mark)| &self.marks[*mark])
    }

    /// The glyphs of `row` with the element each sits beside and its center on screen.
    fn placed<'a>(
        &'a self,
        row: &'a Row,
    ) -> impl Iterator<Item = (SketchPick, &'a Mark, iced::Point)> {
        let centers = row
            .centers
            .get_or_init(|| self.centers(row).unwrap_or_default());
        (row.marks.iter().zip(centers)).map(|((pick, mark), at)| (*pick, &self.marks[*mark], *at))
    }

    fn centers(&self, row: &Row) -> Option<Vec<iced::Point>> {
        let view = self.view.as_ref()?;
        let to_screen = view.camera.projector(view.bounds);
        let project = |p: Point2D| {
            let world = view.frame.lift(p);
            to_screen([world.x(), world.y(), world.z()])
        };
        let (pick, count) = (row.beside.pick, row.marks.len());
        glyph_rows::places(
            &self.sketch,
            &self.curves,
            pick,
            count,
            &view.pills,
            &project,
        )
    }
}

/// Elements whose glyphs show.
struct Focus {
    picks: Vec<SketchPick>,
    /// The ends of its curves, whose automatic constraints show too, so every one can be found and kept.
    ends: Vec<SketchPick>,
}

impl Focus {
    fn new(sketch: &Sketch, picks: impl IntoIterator<Item = SketchPick>) -> Self {
        let picks: Vec<SketchPick> = picks.into_iter().collect();
        let ends = picks
            .iter()
            .filter_map(|pick| match pick {
                SketchPick::Entity(id) => sketch.entity(*id),
                SketchPick::Point(_) => None,
            })
            .flat_map(|entity| entity.points())
            .map(SketchPick::Point)
            .collect();
        Self { picks, ends }
    }

    fn shows(&self, sketch: &Sketch, mark: &Mark) -> bool {
        mark.picks.iter().any(|p| self.picks.contains(p))
            || (sketch.is_automatic(mark.id) && mark.picks.iter().any(|p| self.ends.contains(p)))
    }
}

/// What shows as glyphs: a constraint, a pattern or a fillet.
struct Mark {
    id: Uuid,
    icon: Icon,
    /// The elements that show it.
    picks: Vec<SketchPick>,
    /// The elements it sits beside.
    beside: Vec<SketchPick>,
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
        SketchPick::Point(id) if sketch.arm_behind(id).is_some() => {
            let arm = sketch.arm_behind(id).unwrap_or(id);
            format!(
                "{}, other side",
                element_name(sketch, SketchPick::Point(arm))
            )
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

/// The icon of a geometric constraint, for a Coincident only when `automatic`.
pub const fn glyph_icon(constraint: &SketchConstraint, automatic: bool) -> Option<Icon> {
    use ConstraintKind as K;
    use SketchConstraint as C;
    Some(match constraint {
        C::Horizontal { .. } | C::HorizontalPoints { .. } => constraint_icon(K::Horizontal),
        C::Vertical { .. } | C::VerticalPoints { .. } => constraint_icon(K::Vertical),
        C::Parallel { .. } => constraint_icon(K::Parallel),
        C::Collinear { .. } => constraint_icon(K::Collinear),
        C::Perpendicular { .. } => constraint_icon(K::Perpendicular),
        C::EqualLength { .. } | C::EqualRadius { .. } | C::EqualDistance { .. } => {
            constraint_icon(K::Equal)
        }
        C::Tangent { .. } => constraint_icon(K::Tangent),
        C::Concentric { .. } => constraint_icon(K::Concentric),
        C::PointOnEntity { .. } => Icon::PointOnCurve,
        C::Symmetric { .. } => constraint_icon(K::Symmetric),
        C::Midpoint { .. } | C::MidpointBetween { .. } => constraint_icon(K::Midpoint),
        C::Fix { .. } => constraint_icon(K::Fix),
        // Coincident points share a dot, which already shows a user one. An automatic one needs a glyph to keep it by.
        C::Coincident { .. } if automatic => constraint_icon(K::Coincident),
        C::Coincident { .. }
        | C::Distance { .. }
        | C::PointLineDistance { .. }
        | C::Radius { .. }
        | C::ArmLength { .. }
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
        C::HorizontalPoints { .. } | C::VerticalPoints { .. } | C::Fix { .. } => picks,
        C::EqualDistance { a, b } => vec![SketchPick::Point(a[1]), SketchPick::Point(b[1])],
        _ => picks
            .into_iter()
            .filter(|p| matches!(p, SketchPick::Entity(_)))
            .collect(),
    };
    Some((icon, beside))
}

/// Everything of the sketch with a glyph, a pattern or fillet beside its first curve.
fn marks(sketch: &Sketch) -> Vec<Mark> {
    let constraints = sketch
        .constraints
        .iter()
        // A fillet shows one glyph for the constraints it owns.
        .filter(|(id, _)| sketch.fillet_owning(*id).is_none())
        .filter_map(|(id, constraint)| {
            let constraint = &named_by_curves(sketch, constraint);
            let (icon, beside) = glyph_of(sketch, constraint, sketch.is_automatic(*id))?;
            Some(Mark {
                id: *id,
                icon,
                picks: constraint_picks(sketch, constraint),
                beside,
            })
        });
    let patterns = sketch.patterns.iter().map(|(id, pattern)| Mark {
        id: *id,
        icon: pattern_symbol(type_of(&pattern.kind)).0,
        picks: pattern_picks(sketch, *id),
        beside: (pattern.sources.first().copied())
            .map(SketchPick::Entity)
            .into_iter()
            .collect(),
    });
    let fillets = sketch.fillets.iter().map(|(id, fillet)| {
        let picks = fillet_picks(sketch, *id);
        Mark {
            id: *id,
            icon: match fillet.shape {
                CornerShape::Fillet => Icon::Fillet,
                CornerShape::Chamfer(_) => Icon::Chamfer,
            },
            beside: picks.iter().take(1).copied().collect(),
            picks,
        }
    });
    constraints.chain(patterns).chain(fillets).collect()
}

/// The rows `marks` lie in.
fn rows(sketch: &Sketch, marks: &[Mark]) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for (index, mark) in marks.iter().enumerate() {
        for pick in &mark.beside {
            let beside = Beside::new(sketch, *pick);
            match rows.iter_mut().find(|row| row.beside.shares_row(beside)) {
                Some(row) if row.marks.iter().any(|(_, m)| *m == index) => {}
                Some(row) => row.marks.push((*pick, index)),
                None => rows.push(Row {
                    beside,
                    marks: vec![(*pick, index)],
                    centers: OnceCell::new(),
                }),
            }
        }
    }
    rows
}

impl PartWorkspace {
    /// The rows of glyphs of `sketch`, clear of the values at `pills`.
    fn glyph_rows(
        &self,
        cx: &ViewCx<'_>,
        sketch: &Sketch,
        pills: &[iced::Rectangle],
    ) -> Option<Ref<'_, GlyphRows>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let view = ShownIn {
            camera: state.view.camera.clone(),
            frame: state.view.last_sketch_frame.clone()?,
            bounds: cx.viewport.bounds(),
            touch: icara::density::touch(),
            pills: pills.to_vec(),
        };
        self.glyph_rows
            .borrow_mut()
            .update(sketch, &HeldFiles::of(sketch, &**cx.view), view);
        Some(self.glyph_rows.borrow())
    }

    /// Glyphs of the constraints, patterns and fillets on hovered or selected geometry, or all of them with Show all, clear of the values at `pills`.
    pub(crate) fn constraint_glyphs(
        &self,
        cx: &ViewCx<'_>,
        pills: &[iced::Rectangle],
    ) -> Vec<Glyph> {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return vec![];
        };
        let sketch = sketch.with_anchors_as_fixes();
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(rows) = self.glyph_rows(cx, &sketch, pills) else {
            return vec![];
        };
        let conflicts = self.shown_conflicts(cx);
        let focus = Focus::new(
            &sketch,
            (state.tools.sketch_hover.into_iter())
                .chain(self.held_glyphs)
                .chain(state.tools.sketch_selection.iter().copied())
                .chain(state.tools.constraint_picks.iter().copied()),
        );
        let selected = |mark: &Mark| self.selected_constraint == Some(mark.id);
        let mut glyphs: Vec<Glyph> = vec![];
        for (index, row) in rows.rows.iter().enumerate() {
            // The whole row stays beside a selected glyph, so its buttons stay put too.
            let whole = cx.shared.show_constraints || rows.marks(row).any(selected);
            let visible = |mark: &Mark| {
                whole
                    || self.hovered_glyph == Some(mark.id)
                    || conflicts.contains(&mark.id)
                    || focus.shows(&sketch, mark)
            };
            if !rows.marks(row).any(visible) {
                continue;
            }
            let shown = rows.placed(row).filter(|(_, mark, _)| visible(mark));
            glyphs.extend(shown.map(|(pick, mark, at)| Glyph {
                id: mark.id,
                icon: mark.icon,
                beside: pick,
                row: index,
                at,
                tip: Self::glyph_tip(cx, &sketch, mark),
                alert: conflicts.contains(&mark.id),
                automatic: sketch.is_automatic(mark.id),
                raised: selected(mark) || focus.shows(&sketch, mark),
            }));
        }
        glyphs.sort_by_key(|glyph| glyph.raised);
        glyphs
    }

    /// Keeps the glyphs of the last hovered element while the cursor moves onto them and along their row.
    pub(crate) fn hold_glyphs(&mut self, cx: &ViewCx<'_>) {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let hover = state.tools.sketch_hover;
        if hover.is_some() || !self.near_held_glyph(cx, state.view.cursor_position) {
            self.held_glyphs = hover;
        }
    }

    /// Whether the cursor is on or close to a glyph of the element last under it.
    fn near_held_glyph(&self, cx: &ViewCx<'_>, cursor: iced::Point) -> bool {
        let Some(held) = self.held_glyphs else {
            return false;
        };
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return false;
        };
        let held = Focus::new(&sketch, [held]);
        self.glyph_rows(cx, &sketch, &pill_bounds(&Self::value_pills(cx)))
            .is_some_and(|rows| {
                rows.rows
                    .iter()
                    .filter(|row| rows.marks(row).any(|mark| held.shows(&sketch, mark)))
                    .flat_map(|row| rows.placed(row))
                    .any(|(_, mark, at)| held.shows(&sketch, mark) && at.distance(cursor) < 24.0)
            })
    }

    /// Tells the view what the glyphs beside the selection cover, so its ruler's value keeps off them.
    pub(crate) fn sync_glyph_boxes(&self, cx: &ViewCx<'_>) {
        let boxes = self.selection_glyph_boxes(cx);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.glyph_boxes = boxes);
    }

    fn selection_glyph_boxes(&self, cx: &ViewCx<'_>) -> Vec<(Point2D, Point2D)> {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return vec![];
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return vec![];
        };
        let Some(frame) = &state.view.last_sketch_frame else {
            return vec![];
        };
        let selection = &state.tools.sketch_selection;
        if selection.is_empty() {
            return vec![];
        }
        let selection: Vec<Beside> = (selection.iter())
            .map(|pick| Beside::new(&sketch, *pick))
            .collect();
        let pills = pill_bounds(&Self::value_pills(cx));
        let Some(rows) = self.glyph_rows(cx, &sketch, &pills) else {
            return vec![];
        };
        rows.rows
            .iter()
            .filter(|row| selection.iter().any(|pick| pick.shares_row(row.beside)))
            .filter_map(|row| {
                let covered = (rows.placed(row))
                    .map(|(_, _, at)| iced::Rectangle::new(plate_corner(at), PLATE))
                    .reduce(|all, plate| all.union(&plate))?;
                let bounds = cx.viewport.bounds();
                dimension_layout::box_on_plane(&state.view.camera, frame, covered, bounds)
            })
            .collect()
    }

    /// What `mark` is and which geometry it holds.
    fn glyph_tip(cx: &ViewCx<'_>, sketch: &Sketch, mark: &Mark) -> String {
        let id = mark.id;
        if let Some(fillet) = sketch.fillet(id) {
            let corners = match fillet.corners.len() {
                1 => "1 corner".to_string(),
                n => format!("{n} corners"),
            };
            return format!("{}: {corners}", fillet_name(sketch, id, fillet.shape));
        }
        if let Some(pattern) = sketch.pattern(id) {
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
            return format!(
                "{}: {layout}{}",
                pattern_name(sketch, id, &pattern.kind),
                names.join(", ")
            );
        }
        let Some((_, constraint)) = sketch.constraints.iter().find(|(i, _)| *i == id) else {
            return String::new();
        };
        let names: Vec<String> = (mark.picks.iter())
            .map(|p| element_name(sketch, *p))
            .collect();
        let mut tip = format!(
            "{}: {}",
            constraint_label(&named_by_curves(sketch, constraint)),
            names.join(", ")
        );
        if sketch.is_automatic(id) {
            tip.push_str(&icara::pointer::tap_word(
                "\nAutomatic: a drag can pull it off. Click to keep or remove it.",
            ));
        }
        tip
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
                let sketch = sketch.with_anchors_as_fixes();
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

    /// The value pills of the active sketch with their centers on screen, the selection ruler's without an id.
    fn value_pills(cx: &ViewCx<'_>) -> Vec<(Option<Uuid>, iced::Point, Pill)> {
        let dimensions = Self::dimension_labels(cx)
            .into_iter()
            .map(|(id, label, at, driven)| (Some(id), at, Pill::Dimension(label, driven)));
        let offsets = Self::offset_labels(cx)
            .into_iter()
            .map(|(id, label, at)| (Some(id), at, Pill::Offset(label)));
        let ruler = Self::ruler(cx).and_then(|ruler| {
            let at = Self::dimension_anchor(cx, &ruler, None)?;
            Some((None, at, Pill::Ruler(Self::ruler_text(cx, &ruler))))
        });
        dimensions.chain(offsets).chain(ruler).collect()
    }

    /// The glyphs of the active sketch clear of its values.
    #[cfg(debug_driver)]
    pub(crate) fn placed_glyphs(&self, cx: &ViewCx<'_>) -> Vec<Glyph> {
        self.constraint_glyphs(cx, &pill_bounds(&Self::value_pills(cx)))
    }

    /// Sketch annotations: dimension pills and constraint glyphs clear of them.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn annotation_overlays<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Vec<iced::Element<'a, Message>> {
        let pills = Self::value_pills(cx);
        let glyphs = self.constraint_glyphs(cx, &pill_bounds(&pills));
        let conflicts = self.shown_conflicts(cx);
        let bar_shown = self.bar_shown(cx);
        // A click meant for the shape being drawn never opens a value it lands on.
        let drawing = drag_draws(Self::session(cx).active_tool);
        let held = self.sketch_held(cx);
        let mut overlays = Vec::new();
        // Below every value and plate, so a finger on one takes it, whatever else is in reach.
        if icara::density::touch() {
            overlays.extend(glyphs.iter().map(finger_reach));
        }
        for (id, at, pill) in pills {
            // The ruler draws its own.
            let Some(id) = id else { continue };
            let offset = dimension::pill_offset(pill.label());
            let width = dimension::drawn_pill_width(pill.label());
            let content: iced::Element<'_, Message> = match pill {
                Pill::Ruler(_) => continue,
                Pill::Dimension(..)
                    if self.dimension_edit.as_ref().and_then(|e| e.existing) == Some(id) =>
                {
                    continue;
                }
                Pill::Dimension(label, driven) => {
                    let select = (!held)
                        .then_some(Message::Constraint(ConstraintMessage::SelectDimension(id)));
                    let conflicting = conflicts.contains(&id);
                    let pill: iced::Element<'_, Message> = if drawing {
                        let (ink, outline) = match (driven, conflicting) {
                            (true, _) => (DISABLED_INK, OUTLINE),
                            (false, true) => (DANGER, DANGER),
                            (false, false) => (INK, OUTLINE),
                        };
                        icara::passive_pill(label, ink, outline)
                    } else if driven && !held {
                        icara::tooltip(
                            icara::quiet_pill_button(label, select),
                            "Driven dimension: shows the measured value",
                        )
                    } else if conflicting {
                        icara::alert_pill_button(label, select).into()
                    } else {
                        icara::pill_button(label, select).into()
                    };
                    if drawing {
                        pill
                    } else if held {
                        icara::tooltip(pill, open_dialog_tip())
                    } else {
                        icara::grab(
                            pill,
                            Message::Constraint(ConstraintMessage::GrabDimension(id)),
                            Message::Constraint(ConstraintMessage::ReleaseDimension),
                        )
                    }
                }
                Pill::Offset(label) if drawing => icara::passive_pill(label, INK, OUTLINE),
                Pill::Offset(label) if held => {
                    icara::tooltip(icara::pill_button(label, None), open_dialog_tip())
                }
                Pill::Offset(label) => icara::pill_button(
                    label,
                    Some(Message::SketchPattern(PatternMessage::Edit(id))),
                )
                .into(),
            };
            overlays.push(dimension::inside_view(
                cx,
                content,
                at + offset,
                width,
                icara::density::height(24.0),
                bar_shown,
            ));
        }
        let mut details = Vec::new();
        for glyph in &glyphs {
            let id = glyph.id;
            let selected = self.selected_constraint == Some(id);
            let plate = icara::glyph_button(
                glyph.icon,
                (!held).then_some(Message::Constraint(ConstraintMessage::SelectConstraint(id))),
            )
            .selected(selected || self.hovered_glyph == Some(id))
            .alert(glyph.alert)
            .muted(glyph.automatic);
            let corner = plate_corner(glyph.at);
            overlays.push(at_corner(
                icara::tooltip(
                    iced::widget::mouse_area(plate)
                        .on_enter(Message::Sketch(SketchMessage::HoverGlyph(id)))
                        .on_exit(Message::Sketch(SketchMessage::LeaveGlyph(id))),
                    glyph.tip.clone(),
                ),
                corner,
            ));
            let caption = self.refusal_caption(cx, id);
            if caption.is_none() && !selected {
                continue;
            }
            let mut row = iced::widget::row![].spacing(2).push(caption);
            if selected {
                let owner = Self::active_sketch(cx)
                    .map_or(Owner::Constraint, |(_, sketch)| Owner::of(&sketch, id));
                row = row.extend(glyph_actions(id, owner, glyph.automatic));
            }
            // Past the glyphs of its row on the same height, so it covers none of them.
            let height = icara::density::height(24.0);
            let right = glyphs
                .iter()
                .filter(|other| other.row == glyph.row && other.at.x > glyph.at.x)
                .filter(|other| (-PLATE.height..height).contains(&(other.at.y - glyph.at.y)))
                .map(|other| other.at.x)
                .fold(glyph.at.x, f32::max);
            details.push(at_corner(
                row.into(),
                iced::Point::new(right + PLATE.width / 2.0 + 2.0, corner.y),
            ));
        }
        overlays.extend(details);
        overlays
    }
}

/// A value of the active sketch on its pill.
enum Pill {
    /// A dimension's value and whether it is driven.
    Dimension(String, bool),
    Offset(String),
    Ruler(String),
}

impl Pill {
    fn label(&self) -> &str {
        match self {
            Self::Dimension(label, _) | Self::Offset(label) | Self::Ruler(label) => label,
        }
    }
}

/// What a finger may press for `glyph` around its plate.
fn finger_reach<'a>(glyph: &Glyph) -> iced::Element<'a, Message> {
    let select = ConstraintMessage::SelectConstraint(glyph.id);
    at_corner(
        icara::glyph_reach(Message::Constraint(select)),
        plate_corner(glyph.at),
    )
}

/// Top left of the plate of a glyph centered at `at`.
fn plate_corner(at: iced::Point) -> iced::Point {
    at - iced::Vector::new(PLATE.width / 2.0, PLATE.height / 2.0)
}

/// What the pills of [`PartWorkspace::value_pills`] cover, all but the ruler's, which keeps off the glyphs itself.
fn pill_bounds(pills: &[(Option<Uuid>, iced::Point, Pill)]) -> Vec<iced::Rectangle> {
    pills
        .iter()
        .filter(|(id, _, _)| id.is_some())
        .map(|(_, at, pill)| {
            #[allow(clippy::cast_possible_truncation)]
            let width = dimension_layout::pill_width(pill.label()) as f32;
            iced::Rectangle::new(
                *at + dimension::pill_offset(pill.label()),
                iced::Size::new(width, icara::density::height(24.0)),
            )
        })
        .collect()
}

/// `content` with its top left at `corner` of the view, moved inside its top and left edge.
fn at_corner(
    content: iced::Element<'_, Message>,
    corner: iced::Point,
) -> iced::Element<'_, Message> {
    iced::widget::container(content)
        .padding(iced::Padding {
            top: corner.y.max(0.0),
            left: corner.x.max(0.0),
            right: 0.0,
            bottom: 0.0,
        })
        .into()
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
