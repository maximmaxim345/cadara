//! Compares what the file says with the solid: looks straight down through the part beside the
//! paths of the file and over a coarse grid.

use super::{between, depth, flattened, Cut, Kind, Lies, Mark, Openings, Ring, Sheet, Side};
use crate::path2::{apart, box_of, to_segment, Curve2, CURVE_TOLERANCE, LEVEL};
use modeling_module::operation::sketch::ResolvedFrame;
use nalgebra::Vector3;
use occara::geom::Point;
use occara::shape::{CurveType, Edge, Face, Shape, SurfaceType};
use std::collections::HashSet;

/// How far from a path the part is looked through.
const BESIDE: f64 = 0.05;

/// The most places looked at beside one path.
const SPOTS: usize = 128;

/// Rows and columns of the grid.
const GRID: u8 = 24;

/// Where the file and the solid disagree.
pub(super) struct Differs {
    /// Material outside of the outline.
    pub(super) goes_on: bool,
    /// Openings that are open to the other side in one place and not in another.
    pub(super) blocked: usize,
    /// The other side is no plane, apart from its counted openings.
    pub(super) back: bool,
}

/// What the file says about a point.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Says {
    Outside,
    /// Cut out by this opening.
    Cut(usize),
    Pocket(usize),
    /// Kept as thick as the part is.
    Kept,
}

/// Where a line straight down may cross a wall that doesn't run straight down itself.
pub(super) struct Slant {
    bounds: [[f64; 2]; 2],
    /// The center, the least and the greatest radius of a cone or torus around such a line.
    band: Option<([f64; 2], [f64; 2])>,
    /// Of its lowest point.
    deepest: f64,
}

impl Slant {
    /// `None` for a wall running straight down.
    pub(super) fn of(
        face: &Face,
        edges: &[(u64, Edge)],
        marks: &[Mark],
        frame: &ResolvedFrame,
    ) -> Option<Self> {
        /// How far a wall may lean, 0.01 mm on a depth of 200 mm.
        const LEAN: f64 = 4.5e-5;
        let along = |axis: [f64; 3]| frame.normal.dot(&Vector3::from(axis)).abs();
        let upright = |axis| along(axis) > LEAN.mul_add(-LEAN / 2.0, 1.0);
        let band = match face.surface_type() {
            Some(SurfaceType::Plane { normal }) if along(normal) < LEAN => return None,
            Some(SurfaceType::Cylinder { axis, .. }) if upright(axis) => return None,
            Some(SurfaceType::Cone { axis, .. }) if upright(axis) => {
                cone(face, edges, marks, frame)
            }
            Some(SurfaceType::Torus { axis, major, minor }) if upright(axis) => {
                // One of its circles has its center on the axis.
                let around = |(_, edge): &(u64, Edge)| match edge.curve_type()? {
                    CurveType::Circle { axis, .. } if upright(axis) => edge.circle_axis(),
                    _ => None,
                };
                let axis = edges.iter().find_map(around);
                axis.map(|axis| {
                    let radii = [major - minor, major + minor];
                    (flattened(frame, &axis.location()), radii)
                })
            }
            _ => None,
        };
        let everywhere = [[f64::NEG_INFINITY; 2], [f64::INFINITY; 2]];
        let corners: Vec<Point> = corners(&Shape::from_face(face)).collect();
        let bounds = corners.iter().map(|p| flattened(frame, p));
        let depths = corners.iter().map(|p| depth(frame, p));
        Some(Self {
            bounds: box_of(bounds).unwrap_or(everywhere),
            band,
            deepest: depths.fold(0.0, f64::max),
        })
    }

    fn may_hold(&self, p: [f64; 2]) -> bool {
        in_box(self.bounds, p, LEVEL)
            && self.band.is_none_or(|(center, [least, most])| {
                (least - LEVEL..=most + LEVEL).contains(&apart(center, p))
            })
    }
}

/// The center and the radii an upright cone lies between.
fn cone(
    face: &Face,
    edges: &[(u64, Edge)],
    marks: &[Mark],
    frame: &ResolvedFrame,
) -> Option<([f64; 2], [f64; 2])> {
    // They are greatest and least at the circles or the tip it ends at.
    let ends = |(_, edge): &(u64, Edge)| edge.is_line() || edge.circle_radius().is_some();
    let axis = (face.revolution_axis()).filter(|_| edges.iter().all(ends))?;
    let center = flattened(frame, &axis.location());
    let radii = marks.iter().map(|(p, _)| apart(center, *p));
    let least_most = radii.fold([f64::MAX, 0.0], |[least, most], r| {
        [f64::min(least, r), f64::max(most, r)]
    });
    Some((center, least_most))
}

impl Side {
    /// Whether the flat faces lie over `p`.
    pub(super) fn covers(&self, p: [f64; 2]) -> bool {
        let holds = |ring: &Ring| in_box(ring.bounds, p, 0.0) && ring.holds(p);
        holds(&self.rings[0]) && !self.rings[1..].iter().any(holds)
    }
}

impl Sheet<'_> {
    /// Looks through the solid at a bounded number of places and compares it with `outline` and
    /// the openings `found`.
    pub(super) fn check(&self, outline: &Ring, found: &Openings) -> Differs {
        let plane = self.back_plane(outline);
        let marks = self.marks();
        let deepest = self.deepest() + 1.0;
        let outside = |p| self.meets(p, LEVEL, deepest);
        let mut goes_on = (marks.iter())
            .any(|(p, depth)| *depth > LEVEL && !outline.holds(*p) && !outline.touches(*p))
            || (spots(outline).into_iter()).any(|p| !outline.holds(p) && outside(p));

        // Down to the back of the sheet at least, as a hole may come out in a slot with more below.
        let end = |cut: &Cut| cut.end.map(|end| end.max(plane.unwrap_or(end)) - LEVEL);
        let in_cut =
            |at: usize, p| end(&found.cut[at]).is_some_and(|end| self.meets(p, LEVEL, end));
        let mut blocked: HashSet<usize> = (0..found.cut.len())
            .filter(|at| {
                let ring = &found.cut[*at].ring;
                let end = end(&found.cut[*at]);
                let within = |(p, depth): &Mark| {
                    let above = end.is_some_and(|end| *depth < end);
                    above && *depth > LEVEL && ring.well_holds(*p)
                };
                let [low, high] = ring.bounds.map(|corner| corner[0]);
                let from = marks.partition_point(|(p, _)| p[0] < low);
                let to = marks.partition_point(|(p, _)| p[0] <= high);
                marks[from..to].iter().any(within)
                    || inside(ring).into_iter().any(|p| in_cut(*at, p))
            })
            .collect();
        // One in a standoff ends deeper than the sheet.
        let open_pocket = |at: usize, p| {
            let bottom = found.pockets[at].bottom;
            plane.is_some_and(|plane| !self.meets(p, LEVEL, plane.max(bottom) + LEVEL))
        };
        let mut open: HashSet<usize> = (0..found.pockets.len())
            .filter(|at| {
                let mut places = inside(&found.pockets[*at].ring).into_iter();
                places.any(|p| {
                    self.said(p, outline, found) == Some(Says::Pocket(*at)) && open_pocket(*at, p)
                })
            })
            .collect();

        let mut uneven = self.levels_behind(outline, found, plane);
        for p in grid(outline) {
            match self.said(p, outline, found) {
                Some(Says::Outside) => goes_on = goes_on || outside(p),
                Some(Says::Cut(at)) if in_cut(at, p) => {
                    blocked.insert(at);
                }
                Some(Says::Pocket(at)) if open_pocket(at, p) => {
                    open.insert(at);
                }
                Some(Says::Kept) => uneven = uneven || !self.at_back(plane, p),
                Some(Says::Cut(_) | Says::Pocket(_)) | None => {}
            }
        }
        Differs {
            goes_on,
            blocked: blocked.len() + open.len(),
            back: uneven,
        }
    }

    /// How many of the openings `found` are open to the other side in one place and not in another,
    /// looked for just inside of their paths and across.
    pub(super) fn blocked(&self, found: &Openings) -> usize {
        let outline = &self.sides[0].rings[0];
        let plane = *self.back.get_or_init(|| self.back_plane(outline));
        let blocked = found.cut.iter().filter(|cut| {
            let mut places = inside(&cut.ring).into_iter();
            cut.end.is_some_and(|end| {
                let end = end.max(plane.unwrap_or(end));
                places.any(|p| self.meets(p, LEVEL, end - LEVEL))
            })
        });
        let open = |at: &usize| {
            let pocket = &found.pockets[*at];
            let mut places = inside(&pocket.ring).into_iter();
            plane.is_some_and(|plane| {
                places.any(|p| {
                    self.said(p, outline, found) == Some(Says::Pocket(*at))
                        && !self.meets(p, LEVEL, plane.max(pocket.bottom) + LEVEL)
                })
            })
        };
        blocked.count() + (0..found.pockets.len()).filter(open).count()
    }

    /// Whether a line straight down at `p` meets the part between the depths `from` and `to`.
    ///
    /// Only walls that don't run straight down need the kernel, and few of them lie at one place.
    /// One it can't measure counts as met and is remembered. Of a line that crosses a cone, a torus
    /// or a spline twice it may miss both, when one crossing lies in a part of the surface that is
    /// cut away.
    pub(super) fn meets(&self, p: [f64; 2], from: f64, to: f64) -> bool {
        let mut flat = self.sides.iter();
        if flat.any(|side| side.depth > from && side.depth < to && side.covers(p)) {
            return true;
        }
        let slants = self.slants.iter().filter(|(_, slant)| slant.may_hold(p));
        let mut walls = slants.map(|(wall, _)| &self.walls[*wall]).peekable();
        if walls.peek().is_none() {
            return false;
        }
        let [a, b] = [from, to].map(|depth| self.lifted(p, depth));
        let Ok(line) = Edge::line(&a, &b) else {
            self.unchecked.set(true);
            return true;
        };
        let line = Shape::from_edge(&line);
        walls.any(|wall| {
            let distance = Shape::from_face(&wall.face).distance(&line);
            if distance.is_none() {
                self.unchecked.set(true);
            }
            distance.is_none_or(|distance| distance.value <= LEVEL)
        })
    }

    fn at_back(&self, plane: Option<f64>, p: [f64; 2]) -> bool {
        (self.of_kind(Kind::Back)).any(|(_, back)| {
            plane.is_some_and(|plane| (back.depth - plane).abs() <= LEVEL) && back.covers(p)
        })
    }

    /// At least the depth of the lowest point of the part.
    pub(super) fn deepest(&self) -> f64 {
        let sides = self.sides.iter().map(|side| side.depth);
        let walls = self.walls.iter().map(|wall| wall.lowest);
        let slants = self.slants.iter().map(|(_, slant)| slant.deepest);
        sides.chain(walls).chain(slants).fold(0.0, f64::max)
    }

    /// Points on the edges of the part with their depths, from left to right.
    fn marks(&self) -> Vec<Mark> {
        let rings = self.sides.iter().flat_map(|side| {
            let points = side.rings.iter().flat_map(|ring| &ring.points);
            points.map(|p| (*p, side.depth))
        });
        let edges = (self.marks_at.iter())
            .filter(|(hash, _)| !self.rings_at.contains_key(hash))
            .flat_map(|(_, marks)| marks.iter().copied());
        let mut marks: Vec<_> = rings.chain(edges).collect();
        marks.sort_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]));
        marks
    }

    /// The depth of the other side: that of the flat faces met first in most places. So the wall of
    /// a box is the sheet, and a slot from the side of a plate leaves it as thick as it is.
    fn back_plane(&self, outline: &Ring) -> Option<f64> {
        let first = |p: [f64; 2]| {
            let covering = (self.of_kind(Kind::Back)).filter(|(_, back)| back.covers(p));
            let depths = covering.map(|(_, back)| back.depth);
            Some((depths.min_by(f64::total_cmp)?, 1.0))
        };
        let within = grid(outline).filter(|p| outline.holds(*p));
        // No point of the grid may meet a narrow frame, so there the largest one counts.
        most(within.filter_map(first).collect()).or_else(|| {
            let backs = (self.of_kind(Kind::Back)).filter(|(at, back)| {
                back.rings[0].against(outline) != Lies::Beside && !self.is_beyond((*at, 0))
            });
            let areas = backs.map(|(_, back)| {
                let openings: f64 = back.rings[1..].iter().map(Ring::area).sum();
                (back.depth, back.rings[0].area() - openings)
            });
            most(areas.collect())
        })
    }

    /// Whether flat faces of the other side lie elsewhere than at its depth `back`, but for those
    /// in an opening, or whether it has none.
    fn levels_behind(&self, outline: &Ring, found: &Openings, back: Option<f64>) -> bool {
        let Some(plane) = back else {
            return true;
        };
        let explained = |side: &Side| {
            let ring = &side.rings[0];
            let within =
                |opening: &Ring| matches!(ring.against(opening), Lies::Inside | Lies::Alike);
            let written = found.cut.iter().map(|cut| &cut.ring);
            let pockets = found.pockets.iter().map(|pocket| &pocket.ring);
            written.chain(pockets).any(within)
                || (self.of_kind(Kind::Back))
                    .filter(|(_, other)| other.depth > side.depth + LEVEL)
                    .flat_map(|(at, _)| self.openings(at))
                    .any(|opening| within(self.ring(opening)) && !self.is_foot(opening))
        };
        (self.of_kind(Kind::Back)).any(|(at, side)| {
            (side.depth - plane).abs() > LEVEL
                && !found.passed.contains(&at)
                && side.rings[0].against(outline) != Lies::Beside
                && !explained(side)
        })
    }

    /// What the file says about `p`, `None` beside a path and at openings of the other side.
    fn said(&self, p: [f64; 2], outline: &Ring, found: &Openings) -> Option<Says> {
        if outline.near(p) {
            return None;
        }
        if !outline.holds(p) {
            return Some(Says::Outside);
        }
        if let Some(at) = found.cut.iter().position(|cut| cut.ring.around(p)) {
            return found.cut[at].ring.well_holds(p).then_some(Says::Cut(at));
        }
        if let Some(at) = found
            .pockets
            .iter()
            .position(|pocket| pocket.ring.around(p))
        {
            let island = found.islands.iter().any(|island| island.around(p));
            return (!island && found.pockets[at].ring.holds(p)).then_some(Says::Pocket(at));
        }
        // A slanted or rounded rim of the other side goes without saying.
        let [low, high] = outline.bounds;
        let rim = 0.05 * (high[0] - low[0]).min(high[1] - low[1]);
        if outline.sides().any(|(a, b)| to_segment(p, a, b) < rim) {
            return None;
        }
        let mut behind = (self.of_kind(Kind::Back)).flat_map(|(_, back)| &back.rings[1..]);
        (!behind.any(|opening| opening.around(p))).then_some(Says::Kept)
    }
}

/// The depth with the most weight among pairs of the two.
fn most(mut depths: Vec<(f64, f64)>) -> Option<f64> {
    depths.sort_by(|a, b| a.0.total_cmp(&b.0));
    let planes = depths.chunk_by(|a, b| b.0 - a.0 < LEVEL);
    planes
        .map(|plane| {
            (
                plane[0].0,
                plane.iter().map(|(_, weight)| weight).sum::<f64>(),
            )
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(depth, _)| depth)
}

/// Whether `p` lies in the box `bounds` or at most `margin` beside it.
pub(super) fn in_box([low, high]: [[f64; 2]; 2], p: [f64; 2], margin: f64) -> bool {
    (0..2).all(|axis| p[axis] >= low[axis] - margin && p[axis] <= high[axis] + margin)
}

/// The corners of a box around `shape`.
fn corners(shape: &Shape) -> impl Iterator<Item = Point> {
    let corners = shape.enclosing_box().map(<[[f64; 3]; 2]>::from);
    corners.into_iter().flat_map(|corners| {
        (0..8).map(move |corner: usize| {
            let [x, y, z] = std::array::from_fn(|axis| corners[(corner >> axis) & 1][axis]);
            Point::new(x, y, z)
        })
    })
}

impl Ring {
    fn near(&self, p: [f64; 2]) -> bool {
        in_box(self.bounds, p, BESIDE) && self.sides().any(|(a, b)| to_segment(p, a, b) < BESIDE)
    }

    fn well_holds(&self, p: [f64; 2]) -> bool {
        in_box(self.bounds, p, 0.0) && self.holds(p) && !self.touches(p)
    }

    /// Whether `p` lies inside or right beside it.
    fn around(&self, p: [f64; 2]) -> bool {
        in_box(self.bounds, p, BESIDE) && (self.holds(p) || self.near(p))
    }
}

/// Points spread over the box of `outline`, off its middle lines, where a part is likely to have
/// edges.
fn grid(outline: &Ring) -> impl Iterator<Item = [f64; 2]> {
    let [low, high] = outline.bounds;
    let share = |at: u8| (f64::from(at) + 0.47) / f64::from(GRID);
    (0..GRID).flat_map(move |x| {
        (0..GRID).map(move |y| {
            [
                (high[0] - low[0]).mul_add(share(x), low[0]),
                (high[1] - low[1]).mul_add(share(y), low[1]),
            ]
        })
    })
}

/// Points just inside of `ring` and across it.
pub(super) fn inside(ring: &Ring) -> Vec<[f64; 2]> {
    let middle = ring.middle();
    let mut points: Vec<[f64; 2]> = spots(ring).into_iter().filter(|p| ring.holds(*p)).collect();
    let halfway = points.iter().step_by(2).map(|p| between([*p, middle], 0.5));
    let halfway: Vec<[f64; 2]> = halfway.filter(|p| ring.well_holds(*p)).collect();
    points.extend(halfway);
    if ring.well_holds(middle) {
        points.push(middle);
    }
    points
}

/// Points along the path of `ring`, several per curve, each on both sides of it.
fn spots(ring: &Ring) -> Vec<[f64; 2]> {
    const EACH: usize = 8;
    let mut pairs: Vec<[[f64; 2]; 2]> = Vec::new();
    for curve in &ring.path.curves {
        let points: Vec<[f64; 2]> = if let Curve2::Line(ends) = curve {
            let along = (0..=8_u8).map(|spot| f64::from(spot) / 8.0);
            along.map(|along| between(*ends, along)).collect()
        } else {
            let mut points = curve.points(CURVE_TOLERANCE);
            points.push(curve.end());
            points
        };
        let every = (points.len() - 1).div_ceil(EACH).max(1);
        pairs.extend(points.windows(2).step_by(every).map(|line| {
            let [from, to] = [line[0], line[1]];
            let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
            let by = BESIDE / dx.hypot(dy).max(LEVEL);
            let [x, y] = between([from, to], 0.5);
            [by, -by].map(|by| [dy.mul_add(by, x), dx.mul_add(-by, y)])
        }));
    }
    let every = pairs.len().div_ceil(SPOTS).max(1);
    pairs.into_iter().step_by(every).flatten().collect()
}
