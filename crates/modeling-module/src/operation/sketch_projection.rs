//! Projected edges as curves the patterns and offsets of a sketch copy.

use super::sketch::{oval_start_id, projected_point_ids, projection_points, Sketch, SketchEntity};
use super::sketch_offset::OffsetPlan;
use crate::profile::{entity_geom, runs_along, EntityGeom};
use std::collections::HashSet;
use uuid::Uuid;

/// The points the projections of a sketch resolve to, gathered once to look up many curves.
pub struct ProjectedPoints(HashSet<Uuid>);

impl ProjectedPoints {
    /// Whether curve `id`, now `entity`, is a projected edge.
    pub(crate) fn resolves(&self, id: Uuid, entity: &SketchEntity) -> bool {
        let [own_start, own_end, own_center] = projected_point_ids(id);
        match entity {
            SketchEntity::Projected { .. } => true,
            SketchEntity::Curve(curve) => curve.projected,
            SketchEntity::Spline { .. } | SketchEntity::Text(_) => false,
            SketchEntity::Circle { center, .. }
            | SketchEntity::Arc { center, .. }
            | SketchEntity::Ellipse { center, .. }
            | SketchEntity::EllipticalArc { center, .. } => *center == own_center,
            // An end at a corner projections share lies on the point of one of the others. Drawing never puts a curve on such a point, it adds a point of its own and a constraint.
            SketchEntity::Line { start, end } => {
                (*start == own_start || self.0.contains(start))
                    && (*end == own_end || self.0.contains(end))
            }
        }
    }

    /// `entity` on the points the copies of curve `id` derive their ids from: the own ones of a projection, so they stay whichever projection puts a shared corner there, and its points for a drawn curve.
    pub(crate) fn copy_points(&self, id: Uuid, entity: SketchEntity) -> SketchEntity {
        if !self.resolves(id, &entity) {
            return entity;
        }
        let [start, end, _] = projected_point_ids(id);
        match entity {
            SketchEntity::Line { .. } => SketchEntity::Line { start, end },
            SketchEntity::Arc { center, .. } => SketchEntity::Arc { center, start, end },
            SketchEntity::EllipticalArc {
                center,
                major,
                minor,
                ..
            } => SketchEntity::EllipticalArc {
                center,
                major,
                minor,
                start,
                end,
            },
            SketchEntity::Curve(mut curve) => {
                curve.ends = curve.ends.map(|_| [start, end]);
                SketchEntity::Curve(curve)
            }
            other => other,
        }
    }
}

/// A curve of a sketch with its geometry.
struct Curve {
    id: Uuid,
    geom: EntityGeom,
    projected: bool,
    construction: bool,
}

/// The curves of a sketch, gathered once to look up which of them cover its projected edges.
pub struct Coverings<'a> {
    sketch: &'a Sketch,
    curves: Vec<Curve>,
}

impl Coverings<'_> {
    /// Whether curve `id` is a projected edge.
    pub(crate) fn is_projection(&self, id: Uuid) -> bool {
        self.curves.iter().any(|c| c.id == id && c.projected)
    }

    /// The curve that takes the picks of projected edge `id`: a drawn one along all of it, else the first projection of the same curve when that is another.
    #[must_use]
    pub fn of(&self, id: Uuid) -> Option<Uuid> {
        let at = self.curves.iter().position(|c| c.id == id)?;
        let edge = &self.curves[at];
        if !edge.projected {
            return None;
        }
        let mut first = None;
        for (i, over) in self.curves.iter().enumerate() {
            if i == at || over.construction || !runs_along(&over.geom, &edge.geom) {
                continue;
            }
            if !over.projected {
                if self.sketch.pattern_copy(over.id).is_none() {
                    return Some(over.id);
                }
            } else if first.is_none() && i < at && runs_along(&edge.geom, &over.geom) {
                first = Some(over.id);
            }
        }
        first
    }
}

impl Sketch {
    /// The points a projection of this sketch resolves to.
    pub(crate) fn projected_points(&self) -> ProjectedPoints {
        let puts_own = |(id, entity): &&(Uuid, SketchEntity)| {
            let [own_start, own_end, own_center] = projected_point_ids(*id);
            match entity {
                SketchEntity::Projected { .. } => true,
                SketchEntity::Curve(curve) => curve.projected,
                SketchEntity::Spline { .. } | SketchEntity::Text(_) => false,
                SketchEntity::Circle { center, .. }
                | SketchEntity::Arc { center, .. }
                | SketchEntity::Ellipse { center, .. }
                | SketchEntity::EllipticalArc { center, .. } => *center == own_center,
                SketchEntity::Line { start, end } => *start == own_start || *end == own_end,
            }
        };
        ProjectedPoints(
            self.entities
                .iter()
                .filter(puts_own)
                .flat_map(|(id, _)| projection_points(*id))
                .collect(),
        )
    }

    /// The points that only place projected ellipses and their copies: where one starts and the end of its long axis, which swaps with the other end as the model turns.
    pub(super) fn unoffered_points(&self) -> HashSet<Uuid> {
        let mut out = HashSet::new();
        for (id, entity) in &self.entities {
            let Some(oval) = entity.oval() else {
                continue;
            };
            out.insert(oval_start_id(oval.major));
            let source = self.pattern_copy(*id).map_or(*id, |copy| copy.source);
            let center = self.entity(source).and_then(|source| source.center());
            if center == Some(projected_point_ids(source)[2]) {
                out.insert(oval.major);
            }
        }
        out
    }

    /// Whether `id` is a projected edge or vertex, also in a walked sketch, which holds a projected edge as the curve it resolved to.
    #[must_use]
    pub fn is_projection(&self, id: Uuid) -> bool {
        self.entities
            .iter()
            .find(|(i, _)| *i == id)
            .is_some_and(|(_, entity)| self.projected_points().resolves(id, entity))
    }

    /// Whether `id` is a projected edge the walk has yet to resolve, or a point of one.
    pub(crate) fn awaits_projection(&self, id: Uuid) -> bool {
        self.entities.iter().any(|(e, entity)| {
            matches!(entity, SketchEntity::Projected { .. })
                && (*e == id || projection_points(*e).contains(&id))
        })
    }

    /// How the offsets of projected edges join their copies.
    pub(crate) fn projected_offset_plans(&self) -> Vec<OffsetPlan> {
        if self.patterns.is_empty() {
            return Vec::new();
        }
        let points = self.projected_points();
        let projected: HashSet<Uuid> = self
            .entities
            .iter()
            .filter(|(id, entity)| points.resolves(*id, entity))
            .map(|(id, _)| *id)
            .collect();
        self.patterns
            .iter()
            .filter(|(_, pattern)| pattern.sources.iter().any(|s| projected.contains(s)))
            .filter_map(|(_, pattern)| pattern.offset_plan(self))
            .collect()
    }

    /// The curves of this sketch as `Coverings::of` compares them.
    #[must_use]
    pub fn coverings(&self) -> Coverings<'_> {
        let projected = self.projected_points();
        let curves = self
            .entities
            .iter()
            .filter_map(|(id, entity)| {
                Some(Curve {
                    id: *id,
                    geom: entity_geom(self, entity)?,
                    projected: projected.resolves(*id, entity),
                    construction: self.construction.contains(id),
                })
            })
            .collect();
        Coverings {
            sketch: self,
            curves,
        }
    }

    /// Places polygons and pattern copies once the projections have their points.
    pub(crate) fn place_on_projections(&mut self) {
        let patterns: Vec<Uuid> = self.patterns.iter().map(|(id, _)| *id).collect();
        let waiting = self
            .polygons
            .iter()
            .any(|(_, polygon)| self.point_position(polygon.center).is_none());
        self.place_polygons();
        self.place_copies(&patterns);
        // A polygon centered on a copy of a projected edge gets its center only now.
        if waiting {
            self.place_polygons();
            self.place_copies(&patterns);
        }
    }
}
