//! The arms of splines in the edited sketch: which ones show and what lies at the cursor.

use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::operation::sketch_freedom::{SketchFreedom, Slide};
use modeling_module::operation::sketch_spline::back_end;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use uuid::Uuid;

use super::inference::POINT_SNAP_PX;
use super::sketch_mode::{dist2d, spline_chain, Cursor, SketchPick};
use super::state::ModelingViewportState;

/// One of the two ends of the arm at a point of a spline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmEnd {
    pub spline: Uuid,
    /// The place of the arm's point among the points of the spline.
    pub index: usize,
    /// The stored end, `None` while nobody used the arm. It stands for both ends in picks.
    pub handle: Option<Uuid>,
    pub from: Point2D,
    pub at: Point2D,
    /// Whether it points toward the next point of the spline.
    pub ahead: bool,
}

impl ArmEnd {
    /// Whether `other` is the same end of the same arm.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        (self.spline, self.index, self.ahead) == (other.spline, other.index, other.ahead)
    }

    /// The id of this end of a used arm alone. At a free end of the curve both sides are the one the stored end sets.
    #[must_use]
    pub fn own_id(&self, sketch: &Sketch) -> Option<Uuid> {
        let handle = self.handle?;
        let stored = self.ahead || sketch.other_side(handle).is_none();
        Some(if stored { handle } else { back_end(handle) })
    }

    /// The id a pick of this end with `tool` names. A Dimension takes each side of an arm on its own, every other tool the arm as a whole.
    #[must_use]
    pub fn picked_id(&self, sketch: &Sketch, tool: SketchTool) -> Option<Uuid> {
        if tool == SketchTool::Constrain(ConstraintKind::Dimension) {
            self.own_id(sketch)
        } else {
            self.handle
        }
    }
}

/// The arms of the splines `picks` name, by the curve, a point or an arm end, with the points at `overrides`.
///
/// With `alone` only those of the named points show.
#[must_use]
pub fn arms_of(
    sketch: &Sketch,
    picks: &[SketchPick],
    alone: bool,
    overrides: &[(Uuid, Point2D)],
) -> Vec<ArmEnd> {
    ends(sketch, overrides, |id, through, index| {
        let named = |i: usize| {
            let own = through[i];
            picks.iter().any(|pick| {
                matches!(pick, SketchPick::Point(p) if *p == own.point || Some(*p) == own.handle)
            })
        };
        if alone {
            return named(index);
        }
        picks.contains(&SketchPick::Entity(id)) || (0..through.len()).any(named)
    })
}

/// Every arm somebody used, with the points at `overrides`.
#[must_use]
pub fn used_arms(sketch: &Sketch, overrides: &[(Uuid, Point2D)]) -> Vec<ArmEnd> {
    ends(sketch, overrides, |_, through, index| {
        through[index].handle.is_some()
    })
}

fn ends(
    sketch: &Sketch,
    overrides: &[(Uuid, Point2D)],
    shows: impl Fn(Uuid, &[modeling_module::operation::sketch_spline::SplinePoint], usize) -> bool,
) -> Vec<ArmEnd> {
    let mut out = Vec::new();
    for (id, entity) in &sketch.entities {
        let SketchEntity::Spline { through, .. } = entity else {
            continue;
        };
        let places: Vec<usize> = (0..through.len())
            .filter(|i| shows(*id, through, *i))
            .collect();
        // A copy follows its source, which its arms belong to.
        if places.is_empty() || sketch.pattern_copy(*id).is_some() {
            continue;
        }
        let Some(chain) = spline_chain(sketch, entity, overrides) else {
            continue;
        };
        for index in places {
            let own = through[index];
            let (Some((next, previous)), Some(from)) = (
                chain.arms(index),
                super::sketch_mode::point_pos(sketch, own.point, overrides),
            ) else {
                continue;
            };
            out.extend([(next, true), (previous, false)].map(|(at, ahead)| ArmEnd {
                spline: *id,
                index,
                handle: own.handle,
                from,
                at,
                ahead,
            }));
        }
    }
    out
}

/// The arms the edited sketch shows: those of the selection, or every used one while a constraint picks or the free geometry shows.
#[must_use]
pub fn shown_arms(state: &ModelingViewportState, sketch: &Sketch) -> Vec<ArmEnd> {
    let tools = &state.tools;
    let overrides = &tools.drag_preview;
    match tools.last_tool {
        SketchTool::Select if tools.show_free => {
            let mut arms = used_arms(sketch, overrides);
            let small = state.inbox.small_view_cube;
            for end in arms_of(sketch, &tools.sketch_selection, small, overrides) {
                if end.handle.is_none() {
                    arms.push(end);
                }
            }
            arms
        }
        SketchTool::Select if tools.sketch_selection.is_empty() => Vec::new(),
        SketchTool::Select => arms_of(
            sketch,
            &tools.sketch_selection,
            state.inbox.small_view_cube,
            overrides,
        ),
        SketchTool::Constrain(_) => used_arms(sketch, overrides),
        _ => Vec::new(),
    }
}

/// The shown arm ends that are still free and marked on their own, with where they slide.
#[must_use]
pub fn free_ends(
    state: &ModelingViewportState,
    sketch: &Sketch,
    freedom: &SketchFreedom,
) -> Vec<(ArmEnd, Slide)> {
    let grouped = |id: Uuid| freedom.groups.iter().any(|g| g.points.contains(&id));
    let mut ends = shown_arms(state, sketch);
    ends.retain(|_| state.tools.show_free);
    ends.into_iter()
        .filter_map(|end| {
            let id = end.own_id(sketch)?;
            // Both sides at a free end of the curve are one, which its stored end marks.
            let marked = end.ahead || Some(id) != end.handle;
            let (_, slide) = freedom.slides.iter().find(|(i, _)| *i == id)?;
            (marked && !grouped(id)).then_some((end, *slide))
        })
        .collect()
}

/// The shown arm end nearest to `cursor` within its grab zone, unless a point of the sketch lies nearer.
pub(super) fn arm_at(
    state: &ModelingViewportState,
    sketch: &Sketch,
    cursor: Cursor,
    touch: bool,
) -> Option<ArmEnd> {
    let arms = shown_arms(state, sketch);
    if arms.is_empty() {
        return None;
    }
    let px = if touch {
        POINT_SNAP_PX.max(f64::from(state.grab_px(true)))
    } else {
        POINT_SNAP_PX
    };
    let (end, gap) = arms
        .into_iter()
        .map(|end| (end, dist2d(end.at, cursor.pos)))
        .filter(|(_, gap)| *gap * cursor.px_per_world <= px)
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let nearer = sketch
        .drawn_points()
        .any(|(_, p)| dist2d(p.pos, cursor.pos) < gap);
    (!nearer).then_some(end)
}
