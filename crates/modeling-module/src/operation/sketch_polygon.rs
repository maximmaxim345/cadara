//! Regular sketch polygons that own their sides, corners and construction circle.

use super::sketch::{Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint};
use super::sketch_pattern::PatternKind;
use crate::topo::name::{CurveFragmentKey, FragmentStart, RegionKey};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::collections::HashSet;
use std::f64::consts::{PI, TAU};
use uuid::Uuid;

pub const MIN_SIDES: u32 = 3;
pub const MAX_SIDES: u32 = 100;
/// The side count of the first polygon drawn.
pub const DEFAULT_SIDES: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SketchPolygon {
    /// Any point: drawn, the origin, a projected one, or the polygon's own.
    pub center: Uuid,
    pub sides: u32,
    pub fit: PolygonFit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PolygonFit {
    /// The circle runs through the corners.
    Inscribed,
    /// The circle touches the middle of every side.
    Circumscribed,
}

/// A piece of geometry a polygon owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PolygonPart {
    /// Corner 0 is a free point, the others are turned from it.
    Corner(u32),
    /// From corner `k` to corner `k + 1`, counterclockwise.
    Side(u32),
    Circle,
    /// The center point, when the polygon made it.
    Center,
}

const POLYGON_SALT: u128 = 0x8f1b_bcdc_a2c5_4b0e_91d3_6e4f_0b7a_2d95;

const fn part_base(polygon: Uuid) -> u128 {
    polygon.as_u128().rotate_left(32) ^ POLYGON_SALT
}

impl PolygonPart {
    const fn index(self) -> u32 {
        match self {
            Self::Corner(k) => k,
            Self::Side(k) => 0x1_0000 | k,
            Self::Circle => 0x2_0000,
            Self::Center => 0x2_0001,
        }
    }

    const fn from_index(index: u128) -> Option<Self> {
        if index > 0x2_0001 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, reason = "checked up to 0x2_0001")]
        let index = index as u32;
        Some(match index >> 16 {
            0 => Self::Corner(index),
            1 => Self::Side(index & 0xffff),
            _ if index == 0x2_0000 => Self::Circle,
            _ if index == 0x2_0001 => Self::Center,
            _ => return None,
        })
    }
}

/// Id of `part` of polygon `polygon`.
#[must_use]
pub const fn polygon_part(polygon: Uuid, part: PolygonPart) -> Uuid {
    Uuid::from_u128(part_base(polygon) ^ part.index() as u128)
}

/// The id of the polygon whose own center point is `center`.
#[must_use]
pub const fn polygon_with_center(center: Uuid) -> Uuid {
    let base = center.as_u128() ^ PolygonPart::Center.index() as u128;
    Uuid::from_u128((base ^ POLYGON_SALT).rotate_right(32))
}

impl SketchPolygon {
    #[must_use]
    pub fn accepts_sides(sides: f64) -> bool {
        sides.fract() == 0.0 && sides >= f64::from(MIN_SIDES) && sides <= f64::from(MAX_SIDES)
    }

    /// The turn between neighboring corners.
    #[must_use]
    pub fn step(self) -> f64 {
        TAU / f64::from(self.sides.max(1))
    }

    /// The circle's radius for a corner `corner_distance` from the center.
    #[must_use]
    pub fn circle_radius(self, corner_distance: f64) -> f64 {
        match self.fit {
            PolygonFit::Inscribed => corner_distance,
            PolygonFit::Circumscribed => {
                corner_distance * math::cos(PI / f64::from(self.sides.max(1)))
            }
        }
    }

    /// Where corner 0 sits for a click at `at`: the corner itself, or the middle of side 0.
    #[must_use]
    pub fn first_corner(self, center: Point2D, at: Point2D) -> Point2D {
        match self.fit {
            PolygonFit::Inscribed => at,
            PolygonFit::Circumscribed => {
                let half = PI / f64::from(self.sides.max(1));
                let scale = 1.0 / math::cos(half);
                let (dx, dy) = ((at.x - center.x) * scale, (at.y - center.y) * scale);
                let (sin, cos) = math::sin_cos(-half);
                Point2D::new(
                    math::mul_add(dx, cos, -(dy * sin)) + center.x,
                    math::mul_add(dx, sin, dy * cos) + center.y,
                )
            }
        }
    }

    /// Every part the polygon `id` generates, its own center included when it made one.
    #[must_use]
    pub fn parts(self, id: Uuid) -> Vec<(Uuid, PolygonPart)> {
        let own_center = self.center == polygon_part(id, PolygonPart::Center);
        (0..self.sides)
            .map(PolygonPart::Corner)
            .chain((0..self.sides).map(PolygonPart::Side))
            .chain([PolygonPart::Circle])
            .chain(own_center.then_some(PolygonPart::Center))
            .map(|part| (polygon_part(id, part), part))
            .collect()
    }

    /// The side from corner `k`.
    const fn side(id: Uuid, sides: u32, k: u32) -> SketchEntity {
        SketchEntity::Line {
            start: polygon_part(id, PolygonPart::Corner(k)),
            end: polygon_part(id, PolygonPart::Corner((k + 1) % sides)),
        }
    }
}

impl Sketch {
    #[must_use]
    pub fn polygon(&self, id: Uuid) -> Option<&SketchPolygon> {
        self.polygons.iter().find(|(i, _)| *i == id).map(|(_, p)| p)
    }

    /// The polygon that owns `id` and which part it is, `None` for other ids.
    #[must_use]
    pub fn polygon_of(&self, id: Uuid) -> Option<(Uuid, PolygonPart)> {
        self.polygons.iter().find_map(|(polygon_id, polygon)| {
            let part = PolygonPart::from_index(id.as_u128() ^ part_base(*polygon_id))?;
            let generated = match part {
                PolygonPart::Corner(k) | PolygonPart::Side(k) => k < polygon.sides,
                PolygonPart::Circle => true,
                PolygonPart::Center => polygon.center == id,
            };
            generated.then_some((*polygon_id, part))
        })
    }

    /// The sides and the circle of polygon `id`, which a pattern copies together.
    #[must_use]
    pub fn polygon_curves(&self, id: Uuid) -> Vec<Uuid> {
        self.polygon(id).map_or_else(Vec::new, |polygon| {
            (0..polygon.sides)
                .map(|k| polygon_part(id, PolygonPart::Side(k)))
                .chain([polygon_part(id, PolygonPart::Circle)])
                .collect()
        })
    }

    /// The corners after the first of every polygon, which follow corner 0 and never move on their own.
    #[must_use]
    pub fn turned_corners(&self) -> HashSet<Uuid> {
        self.polygons
            .iter()
            .flat_map(|(id, polygon)| {
                (1..polygon.sides).map(|k| polygon_part(*id, PolygonPart::Corner(k)))
            })
            .collect()
    }

    /// Places the corners and circles of every polygon from its center and corner 0, adding missing parts.
    pub(crate) fn place_polygons(&mut self) {
        let polygons: Vec<Uuid> = self.polygons.iter().map(|(id, _)| *id).collect();
        for id in polygons {
            self.place_polygon(id);
        }
    }

    /// Places the corners and the circle of polygon `id` from its center and corner 0, adding missing parts.
    pub(crate) fn place_polygon(&mut self, id: Uuid) {
        let Some(polygon) = self.polygon(id).copied() else {
            return;
        };
        let first = polygon_part(id, PolygonPart::Corner(0));
        let (Some(center), Some(corner)) = (
            self.point_position(polygon.center),
            self.point_position(first),
        ) else {
            return;
        };
        for k in 1..polygon.sides {
            let turned = sketch_solver::transform::rotated(
                (corner.x, corner.y),
                (center.x, center.y),
                f64::from(k) * polygon.step(),
            );
            let pos = Point2D::new(turned.0, turned.1);
            let corner_id = polygon_part(id, PolygonPart::Corner(k));
            match self.points.iter_mut().find(|(i, _)| *i == corner_id) {
                Some((_, stored)) => {
                    stored.pos = pos;
                    stored.fixed = false;
                }
                None => self
                    .points
                    .push((corner_id, SketchPoint { pos, fixed: false })),
            }
        }
        for k in 0..polygon.sides {
            let side_id = polygon_part(id, PolygonPart::Side(k));
            let side = SketchPolygon::side(id, polygon.sides, k);
            match self.entities.iter_mut().find(|(i, _)| *i == side_id) {
                Some((_, stored)) => *stored = side,
                None => self.entities.push((side_id, side)),
            }
        }
        let circle_id = polygon_part(id, PolygonPart::Circle);
        let circle = SketchEntity::Circle {
            center: polygon.center,
            radius: polygon.circle_radius(center.distance(corner)),
        };
        match self.entities.iter_mut().find(|(i, _)| *i == circle_id) {
            Some((_, stored)) => *stored = circle,
            None => self.entities.push((circle_id, circle)),
        }
        if !self.construction.contains(&circle_id) {
            self.construction.push(circle_id);
        }
    }

    /// Deletes polygons whose center or first corner is gone with what they generate, and places the others.
    pub(crate) fn reconcile_polygons(&mut self) {
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.polygons)
            .into_iter()
            .partition(|(id, polygon)| {
                self.has_point(polygon.center)
                    && self.has_point(polygon_part(*id, PolygonPart::Corner(0)))
            });
        self.polygons = kept;
        let dead: HashSet<Uuid> = gone
            .iter()
            .flat_map(|(id, polygon)| polygon.parts(*id))
            .map(|(i, _)| i)
            .collect();
        self.remove_polygon_geometry(&dead);
        self.place_polygons_first();
    }

    /// Adds or replaces polygon `id`, removing the parts a smaller side count no longer generates. A side count outside `MIN_SIDES..=MAX_SIDES` changes nothing.
    pub(crate) fn set_polygon(&mut self, id: Uuid, polygon: SketchPolygon) {
        if !(MIN_SIDES..=MAX_SIDES).contains(&polygon.sides) {
            return;
        }
        let before = self.polygon(id).copied();
        match self.polygons.iter_mut().find(|(i, _)| *i == id) {
            Some((_, stored)) => *stored = polygon,
            None => self.polygons.push((id, polygon)),
        }
        let Some(before) = before else {
            return;
        };
        if before.sides != polygon.sides {
            self.follow_polygon_sides(id, before.sides, polygon.sides);
        }
        let generated: HashSet<Uuid> = polygon.parts(id).into_iter().map(|(i, _)| i).collect();
        let dead: HashSet<Uuid> = before
            .parts(id)
            .into_iter()
            .map(|(i, _)| i)
            .filter(|i| !generated.contains(i))
            .collect();
        self.remove_polygon_geometry(&dead);
    }

    /// Removes `dead` parts and the constraints on them, keeping as plain points those that other geometry ends on.
    fn remove_polygon_geometry(&mut self, dead: &HashSet<Uuid>) {
        if dead.is_empty() {
            return;
        }
        let used: HashSet<Uuid> = self
            .entities
            .iter()
            .filter(|(i, _)| !dead.contains(i) && self.polygon_of(*i).is_none())
            .flat_map(|(_, e)| e.points())
            .collect();
        let dead: HashSet<Uuid> = dead.iter().copied().filter(|i| !used.contains(i)).collect();
        self.constraints
            .retain(|(_, c)| !c.refs().iter().any(|r| dead.contains(r)));
        self.entities.retain(|(i, _)| !dead.contains(i));
        self.points.retain(|(i, _)| !dead.contains(i));
        self.construction.retain(|i| !dead.contains(i));
    }

    /// Deletes polygon `id` and everything it generates.
    pub(crate) fn delete_polygon(&mut self, id: Uuid) {
        let Some(polygon) = self.polygon(id).copied() else {
            return;
        };
        self.polygons.retain(|(i, _)| *i != id);
        let dead: HashSet<Uuid> = polygon.parts(id).into_iter().map(|(i, _)| i).collect();
        self.remove_polygon_geometry(&dead);
    }

    /// Drops polygon `id`, keeping its geometry as plain geometry.
    pub(crate) fn break_polygon(&mut self, id: Uuid) {
        self.polygons.retain(|(i, _)| *i != id);
    }

    /// Changes turning polygon `id` into plain geometry held regular by Equal sides and corners on a circle, like Fusion's polygon.
    #[must_use]
    pub fn take_control_changes(
        &self,
        id: Uuid,
        mut next_id: impl FnMut() -> Uuid,
    ) -> Vec<SketchChange> {
        let Some(polygon) = self.polygon(id).copied() else {
            return Vec::new();
        };
        let side = |k| polygon_part(id, PolygonPart::Side(k));
        let circle = polygon_part(id, PolygonPart::Circle);
        let mut changes = vec![SketchChange::BreakPolygon { id }];
        let through = match polygon.fit {
            PolygonFit::Inscribed => circle,
            PolygonFit::Circumscribed => {
                let outer = next_id();
                let radius = self
                    .point_position(polygon.center)
                    .zip(self.point_position(polygon_part(id, PolygonPart::Corner(0))))
                    .map_or(0.0, |(c, p)| c.distance(p));
                changes.push(SketchChange::AddEntity {
                    id: outer,
                    entity: SketchEntity::Circle {
                        center: polygon.center,
                        radius,
                    },
                });
                changes.push(SketchChange::SetConstruction {
                    id: outer,
                    construction: true,
                });
                outer
            }
        };
        let constraints = (1..polygon.sides)
            .map(|k| SketchConstraint::EqualLength {
                a: side(0),
                b: side(k),
            })
            .chain((0..polygon.sides).map(|k| SketchConstraint::PointOnEntity {
                point: polygon_part(id, PolygonPart::Corner(k)),
                entity: through,
            }))
            .chain((polygon.fit == PolygonFit::Circumscribed).then_some(
                SketchConstraint::Tangent {
                    a: side(0),
                    b: circle,
                    internal: false,
                },
            ));
        changes.extend(constraints.map(|constraint| SketchChange::AddConstraint {
            id: next_id(),
            constraint,
        }));
        changes
    }

    /// The polygon `id` is a side of, at any side count it had, with the pattern and instance when `id` is a Mirror, Linear or Circular copy of such a side.
    fn side_owner(&self, id: Uuid) -> Option<SideOwner> {
        let is_side =
            |index: u128| matches!(PolygonPart::from_index(index), Some(PolygonPart::Side(_)));
        self.polygons.iter().find_map(|(polygon, _)| {
            let base = part_base(*polygon);
            if is_side(id.as_u128() ^ base) {
                return Some((*polygon, None));
            }
            // Offsets copy chains, and read their copies as plain curves as they always did.
            self.patterns
                .iter()
                .filter(|(_, p)| !matches!(p.kind, PatternKind::Offset { .. }))
                .find_map(|(pattern, p)| {
                    if p.mixed_ids {
                        return (0..MAX_SIDES).find_map(|k| {
                            let side = polygon_part(*polygon, PolygonPart::Side(k));
                            let index = p.copy_index(*pattern, side, id)?;
                            Some((*polygon, Some((*pattern, index))))
                        });
                    }
                    // A copy id holds the part index of its source in its high half and the instance in its low half.
                    let rest = id.as_u128() ^ p.copy_base(*pattern, Uuid::from_u128(base));
                    let index = u32::try_from(rest & u128::from(u64::MAX))
                        .ok()
                        .filter(|index| *index != 0)?;
                    is_side(rest >> 64).then_some((*polygon, Some((*pattern, index))))
                })
        })
    }

    /// `boundary` with each polygon's sides, or a copy's, standing for the polygon, so it reads alike at every side count, `None` when it runs along no polygon.
    fn outline(&self, boundary: &[CurveFragmentKey]) -> Option<Vec<Piece>> {
        let mut along = false;
        let mut pieces: Vec<Piece> = boundary
            .iter()
            .map(|key| {
                if let Some(owner) = self.side_owner(key.entity) {
                    along = true;
                    return Piece::Polygon(owner);
                }
                match key.start {
                    FragmentStart::Cut { by, nth } => self
                        .side_owner(by)
                        .map_or(Piece::Fragment(key.entity, Some((by, nth))), |owner| {
                            Piece::CutByPolygon(key.entity, owner)
                        }),
                    FragmentStart::Own => Piece::Fragment(key.entity, None),
                }
            })
            .collect();
        pieces.sort_unstable();
        pieces.dedup();
        along.then_some(pieces)
    }

    /// The one region of `regions` that `stored` bounded along a polygon whose side count changed since.
    #[must_use]
    pub fn following_polygon<'a>(
        &self,
        stored: &RegionKey,
        regions: impl IntoIterator<Item = &'a RegionKey>,
    ) -> Option<&'a RegionKey> {
        let outline = self.outline(&stored.boundary)?;
        let mut hits = regions
            .into_iter()
            .filter(|key| self.outline(&key.boundary).as_ref() == Some(&outline));
        let hit = hits.next()?;
        hits.next().is_none().then_some(hit)
    }
}

/// A polygon, and the pattern and instance when it is a copy of the polygon.
type SideOwner = (Uuid, Option<(Uuid, u32)>);

/// A piece of a region's boundary, with polygon sides read as their polygon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    Polygon(SideOwner),
    CutByPolygon(Uuid, SideOwner),
    Fragment(Uuid, Option<(Uuid, u32)>),
}

/// Reads stored polygons, leaving out those with a side count outside `MIN_SIDES..=MAX_SIDES`, whose geometry then reads as plain geometry.
pub(crate) fn valid_polygons<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(Uuid, SketchPolygon)>, D::Error> {
    let mut polygons: Vec<(Uuid, SketchPolygon)> = serde::Deserialize::deserialize(deserializer)?;
    polygons.retain(|(_, polygon)| (MIN_SIDES..=MAX_SIDES).contains(&polygon.sides));
    Ok(polygons)
}
