//! What the commands that delete, copy, move and round what a sketch holds may write.
//!
//! They reach items the command does not name, such as the end points of a deleted line. The
//! sketch says which those can be, so they are listed here instead of allowing any.
use super::{id, Allowed, CurveKind, Field, Item, Scope, Target, Value};
use crate::sketch_edit::{numbers, text};
use design_commands::{
    sketch_edit::{Corner, Edit, Layout, Target as Named},
    Selection, SelectionKind,
};
use modeling_module::operation::{
    sketch::{projection_points, SketchEntity},
    sketch_fillet::{CornerShape, FilletCorner},
    sketch_pattern::{copy_id, PatternCopy},
    sketch_polygon::{polygon_part, PolygonPart},
    sketch_transform::bridge_id,
};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The IDs a list of resolved targets names.
fn ids(targets: &[Named]) -> Option<BTreeSet<Uuid>> {
    targets.iter().map(super::id).collect()
}

fn keys<T>(items: &[(Uuid, T)]) -> impl Iterator<Item = Uuid> + '_ {
    items.iter().map(|(id, _)| *id)
}

const fn fits(shape: CornerShape) -> CurveKind {
    match shape {
        CornerShape::Fillet => CurveKind::Arc,
        CornerShape::Chamfer(_) => CurveKind::Line,
    }
}

impl Scope<'_> {
    /// Polygons around a point that a pattern makes, for the copies that `lost` says are gone,
    /// which take them along.
    fn on_copies(&self, lost: impl Fn(&PatternCopy) -> bool) -> BTreeSet<Uuid> {
        let polygons = self.sketch.polygons.iter();
        polygons
            .filter(|(_, polygon)| {
                self.sketch
                    .pattern_copy(polygon.center)
                    .is_some_and(|c| lost(&c))
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// What a command on geometry that is there may write.
    pub(super) fn modify(&self, edit: &Edit) -> Option<Vec<Allowed>> {
        match edit {
            Edit::Delete { geometry, .. } => self.delete(geometry),
            // The solve covers the radius.
            Edit::Resize { .. } => Some(self.cleaned()),
            Edit::Pattern { .. } => Some(self.pattern()),
            Edit::EditPattern {
                pattern,
                curves,
                layout,
                ..
            } => Some(self.edit_pattern(id(pattern)?, curves.is_some(), layout.as_ref())),
            Edit::Corner { corners, shape, .. } => self.corner(corners, shape),
            Edit::EditCorner {
                fillet, corners, ..
            } => self.edit_corner(id(fillet)?, corners.as_deref()),
            Edit::ReleaseCorner { fillet, .. } => Some(self.release_corner(id(fillet)?)),
            Edit::Transform {
                geometry,
                copy: true,
                ..
            } => self.copy(geometry),
            Edit::Transform {
                geometry, scale, ..
            } => self.relocate(geometry, (scale - 1.).abs() > 0.),
            Edit::DrivenDimension { .. } => Some(self.driven()),
            Edit::Text { .. } => Some(self.new_curve(CurveKind::Text)),
            Edit::EditText { .. } => self.edit_text(edit),
            Edit::Project { picks, .. } => Some(self.project(picks)),
            _ => None,
        }
    }

    fn delete(&self, geometry: &[Named]) -> Option<Vec<Allowed>> {
        let sketch = self.sketch;
        let named = ids(geometry)?;
        // The bare line of a text goes with it.
        let lines: BTreeSet<Uuid> = named
            .iter()
            .filter_map(|id| Some(sketch.text(*id)?.on))
            .collect();
        let gone = |(id, entity): &(Uuid, SketchEntity)| {
            named.contains(id)
                || lines.contains(id)
                || entity.points().iter().any(|p| named.contains(p))
        };
        let curves = sketch.entities.iter().filter(|curve| gone(curve));
        let points = curves.clone().flat_map(|(id, entity)| {
            let projected = matches!(entity, SketchEntity::Projected { .. });
            let own = projected.then(|| projection_points(*id));
            entity.points().into_iter().chain(own.into_iter().flatten())
        });
        let fillets = named.iter().filter_map(|id| {
            let owner = sketch.fillet_owning(*id);
            owner.or_else(|| sketch.sharp_fillet(*id)).or(Some(*id))
        });
        let copied: BTreeSet<Uuid> = curves.clone().map(|(id, _)| *id).collect();
        let mut polygons = self.on_copies(|copy| {
            let of = sketch.pattern(copy.pattern);
            named.contains(&copy.pattern)
                || of.is_some_and(|p| {
                    let mut from = p.sources.iter().copied().chain(p.kind.references());
                    from.any(|id| copied.contains(&id) || named.contains(&id))
                })
        });
        polygons.extend(named.iter().filter(|id| sketch.polygon(**id).is_some()));
        let count = polygons.len();
        let some = |ids: BTreeSet<Uuid>| Target::OneOf(ids);
        let mut allowed = self.cleaned();
        allowed.extend([
            self.remove(Item::Curve, some(curves.map(|(id, _)| *id).collect())),
            self.remove(Item::Point, some(points.chain(named.clone()).collect())),
            self.remove(Item::Fillet, some(fillets.collect())),
            self.remove(Item::Polygon, some(polygons)).most(count),
            self.remove(Item::Pattern, some(named)),
            self.lost_pattern(),
        ]);
        Some(allowed)
    }

    /// A reference for each edge, for a face as many as lie around it.
    fn project(&self, picks: &[Selection]) -> Vec<Allowed> {
        let projected = |target| self.curve(target, CurveKind::Projected);
        let mut others = projected(Target::Derived);
        if picks.iter().all(|pick| pick.kind == SelectionKind::Edge) {
            others = others.most(picks.len());
        }
        let mut allowed = self.solved();
        allowed.extend([projected(Target::Id(self.seed)).once(), others]);
        allowed
    }

    fn pattern(&self) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        allowed.push(self.create(Item::Pattern, Target::Id(self.seed)).once());
        allowed
    }

    fn edit_pattern(&self, id: Uuid, curves: bool, layout: Option<&Layout>) -> Vec<Allowed> {
        // The solve covers the pattern. Fewer copies take the polygons around them along.
        let kind = layout.map(numbers);
        let lost = self.on_copies(|copy| {
            let fewer = kind.as_ref().is_some_and(|k| !k.has_instance(copy.index));
            copy.pattern == id && (curves || fewer)
        });
        let count = lost.len();
        let mut allowed = self.cleaned();
        allowed.push(self.remove(Item::Polygon, Target::OneOf(lost)).most(count));
        allowed.push(self.lost_pattern());
        allowed
    }

    /// What rounding or cutting the corners at `sharps` adds.
    fn new_corners(&self, fillet: Uuid, sharps: &BTreeSet<Uuid>, kind: CurveKind) -> Vec<Allowed> {
        let mut points = BTreeSet::new();
        let mut curves = BTreeSet::new();
        let mut relations = BTreeSet::new();
        for sharp in sharps {
            let new = self.sketch.corner_ids(fillet, *sharp);
            points.extend(new.points);
            curves.extend(new.curve);
            relations.extend(new.constraints);
        }
        vec![
            self.point(Target::OneOf(points), false),
            self.curve(Target::OneOf(curves), kind),
            self.create(Item::Constraint, Target::OneOf(relations)),
            self.edit(Item::Curve, Field::Construction, Target::Added)
                .value(Value::Flag(true)),
        ]
    }

    /// The points curves meet at `corners`, which a Coincident can join.
    fn meeting(&self, corners: &[Named]) -> Option<BTreeSet<Uuid>> {
        let named = ids(corners)?.into_iter();
        Some(named.flat_map(|p| self.sketch.coincident_with(p)).collect())
    }

    /// The curves ending at `points`, which a corner there makes shorter.
    fn sides(&self, points: &BTreeSet<Uuid>) -> impl Iterator<Item = Uuid> + '_ {
        let points = points.clone();
        let curves = self.sketch.entities.iter();
        curves
            .filter(move |(_, entity)| entity.points().iter().any(|p| points.contains(p)))
            .map(|(id, _)| *id)
    }

    fn reshaped(&self, curves: BTreeSet<Uuid>) -> [Allowed; 2] {
        let curves = Target::OneOf(curves);
        [
            self.edit(Item::Curve, Field::Shape, curves.clone()),
            self.edit(Item::Curve, Field::CircleOrigin, curves),
        ]
    }

    fn corner(&self, corners: &[Named], shape: &Corner) -> Option<Vec<Allowed>> {
        let sharps = self.meeting(corners)?;
        let kind = match shape {
            Corner::Fillet { .. } => CurveKind::Arc,
            Corner::Chamfer { .. }
            | Corner::ChamferDistances { .. }
            | Corner::ChamferAngle { .. } => CurveKind::Line,
        };
        let mut allowed = self.cleaned();
        allowed.extend(self.new_corners(self.seed, &sharps, kind));
        allowed.extend(self.reshaped(self.sides(&sharps).collect()));
        allowed.push(self.create(Item::Fillet, Target::Id(self.seed)).once());
        Some(allowed)
    }

    /// Corners it keeps change in place, corners it no longer has are sharp again, and what was on
    /// their ends goes back to the curves.
    fn edit_corner(&self, fillet: Uuid, corners: Option<&[Named]>) -> Option<Vec<Allowed>> {
        let sketch = self.sketch;
        let stored = sketch.fillet(fillet)?;
        let held = &stored.corners;
        let mut sharps: BTreeSet<Uuid> = held.iter().map(|corner| corner.sharp).collect();
        let mut sides = BTreeSet::new();
        if let Some(corners) = corners {
            let meeting = self.meeting(corners)?;
            sides.extend(self.sides(&meeting));
            sharps.extend(meeting);
        }
        let sides_of = |c: &FilletCorner| [c.sides[0].curve, c.sides[1].curve, c.curve];
        sides.extend(held.iter().flat_map(sides_of));
        let ends = |c: &FilletCorner| c.sides.map(|side| side.end);
        let ends: BTreeSet<Uuid> = held.iter().flat_map(ends).collect();
        let arcs = held.iter().filter_map(|c| sketch.entity(c.curve)?.center());
        let mut points = ends.clone();
        points.extend(arcs);
        let own: BTreeSet<Uuid> = held.iter().flat_map(|c| c.constraints.clone()).collect();
        let on_ends = sketch.constraints.iter().filter(|(id, relation)| {
            own.contains(id) || relation.refs().iter().any(|r| ends.contains(r))
        });
        let relations = Target::OneOf(on_ends.map(|(id, _)| *id).collect());
        let relation = |field| self.edit(Item::Constraint, field, relations.clone());

        let mut allowed = self.cleaned();
        allowed.extend(self.new_corners(fillet, &sharps, fits(stored.shape)));
        allowed.extend(self.reshaped(sides));
        allowed.extend([
            self.edit(Item::Fillet, Field::Shape, Target::Id(fillet))
                .once(),
            relation(Field::Shape),
            relation(Field::Label),
            relation(Field::Driven).value(Value::Flag(true)),
            relation(Field::Automatic).value(Value::Flag(true)),
            self.remove(Item::Constraint, relations.clone()),
            self.remove(Item::Point, Target::OneOf(points)),
            self.remove(
                Item::Curve,
                Target::OneOf(held.iter().map(|c| c.curve).collect()),
            ),
        ]);
        Some(allowed)
    }

    fn release_corner(&self, fillet: Uuid) -> Vec<Allowed> {
        let mut allowed = self.cleaned();
        let released = self.edit(Item::Fillet, Field::Released, Target::Id(fillet));
        allowed.push(released.once());
        allowed
    }

    /// Curves that leave a point which stays get one of their own there. What stood on the copies a
    /// pattern makes of that point goes over to the copies of the new one, so with patterns it can
    /// be anything in the sketch.
    fn relocate(&self, geometry: &[Named], scales: bool) -> Option<Vec<Allowed>> {
        let sketch = self.sketch;
        let mut named = ids(geometry)?;
        // A text moves with its curve.
        let lines = named.iter().filter_map(|id| Some(sketch.text(*id)?.on));
        let lines: Vec<Uuid> = lines.collect();
        named.extend(lines);
        let centers = named
            .iter()
            .filter(|id| sketch.polygon(**id).is_some())
            .map(|id| polygon_part(*id, PolygonPart::Center));
        let own = keys(&sketch.points)
            .map(|point| copy_id(self.seed, point, 1))
            .chain(centers)
            .collect();
        let bridges: BTreeSet<Uuid> = keys(&sketch.points)
            .map(|point| bridge_id(self.seed, point))
            .collect();
        let reached = if sketch.patterns.is_empty() {
            Target::OneOf(named)
        } else {
            Target::Any
        };
        let relation = |field| self.edit(Item::Constraint, field, Target::Any);
        let mut allowed = self.cleaned();
        allowed.extend([
            self.point(Target::OneOf(own), false),
            self.edit(Item::Curve, Field::Shape, reached.clone()),
            self.edit(Item::Polygon, Field::Shape, reached),
            relation(Field::Shape),
            relation(Field::Automatic).value(Value::Flag(true)),
            // The move breaks some of them.
            self.remove(Item::Constraint, Target::Any),
        ]);
        if !sketch.patterns.is_empty() {
            allowed.extend([
                self.curve(Target::OneOf(bridges.clone()), CurveKind::Line),
                self.remove(Item::Curve, Target::OneOf(bridges)),
                self.edit(Item::Fillet, Field::Shape, Target::Any),
            ]);
        }
        if scales {
            allowed.extend([
                self.edit(Item::Curve, Field::SplineArms, Target::Any),
                self.edit(Item::Curve, Field::TextHeight, Target::Any),
                relation(Field::Label),
            ]);
        }
        Some(allowed)
    }

    /// Everything a copy adds has an ID made from that of its original.
    fn copy(&self, geometry: &[Named]) -> Option<Vec<Allowed>> {
        let sketch = self.sketch;
        let named = ids(geometry)?;
        let copies = |ids: &mut dyn Iterator<Item = Uuid>| -> BTreeSet<Uuid> {
            ids.map(|id| copy_id(self.seed, id, 1)).collect()
        };
        let texts = named.iter().filter_map(|id| Some(sketch.text(*id)?.on));
        let curves = copies(&mut named.iter().copied().chain(texts));
        let polygons = copies(&mut named.iter().copied());
        let mut points = copies(&mut keys(&sketch.points));
        for polygon in &polygons {
            points.extend(
                [PolygonPart::Center, PolygonPart::Corner(0)]
                    .map(|part| polygon_part(*polygon, part)),
            );
        }
        let relations = copies(&mut keys(&sketch.constraints));
        let count = relations.len();
        let relation = |field| {
            self.edit(Item::Constraint, field, Target::Added)
                .most(count)
        };
        // The circle and the sides of a copied construction polygon come with it.
        let drawn = curves.iter().copied().chain(polygons.iter().flat_map(|id| {
            let polygon = named.iter().filter_map(|id| sketch.polygon(*id));
            let sides = polygon.map(|p| p.sides).max().unwrap_or(0);
            (0..sides)
                .map(PolygonPart::Side)
                .chain([PolygonPart::Circle])
                .map(|part| polygon_part(*id, part))
        }));
        let drawn = drawn.collect();
        let mut allowed = self.cleaned();
        allowed.extend([
            self.point(Target::OneOf(points), false),
            self.create(Item::Curve, Target::OneOf(curves)),
            self.create(Item::Polygon, Target::OneOf(polygons)),
            self.create(Item::Constraint, Target::OneOf(relations)),
            self.create(
                Item::Fillet,
                Target::OneOf(copies(&mut keys(&sketch.fillets))),
            ),
            self.edit(Item::Curve, Field::Construction, Target::OneOf(drawn))
                .value(Value::Flag(true)),
            relation(Field::Label),
            relation(Field::Driven).value(Value::Flag(true)),
            relation(Field::Automatic).value(Value::Flag(true)),
            relation(Field::Formula).value(Value::Flag(true)),
        ]);
        Some(allowed)
    }

    fn driven(&self) -> Vec<Allowed> {
        let own = Target::Id(self.seed);
        let mut allowed = self.cleaned();
        allowed.extend([
            self.create(Item::Constraint, own.clone()).once(),
            self.edit(Item::Constraint, Field::Driven, own)
                .value(Value::Flag(true))
                .once(),
        ]);
        allowed
    }

    /// Each field once, with what the command says it becomes.
    fn edit_text(&self, edit: &Edit) -> Option<Vec<Allowed>> {
        let Edit::EditText {
            sketch: _,
            text: target,
            content,
            height_mm,
            font,
            align,
            stands,
            turned,
        } = edit
        else {
            return None;
        };
        let own = Target::Id(super::id(target)?);
        let field = |field| self.edit(Item::Curve, field, own.clone()).once();
        let mut allowed = self.cleaned();
        allowed.extend(
            [
                content
                    .as_ref()
                    .map(|content| field(Field::Text).value(Value::Text(content.clone()))),
                height_mm.map(|_| field(Field::TextHeight)),
                font.map(|name| field(Field::Font).value(Value::Font(text::font(name)))),
                align.map(|side| field(Field::Align).value(Value::Align(text::align(side)))),
                stands.map(|place| field(Field::Stands).value(Value::Stands(text::stands(place)))),
                turned.map(|turned| field(Field::Turned).value(Value::Flag(turned))),
            ]
            .into_iter()
            .flatten(),
        );
        Some(allowed)
    }
}
