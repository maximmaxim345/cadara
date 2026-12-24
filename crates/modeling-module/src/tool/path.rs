//! The inputs of the 3D path dialog: adding, removing and measuring its points.

use super::StepTool;
use crate::expression::{Expression, Parameter};
use crate::number::{Input, Number};
use crate::operation::path::{Path3d, Path3dChange, PathBase, PathPoint, PointAt, PointValue};
use crate::operation::point::PointRef;
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::ModelingTransaction;
use uuid::Uuid;

/// How far in mm a new point lies from the last one.
const NEW_LEG: f64 = 20.0;

/// The fewest points a path has, which removing keeps.
pub const FEWEST_POINTS: usize = 2;

/// A path of one leg up from the part's origin, between new points with these ids.
#[must_use]
pub fn new_path([first, second]: [Uuid; 2]) -> Path3d {
    let point = |id, offset| PathPoint {
        id,
        from: PathBase::Previous,
        offset,
        radius: None,
    };
    Path3d {
        points: vec![point(first, [0.0; 3]), point(second, [0.0, 0.0, NEW_LEG])],
        ..Path3d::default()
    }
}

/// A path through picked points between new points with their ids, one alone with a leg up from it.
#[must_use]
pub fn path_through(picked: Vec<(Uuid, PointRef)>, end: Uuid) -> Path3d {
    let mut points: Vec<PathPoint> = picked
        .into_iter()
        .map(|(id, point)| PathPoint {
            id,
            from: PathBase::Point(point),
            offset: [0.0; 3],
            radius: None,
        })
        .collect();
    if points.len() < FEWEST_POINTS {
        points.push(PathPoint {
            id: end,
            from: PathBase::Previous,
            offset: [0.0, 0.0, NEW_LEG],
            radius: None,
        });
    }
    Path3d {
        points,
        ..Path3d::default()
    }
}

/// The drafted path being edited, with the expressions of its points.
struct Edit<'a> {
    step: Uuid,
    /// The points as stored, whose numbers typed as expressions may be out of date.
    points: Vec<PathPoint>,
    stored: &'a [PathPoint],
    /// The path with the values its expressions have now.
    now: Path3d,
    held: &'a [(Input, Expression)],
    parameters: Vec<Parameter>,
    /// The expressions to write, `None` for a plain number.
    typed: Vec<(Input, Option<Expression>)>,
}

/// A path point as a drag took hold of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldPoint {
    /// The point with the values its expressions had.
    point: PathPoint,
    /// The expressions of its distances along X, Y and Z.
    typed: [Option<Expression>; 3],
}

impl HeldPoint {
    #[must_use]
    pub const fn id(&self) -> Uuid {
        self.point.id
    }
}

const fn input(point: Uuid, value: PointValue) -> Input {
    Input::Number(Number::PathPoint { point, value })
}

impl Edit<'_> {
    fn expression(&self, point: Uuid, value: PointValue) -> Option<Expression> {
        let input = input(point, value);
        self.held
            .iter()
            .find(|(held, _)| *held == input)
            .map(|(_, expression)| expression.clone())
    }

    /// Types `value` of `point` as `expression`, or as a plain number.
    fn write(&mut self, point: Uuid, value: PointValue, expression: Option<Expression>) {
        if self.expression(point, value) != expression {
            self.typed.push((input(point, value), expression));
        }
    }

    /// The changes that make the draft hold the edited points.
    fn done(self) -> Vec<ModelingTransaction> {
        if self.points == self.stored && self.typed.is_empty() {
            return vec![];
        }
        let step_id = self.step;
        let points = ModelingChange::Path(Path3dChange::SetPoints(self.points));
        std::iter::once(ModelingTransaction::Edit {
            step_id,
            change: points,
        })
        .chain(self.typed.into_iter().map(|(input, expression)| {
            ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                settled: None,
            }
        }))
        .collect()
    }
}

impl<'a> StepTool<'a> {
    fn path_edit(&self, outer: &[Parameter]) -> Option<Edit<'a>> {
        let item = &self.draft()?.item;
        let ModelingOperation::Path(path) = &item.operation else {
            return None;
        };
        let ModelingOperation::Path(now) = self.resolved(outer)? else {
            return None;
        };
        Some(Edit {
            step: item.id,
            points: path.points.clone(),
            stored: &path.points,
            now,
            held: &item.expressions,
            parameters: self.persistent.parameters().scoped(outer).into_owned(),
            typed: Vec::new(),
        })
    }

    /// The draft edits that put a point with the id `new` after the point `after`: halfway to the
    /// next point, which is the first one after the last of a closed path, and after the last one
    /// of an open path 20 mm on in the direction of the last leg.
    #[must_use]
    pub fn add_path_point(
        &self,
        after: Uuid,
        new: Uuid,
        picked: PointAt<'_>,
        outer: &[Parameter],
    ) -> Vec<ModelingTransaction> {
        let Some(mut edit) = self.path_edit(outer) else {
            return vec![];
        };
        let Some(index) = edit.now.index(after) else {
            return vec![];
        };
        let at = edit.now.positions(picked);
        let mut offset = [0.0, 0.0, NEW_LEG];
        if let Some(next) = edit.now.points.get(index + 1).cloned() {
            offset = std::array::from_fn(|i| (at[index + 1][i] - at[index][i]) / 2.0);
            if next.from == PathBase::Previous {
                edit.points[index + 1].offset = offset;
                for value in PointValue::OFFSETS {
                    if let Some(half) = edit.expression(next.id, value).map(|e| e.halved()) {
                        edit.write(new, value, Some(half.clone()));
                        edit.write(next.id, value, Some(half));
                    }
                }
            }
        } else if edit.now.closed {
            offset = std::array::from_fn(|i| (at[0][i] - at[index][i]) / 2.0);
        } else if index > 0 {
            let leg: [f64; 3] = std::array::from_fn(|i| at[index][i] - at[index - 1][i]);
            let length = leg.iter().map(|v| v * v).sum::<f64>().sqrt();
            if length > 1e-6 {
                // Rounded to what the fields show.
                offset = leg.map(|v| (v / length * NEW_LEG * 100.0).round() / 100.0);
            }
        }
        edit.points.insert(
            index + 1,
            PathPoint {
                id: new,
                from: PathBase::Previous,
                offset,
                radius: None,
            },
        );
        edit.done()
    }

    /// The draft edits that take `point` out of the path. The points after it stay where they
    /// are: the next one is measured from what `point` was, adding its distances.
    #[must_use]
    pub fn remove_path_point(&self, point: Uuid, outer: &[Parameter]) -> Vec<ModelingTransaction> {
        let Some(mut edit) = self.path_edit(outer) else {
            return vec![];
        };
        let Some(index) = edit.now.index(point) else {
            return vec![];
        };
        if edit.points.len() <= FEWEST_POINTS {
            return vec![];
        }
        let gone = edit.now.points[index].clone();
        edit.points.remove(index);
        if let Some(next) = edit.now.points.get(index + 1).cloned() {
            if next.from == PathBase::Previous {
                for (i, value) in PointValue::OFFSETS.into_iter().enumerate() {
                    let sum = gone.offset[i] + next.offset[i];
                    let expression = match (
                        edit.expression(point, value),
                        edit.expression(next.id, value),
                    ) {
                        (None, None) => None,
                        (Some(a), Some(b)) => a.plus(&b, &edit.parameters),
                        (Some(a), None) => Some(a.plus_mm(next.offset[i])),
                        (None, Some(b)) => Some(b.plus_mm(gone.offset[i])),
                    };
                    edit.points[index].offset[i] = sum;
                    edit.write(next.id, value, expression);
                }
                edit.points[index].from = gone.from;
            }
        }
        for value in [
            PointValue::X,
            PointValue::Y,
            PointValue::Z,
            PointValue::Radius,
        ] {
            edit.write(point, value, None);
        }
        edit.done()
    }

    /// The draft edits that measure `point` from `base`, which moves it onto a picked point and
    /// else leaves it where it is. A distance that stays the same keeps its expression, the
    /// others become plain numbers. A point picked in place of one that is gone keeps them all.
    #[must_use]
    pub fn measure_path_point(
        &self,
        point: Uuid,
        base: PathBase,
        picked: PointAt<'_>,
        outer: &[Parameter],
    ) -> Vec<ModelingTransaction> {
        let Some(mut edit) = self.path_edit(outer) else {
            return vec![];
        };
        let Some(index) = edit.now.index(point) else {
            return vec![];
        };
        let held = &edit.now.points[index];
        if held.from == base && (base.picked().is_none() || held.offset.iter().all(|mm| *mm == 0.0))
        {
            return vec![];
        }
        let lost = |held: &PathBase| held.picked().is_some_and(|held| picked(held).is_none());
        if base.picked().is_some() && lost(&held.from) {
            edit.points[index].from = base;
            return edit.done();
        }
        let at = edit.now.positions(picked);
        let from = match &base {
            PathBase::Previous if index > 0 => at[index - 1],
            PathBase::Previous | PathBase::Origin => [0.0; 3],
            PathBase::Point(_) => at[index],
        };
        edit.points[index].from = base;
        for (i, value) in PointValue::OFFSETS.into_iter().enumerate() {
            let offset = at[index][i] - from[i];
            if (offset - edit.now.points[index].offset[i]).abs() > 1e-9 {
                edit.points[index].offset[i] = offset;
                edit.write(point, value, None);
            }
        }
        edit.done()
    }

    /// `point` as a drag starting now takes hold of it.
    #[must_use]
    pub fn hold_path_point(&self, point: Uuid, outer: &[Parameter]) -> Option<HeldPoint> {
        let edit = self.path_edit(outer)?;
        Some(HeldPoint {
            point: edit.now.point(point)?.clone(),
            typed: PointValue::OFFSETS.map(|value| edit.expression(point, value)),
        })
    }

    /// The draft edits that put a dragged point `offset` from the base it was `held` with, or
    /// onto a picked point. A distance the drag left alone keeps its expression, the others
    /// become plain numbers.
    #[must_use]
    pub fn drag_path_point(
        &self,
        held: &HeldPoint,
        offset: [f64; 3],
        onto: Option<PointRef>,
        outer: &[Parameter],
    ) -> Vec<ModelingTransaction> {
        let Some(mut edit) = self.path_edit(outer) else {
            return vec![];
        };
        let id = held.id();
        let Some(index) = edit.now.index(id) else {
            return vec![];
        };
        let (from, offset) = onto.map_or_else(
            || (held.point.from.clone(), offset),
            |point| (PathBase::Point(point), [0.0; 3]),
        );
        let same_base = from == held.point.from;
        edit.points[index].from = from;
        for (i, value) in PointValue::OFFSETS.into_iter().enumerate() {
            let left_alone = same_base && (offset[i] - held.point.offset[i]).abs() < 1e-9;
            let typed = held.typed[i].clone().filter(|_| left_alone);
            // The stored number of an expression may be out of date, which is no change.
            if typed.is_none() || edit.expression(id, value) != typed {
                edit.points[index].offset[i] = offset[i];
            }
            edit.write(id, value, typed);
        }
        edit.done()
    }

    /// The draft edits that give the bend at `point` its own radius, starting at the path's, or
    /// take it away.
    #[must_use]
    pub fn own_path_radius(
        &self,
        point: Uuid,
        own: bool,
        outer: &[Parameter],
    ) -> Vec<ModelingTransaction> {
        let Some(mut edit) = self.path_edit(outer) else {
            return vec![];
        };
        let Some(index) = edit.now.index(point) else {
            return vec![];
        };
        if edit.points[index].radius.is_some() == own {
            return vec![];
        }
        edit.points[index].radius = own.then_some(edit.now.radius);
        edit.write(point, PointValue::Radius, None);
        edit.done()
    }
}
