//! What the commands on a sketch may write. All of it stays in that sketch.
use super::{id, part::new_step, Allowed, CurveKind, Field, Item, StepKind, Target, Value};
use design_commands::sketch_edit::{Edit, Relation};
use modeling_module::{
    operation::{
        sketch::{Sketch, SketchConstraint},
        sketch_polygon::{polygon_part, PolygonPart},
        ModelingOperation as Feature,
    },
    persistent_data::PersistentData,
};
use uuid::Uuid;

mod modify;

/// The declarations for one sketch.
struct Scope<'a> {
    step: Uuid,
    sketch: &'a Sketch,
    seed: Uuid,
}

impl Scope<'_> {
    const fn create(&self, item: Item, target: Target) -> Allowed {
        Allowed::create(item, target).within(self.step)
    }

    const fn edit(&self, item: Item, field: Field, target: Target) -> Allowed {
        Allowed::edit(item, field, target).within(self.step)
    }

    const fn remove(&self, item: Item, target: Target) -> Allowed {
        Allowed::remove(item, target).within(self.step)
    }

    /// The plane of the sketch belongs to its step.
    const fn step(&self, field: Field) -> Allowed {
        Allowed::edit(Item::Step, field, Target::Id(self.step))
    }

    /// Solving the changed sketch moves what is there.
    fn solved(&self) -> Vec<Allowed> {
        vec![
            self.edit(Item::Point, Field::Position, Target::Any),
            self.edit(Item::Curve, Field::Radius, Target::Any),
            self.edit(Item::Pattern, Field::Shape, Target::Any),
            self.edit(Item::Constraint, Field::DimensionValue, Target::Any),
            self.step(Field::Copies),
        ]
    }

    /// Older sketches can hold curves without their points. A solve drops
    /// them, but the commands that check their new geometry against the whole
    /// sketch may not.
    fn cleaned(&self) -> Vec<Allowed> {
        let mut allowed = self.solved();
        let loose = self.sketch.missing_a_point();
        if !loose.is_empty() {
            let loose = Target::OneOf(loose.into_iter().collect());
            allowed.push(self.remove(Item::Curve, loose));
        }
        allowed
    }

    /// The plane the sketch lies on, or how far from it.
    fn placed(&self, field: Field) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.push(self.step(field).once());
        allowed
    }

    fn point(&self, target: Target, fixed: bool) -> Allowed {
        self.create(Item::Point, target).value(Value::Flag(fixed))
    }

    fn curve(&self, target: Target, kind: CurveKind) -> Allowed {
        self.create(Item::Curve, target).value(Value::Curve(kind))
    }

    /// One new curve between points that are there.
    fn new_curve(&self, kind: CurveKind) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.push(self.curve(Target::Id(self.seed), kind).once());
        allowed
    }

    /// The relations of a new shape, some of them made as automatic ones, and
    /// the formulas of its dimensions.
    fn relations(&self, count: usize) -> Vec<Allowed> {
        vec![
            self.create(Item::Constraint, Target::Derived).most(count),
            self.edit(Item::Constraint, Field::Automatic, Target::Added)
                .value(Value::Flag(true))
                .most(count),
            self.edit(Item::Constraint, Field::Formula, Target::Added)
                .value(Value::Flag(true))
                .most(count),
        ]
    }

    fn rectangle(&self) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.extend([
            self.point(Target::Id(self.seed), false).once(),
            self.point(Target::Derived, false).most(4),
            // Four sides, and both diagonals around a center.
            self.curve(Target::Derived, CurveKind::Line).most(6),
            self.edit(Item::Curve, Field::Construction, Target::Added)
                .value(Value::Flag(true))
                .most(2),
        ]);
        allowed.extend(self.relations(16));
        allowed
    }

    fn round_profile(&self) -> Vec<Allowed> {
        let mut allowed = self.solved();
        allowed.extend([
            self.point(Target::Id(self.seed), false).once(),
            self.curve(Target::Derived, CurveKind::Circle).once(),
        ]);
        allowed.extend(self.relations(3));
        allowed
    }

    fn regular_polygon(&self) -> Vec<Allowed> {
        let mut allowed = self.solved();
        let part = |part| Target::Id(polygon_part(self.seed, part));
        allowed.extend([
            self.point(part(PolygonPart::Center), false).once(),
            self.point(part(PolygonPart::Corner(0)), false).once(),
            self.create(Item::Polygon, Target::Id(self.seed)).once(),
        ]);
        allowed.extend(self.relations(4));
        allowed
    }

    fn slot(&self) -> Vec<Allowed> {
        let mut allowed = self.solved();
        allowed.extend([
            self.point(Target::Id(self.seed), false).once(),
            self.point(Target::Derived, false).most(5),
            self.curve(Target::Derived, CurveKind::Line).most(2),
            self.curve(Target::Derived, CurveKind::Arc).most(2),
        ]);
        allowed.extend(self.relations(10));
        allowed
    }

    fn set_coordinate(&self, constraint: Uuid) -> Vec<Allowed> {
        let own = |field| self.edit(Item::Constraint, field, Target::Id(constraint));
        let mut allowed = self.solved();
        allowed.extend([
            own(Field::Shape).once(),
            own(Field::Automatic).once(),
            own(Field::Formula).once(),
        ]);
        allowed
    }

    /// Typing a value makes a reference dimension drive the sketch.
    fn dimension(&self, constraint: Uuid, formula: bool) -> Vec<Allowed> {
        let own = |field| self.edit(Item::Constraint, field, Target::Id(constraint));
        let mut allowed = self.cleaned();
        allowed.extend([
            own(Field::Driven).value(Value::Flag(false)).once(),
            own(Field::Formula).value(Value::Flag(formula)).once(),
        ]);
        allowed
    }

    fn release_fix(&self, geometry: Uuid) -> Vec<Allowed> {
        let fixes = self.sketch.constraints.iter().filter_map(|(id, c)| {
            matches!(c, SketchConstraint::Fix { geometry: held } if *held == geometry)
                .then_some(*id)
        });
        let mut allowed = self.solved();
        allowed.extend([
            self.edit(Item::Point, Field::Fixed, Target::Id(geometry))
                .value(Value::Flag(false))
                .once(),
            self.remove(Item::Constraint, Target::OneOf(fixes.collect()))
                .once(),
        ]);
        allowed
    }

    /// The first length of a sketch without a size scales everything in it.
    fn constrain(&self, relation: &Relation) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.extend([
            self.create(Item::Constraint, Target::Id(self.seed)).once(),
            // What the user confirms by repeating it is no longer automatic.
            self.edit(Item::Constraint, Field::Automatic, Target::Any)
                .value(Value::Flag(false)),
        ]);
        if scales(relation) {
            allowed.extend([
                self.edit(Item::Curve, Field::SplineArms, Target::Any),
                self.edit(Item::Curve, Field::TextHeight, Target::Any),
                self.edit(Item::Constraint, Field::Label, Target::Any),
            ]);
        }
        allowed
    }

    fn remove_constraint(&self, constraint: Uuid) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        // A point fixed in place shows as a Fix under the ID of the point.
        if self.sketch.is_anchored(constraint) {
            let point = self.edit(Item::Point, Field::Fixed, Target::Id(constraint));
            allowed.push(point.value(Value::Flag(false)).once());
        } else {
            allowed.push(self.remove(Item::Constraint, Target::Id(constraint)).once());
        }
        allowed
    }

    /// A line snapped to a removed copy can go with it. Only a pattern that had
    /// its references before the command and has lost one since can go along.
    fn lost_pattern(&self) -> Allowed {
        let held =
            self.sketch.patterns.iter().filter_map(|(id, pattern)| {
                pattern.kind.has_references(self.sketch).then_some(*id)
            });
        self.remove(Item::Pattern, Target::OneOf(held.collect()))
            .value(Value::MissingReference)
    }

    /// Splitting a curve gives its pieces new points and hands on what held
    /// the whole curve.
    fn trim(&self) -> Vec<Allowed> {
        let edit = |item, field| self.edit(item, field, Target::Any);
        let mut allowed = self.cleaned();
        allowed.extend([
            self.point(Target::Derived, false),
            self.create(Item::Curve, Target::Derived),
            self.create(Item::Constraint, Target::Derived),
            edit(Item::Curve, Field::Shape),
            edit(Item::Curve, Field::CircleOrigin),
            edit(Item::Curve, Field::SplineArms),
            edit(Item::Curve, Field::Construction),
            edit(Item::Constraint, Field::Shape),
            edit(Item::Constraint, Field::Automatic),
            edit(Item::Constraint, Field::Formula).value(Value::Flag(true)),
            self.remove(Item::Point, Target::Any),
            self.remove(Item::Curve, Target::Any),
            self.remove(Item::Constraint, Target::Any),
            self.remove(Item::Polygon, Target::Any),
            self.lost_pattern(),
        ]);
        allowed
    }

    /// A line or an arc moves its end. A spline gets one more fit point, with
    /// an arm that keeps its course.
    fn extend(&self, curve: Uuid) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.extend([
            self.point(Target::Derived, false).most(2),
            self.edit(Item::Curve, Field::SplinePoints, Target::Id(curve))
                .once(),
            self.edit(Item::Curve, Field::SplineArms, Target::Id(curve)),
            self.remove(Item::Constraint, Target::Any),
        ]);
        allowed
    }
}

const fn scales(relation: &Relation) -> bool {
    match relation {
        Relation::Distance { .. }
        | Relation::Radius { .. }
        | Relation::PointLineDistance { .. }
        | Relation::Angle { .. } => true,
        Relation::Horizontal { .. }
        | Relation::Vertical { .. }
        | Relation::HorizontalPoints { .. }
        | Relation::VerticalPoints { .. }
        | Relation::Coincident { .. }
        | Relation::Parallel { .. }
        | Relation::Perpendicular { .. }
        | Relation::EqualLength { .. }
        | Relation::EqualDistance { .. }
        | Relation::EqualRadius { .. }
        | Relation::Concentric { .. }
        | Relation::Collinear { .. }
        | Relation::Tangent { .. }
        | Relation::Symmetric { .. }
        | Relation::MidpointBetween { .. }
        | Relation::Midpoint { .. }
        | Relation::PointOnEntity { .. }
        | Relation::Fix { .. } => false,
    }
}

pub(super) fn effects(part: &PersistentData, edit: &Edit, seed: Uuid) -> Option<Vec<Allowed>> {
    let scope = |target| {
        let step = id(target)?;
        let found = part.steps().iter().find(|s| s.id == step)?;
        let Feature::Sketch(sketch) = &found.operation else {
            return None;
        };
        Some(Scope { step, sketch, seed })
    };
    // One field of one item beside the solve.
    let field = |sketch, item, field, target, value: Option<Value>| {
        let s = scope(sketch)?;
        let mut allowed = s.cleaned();
        let mut write = s.edit(item, field, Target::Id(id(target)?)).once();
        write.value = value;
        allowed.push(write);
        Some(allowed)
    };
    match edit {
        Edit::Create { name, .. } => Some(new_step(StepKind::Sketch, name, seed)),
        Edit::Point { sketch, fixed, .. } => {
            let s = scope(sketch)?;
            let mut allowed = s.cleaned();
            allowed.push(s.point(Target::Id(seed), *fixed).once());
            Some(allowed)
        }
        Edit::MovePoint { sketch, .. } => Some(scope(sketch)?.solved()),
        Edit::ReleaseFix { sketch, geometry } => Some(scope(sketch)?.release_fix(id(geometry)?)),
        Edit::Rectangle { sketch, .. } => Some(scope(sketch)?.rectangle()),
        Edit::RoundProfile { sketch, .. } => Some(scope(sketch)?.round_profile()),
        Edit::RegularPolygon { sketch, .. } => Some(scope(sketch)?.regular_polygon()),
        Edit::Slot { sketch, .. } => Some(scope(sketch)?.slot()),
        Edit::Spline { sketch, .. } => {
            let s = scope(sketch)?;
            let mut allowed = s.solved();
            allowed.push(s.curve(Target::Id(seed), CurveKind::Spline).once());
            Some(allowed)
        }
        Edit::SetCoordinate {
            sketch, constraint, ..
        } => Some(scope(sketch)?.set_coordinate(id(constraint)?)),
        Edit::Line { sketch, .. } => Some(scope(sketch)?.new_curve(CurveKind::Line)),
        Edit::Circle { sketch, .. } => Some(scope(sketch)?.new_curve(CurveKind::Circle)),
        Edit::Arc { sketch, .. } => Some(scope(sketch)?.new_curve(CurveKind::Arc)),
        Edit::Ellipse { sketch, .. } => Some(scope(sketch)?.new_curve(CurveKind::Ellipse)),
        Edit::Construction {
            sketch,
            entity,
            construction,
        } => {
            let value = Some(Value::Flag(*construction));
            field(sketch, Item::Curve, Field::Construction, entity, value)
        }
        Edit::Dimension {
            sketch, constraint, ..
        } => Some(scope(sketch)?.dimension(id(constraint)?, false)),
        Edit::Expression {
            sketch, constraint, ..
        } => Some(scope(sketch)?.dimension(id(constraint)?, true)),
        Edit::Keep { sketch, constraint } => {
            let value = Some(Value::Flag(false));
            field(
                sketch,
                Item::Constraint,
                Field::Automatic,
                constraint,
                value,
            )
        }
        Edit::RemoveConstraint { sketch, constraint } => {
            Some(scope(sketch)?.remove_constraint(id(constraint)?))
        }
        Edit::Constrain { sketch, relation } => Some(scope(sketch)?.constrain(relation)),
        Edit::PlaceDimension {
            sketch, constraint, ..
        } => field(sketch, Item::Constraint, Field::Label, constraint, None),
        Edit::Plane { sketch, .. } => Some(scope(sketch)?.placed(Field::Plane)),
        Edit::Offset { sketch, .. } => Some(scope(sketch)?.placed(Field::PlaneOffset)),
        Edit::Trim { sketch, .. } => Some(scope(sketch)?.trim()),
        Edit::Extend { sketch, entity, .. } => Some(scope(sketch)?.extend(id(entity)?)),
        Edit::Delete { sketch, .. }
        | Edit::Resize { sketch, .. }
        | Edit::Pattern { sketch, .. }
        | Edit::EditPattern { sketch, .. }
        | Edit::Corner { sketch, .. }
        | Edit::EditCorner { sketch, .. }
        | Edit::ReleaseCorner { sketch, .. }
        | Edit::Transform { sketch, .. }
        | Edit::DrivenDimension { sketch, .. }
        | Edit::Text { sketch, .. }
        | Edit::EditText { sketch, .. }
        | Edit::Project { sketch, .. } => scope(sketch)?.modify(edit),
    }
}
