//! Fit a native sketch spline through existing points. The automatic
//! tangents follow those points when a dimension changes.
use super::{
    input, problem, reserved, unique, Editor, Entity, Error, Point2D, Sketch, SolvedSketch, Target,
};
use modeling_module::{free_curve::SAME_POINT, operation::sketch_spline::SplinePoint};
use std::collections::{HashMap, HashSet};
use texts::untranslated;
use uuid::Uuid;

fn coincident() -> Error {
    problem(texts::untranslated(
        "Use distinct fit points for a spline. Set closed to join its ends.",
    ))
}

// Match Chain::through at the tolerance boundary. A fused multiply-add or
// hypot can round differently and retain a point the kernel discards.
#[allow(clippy::suboptimal_flops, clippy::imprecise_flops)]
fn same_point(a: Point2D, b: Point2D) -> bool {
    let (x, y) = (a.x - b.x, a.y - b.y);
    (x * x + y * y).sqrt() <= SAME_POINT
}

impl Editor<'_> {
    pub(super) fn spline(&self, through: &[Target], closed: bool) -> Result<Entity, Error> {
        let mut points = Vec::with_capacity(through.len());
        let mut positions = Vec::with_capacity(through.len());
        for target in through {
            let id = self.point(target)?;
            let pos = unique(&self.shown.points, id)?.pos;
            if reserved(id) || self.stored.is_projected_point(id) {
                return Err(input(untranslated("A spline goes through points drawn in this sketch, not through the origin, an axis or a projection.")));
            }
            if positions.iter().any(|other| same_point(pos, *other)) {
                return Err(coincident());
            }
            positions.push(pos);
            points.push(SplinePoint::new(id));
        }
        Ok(Entity::Spline {
            through: points,
            closed,
        })
    }
}

pub fn has_spline(sketch: &Sketch) -> bool {
    sketch
        .entities
        .iter()
        .any(|(_, e)| matches!(e, Entity::Spline { .. }))
}

pub(super) fn check_edit(
    before: &Sketch,
    after: &Sketch,
    solution: &SolvedSketch,
) -> Result<(), Error> {
    check_positions(before, after, &solution.positions)
}

// A usable Chain can still have dropped a fit point, even turning a closed
// spline into an open one. Compare the same pair on the same curve so an old
// contact in a desktop sketch does not prevent an unrelated edit or a repair.
pub(super) fn check_positions(
    before: &Sketch,
    after: &Sketch,
    solved: &[(Uuid, Point2D)],
) -> Result<(), Error> {
    let mut previous: Option<HashSet<_>> = None;
    for pair in contacts(after, solved, true) {
        let prior = previous.get_or_insert_with(|| contacts(before, &[], true).collect());
        if !prior.contains(&pair) {
            return Err(coincident());
        }
    }
    Ok(())
}

pub(super) fn collapsed(sketch: &Sketch) -> impl Iterator<Item = (Uuid, [Uuid; 2])> + '_ {
    contacts(sketch, &[], false)
}

// Index only referenced fit points once per sketch. A solved position takes
// precedence over the starting guess. A missing point is a separate build
// error, never a coincidence with another unresolved point.
fn contacts<'a>(
    sketch: &'a Sketch,
    solved: &[(Uuid, Point2D)],
    editing: bool,
) -> impl Iterator<Item = (Uuid, [Uuid; 2])> + 'a {
    let splines = sketch
        .entities
        .iter()
        .filter_map(|(id, entity)| match entity {
            Entity::Spline { through, closed } if through.len() >= 2 => {
                Some((*id, through, *closed))
            }
            _ => None,
        });
    let mut positions: HashMap<_, _> = splines
        .clone()
        .flat_map(|(_, through, _)| through.iter().map(|fit| (fit.point, None)))
        .collect();
    if !positions.is_empty() {
        for (id, pos) in sketch
            .points
            .iter()
            .map(|(id, p)| (*id, p.pos))
            .chain(super::axis_ends())
            .chain([(super::ORIGIN, Point2D::default())])
            .chain(solved.iter().copied())
        {
            if let Some(point) = positions.get_mut(&id) {
                *point = Some(pos);
            }
        }
    }
    // A command-sized spline requires all fits to be distinct. For longer
    // desktop splines and whole builds, visit each fit once in kernel order.
    let visits = splines.flat_map(move |(id, through, closed)| {
        let all = editing && through.len() <= 16;
        (1..through.len()).flat_map(move |i| {
            let count = if all { i } else { 1 };
            (0..count).map(move |j| (id, through, closed, i, all.then_some(j)))
        })
    });
    let mut last = 0;
    let mut seam = 0;
    visits.filter_map(move |(id, through, closed, i, other)| {
        let point = |index: usize| through[index].point;
        let pair = |a, b| (id, [point(a), point(b)]);
        let same = |a, b| {
            positions[&point(a)]
                .zip(positions[&point(b)])
                .is_some_and(|(a, b)| same_point(a, b))
        };
        if let Some(j) = other {
            return same(j, i).then(|| pair(j, i));
        }
        if i == 1 {
            last = 0;
            seam = if closed {
                seam_start(through.len(), &same)
            } else {
                through.len()
            };
        }
        if same(last, i) {
            return Some(pair(last, i));
        }
        last = i;
        (i >= seam).then(|| pair(i, 0))
    })
}

// Chain::through repeatedly pops the last retained fit while it meets the
// first. Find that suffix with a linear pass and one index, without saving
// the entire retained chain. The main pass reports each dropped fit once.
fn seam_start(count: usize, same: &impl Fn(usize, usize) -> bool) -> usize {
    let mut last = 0;
    let mut start = 1;
    for i in 1..count {
        if !same(last, i) {
            last = i;
            if !same(0, i) {
                start = i + 1;
            }
        }
    }
    start
}
