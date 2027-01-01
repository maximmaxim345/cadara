//! What a flat face of a solid leaves of a sheet: its outline and its openings, judged by the flat
//! faces behind it.

mod check;
mod mouths;

use check::Slant;

use super::{Flat, FlatError, FlatNote};
use crate::path2::{
    angle, apart, box_of, chained, cross, to_segment, Curve2, Path2, CURVE_TOLERANCE, JOIN, LEVEL,
};
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::snap::FaceNormal;
use nalgebra::Point3;
use occara::geom::Point;
use occara::shape::{Edge, Face, Shape};
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::f64::consts::TAU;

/// How far two outlines may lie apart and still count as one, above what sampling both adds up to.
pub(super) const SAME: f64 = 0.02;

/// Least cosine between the normals of two faces that count as parallel, 0.026 degrees apart. With
/// more, a sliver beside a face gets the outline of that face.
const SAME_NORMAL: f64 = 1.0 - 1e-7;

/// How exact the faces of a solid are.
#[derive(Debug, Clone, Copy)]
pub(super) struct Exact {
    /// The angle in radians below which two faces count as parallel, `None` for [`SAME_NORMAL`].
    /// With one, parallel faces that meet in an edge are one side, whatever their depths.
    pub(super) angle: Option<f64>,
    /// How far depths may differ and still count as one.
    pub(super) depth: f64,
}

impl Exact {
    /// What the export of one flat face takes.
    pub(super) const FACE: Self = Self {
        angle: None,
        depth: LEVEL,
    };

    fn parallel(&self, cosine: f64) -> bool {
        cosine.abs() >= self.angle.map_or(SAME_NORMAL, f64::cos)
    }

    /// How much the depth may differ along something of this `size`.
    fn over(&self, size: f64) -> f64 {
        self.angle
            .map_or(self.depth, |angle| size.mul_add(angle, self.depth))
    }
}

/// A closed outline of a face with the edges it is made of.
#[derive(Clone)]
pub(super) struct Ring {
    pub(super) path: Path2,
    /// [`Shape::identity_hash`] of its edges.
    pub(super) edges: Vec<u64>,
    pub(super) points: Vec<[f64; 2]>,
    pub(super) bounds: [[f64; 2]; 2],
}

impl Ring {
    pub(super) fn new(path: Path2, edges: Vec<u64>) -> Self {
        // Lines too have points between their ends, as another outline may leave them there.
        let pieces = u16::try_from(512 / path.curves.len().max(1)).map_or(8, |n| n.clamp(2, 8));
        let points: Vec<[f64; 2]> = (path.curves.iter())
            .flat_map(|curve| match curve {
                Curve2::Line(ends) => (0..pieces)
                    .map(|piece| between(*ends, f64::from(piece) / f64::from(pieces)))
                    .collect(),
                _ => curve.points(SAME / 10.0),
            })
            .collect();
        Self {
            bounds: box_of(points.iter().copied()).unwrap_or_default(),
            points,
            path,
            edges,
        }
    }

    pub(super) fn area(&self) -> f64 {
        self.path.area().abs()
    }

    /// How far apart two parallel lines along one of its sides are that hold it, the least there is.
    pub(super) fn width(&self) -> f64 {
        let across = self.sides().filter_map(|([ax, ay], [bx, by])| {
            let (x, y) = (bx - ax, by - ay);
            let length = x.hypot(y);
            let at = |p: &[f64; 2]| p[1].mul_add(x, -(p[0] * y)) / length;
            let ends = [f64::MAX, f64::MIN];
            let [low, high] = (self.points.iter().map(at))
                .fold(ends, |[low, high], at| [low.min(at), high.max(at)]);
            (length > 0.0).then_some(high - low)
        });
        across.fold(f64::MAX, f64::min)
    }

    /// Center and radius of a circle.
    fn circle(&self) -> Option<([f64; 2], f64)> {
        match self.path.curves[..] {
            [Curve2::Arc { center, radius, .. }] => Some((center, radius)),
            _ => None,
        }
    }

    pub(super) fn sides(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        let after = self.points.iter().skip(1).chain(self.points.first());
        self.points.iter().copied().zip(after.copied())
    }

    pub(super) fn holds(&self, p: [f64; 2]) -> bool {
        self.sides().fold(false, |inside, (a, b)| {
            let crosses = (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]).mul_add((p[1] - a[1]) / (b[1] - a[1]), a[0]);
            inside != crosses
        })
    }

    pub(super) fn touches(&self, p: [f64; 2]) -> bool {
        self.sides().any(|(a, b)| to_segment(p, a, b) < SAME)
    }

    pub(super) fn against(&self, other: &Self) -> Lies {
        let apart_on = |axis: usize| {
            self.bounds[0][axis] > other.bounds[1][axis]
                || other.bounds[0][axis] > self.bounds[1][axis]
        };
        if apart_on(0) || apart_on(1) {
            return Lies::Beside;
        }
        if let (Some((a, r)), Some((b, s))) = (self.circle(), other.circle()) {
            let off = apart(a, b);
            return match (off + r < s + SAME, off + s < r + SAME) {
                (true, true) => Lies::Alike,
                (true, false) => Lies::Inside,
                (false, true) => Lies::Around,
                (false, false) if off > r + s - SAME => Lies::Beside,
                (false, false) => Lies::Across,
            };
        }
        if self.runs_along(other) {
            return Lies::Alike;
        }
        let within = |a: &Self, b: &Self| a.points.iter().all(|p| b.touches(*p) || b.holds(*p));
        match (within(self, other), within(other, self)) {
            (true, true) => Lies::Alike,
            (true, false) => Lies::Inside,
            (false, true) => Lies::Around,
            (false, false) => {
                let reaches =
                    |a: &Self, b: &Self| a.points.iter().any(|p| b.holds(*p) && !b.touches(*p));
                let crosses = || {
                    self.sides()
                        .any(|(a, b)| other.sides().any(|(c, d)| segments_cross(a, b, c, d)))
                };
                if reaches(self, other) || reaches(other, self) || crosses() {
                    Lies::Across
                } else {
                    Lies::Beside
                }
            }
        }
    }

    /// Whether it has the points of `other`, as the two rims of a straight hole do.
    fn runs_along(&self, other: &Self) -> bool {
        let count = self.points.len();
        let at_first = |p: &[f64; 2]| apart(*p, self.points[0]) < LEVEL;
        let Some(from) = other.points.iter().position(at_first) else {
            return false;
        };
        let along = |step: usize| {
            let there = |at: usize| other.points[(from + at * step) % count];
            (self.points.iter().enumerate()).all(|(at, p)| apart(*p, there(at)) < LEVEL)
        };
        count == other.points.len() && (along(1) || along(count - 1))
    }

    /// A point well inside.
    pub(super) fn middle(&self) -> [f64; 2] {
        let [low, high] = self.bounds;
        // An uneven share of the height, which no corner is likely to lie at.
        let y = (high[1] - low[1]).mul_add(0.4871, low[1]);
        let mut at: Vec<f64> = self
            .sides()
            .filter(|(a, b)| (a[1] > y) != (b[1] > y))
            .map(|(a, b)| (b[0] - a[0]).mul_add((y - a[1]) / (b[1] - a[1]), a[0]))
            .collect();
        at.sort_by(f64::total_cmp);
        let widest = at
            .as_chunks::<2>()
            .0
            .iter()
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])));
        widest.map_or(low, |[a, b]| [f64::midpoint(*a, *b), y])
    }
}

/// How one outline lies against another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lies {
    Beside,
    Alike,
    Inside,
    Around,
    Across,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The exported face.
    Face,
    /// Another one at its height, like the top of an island in a pocket.
    Level,
    /// Behind it and looking the same way, like the floor of a pocket.
    Ledge,
    /// Behind it and looking the other way.
    Back,
}

/// A flat face of the solid parallel to the exported one.
struct Side {
    kind: Kind,
    /// Below the exported face.
    depth: f64,
    /// The outline, then the openings.
    rings: Vec<Ring>,
}

/// One of [`Sheet::sides`] and one of its rings.
type At = (usize, usize);

/// The exported face and its outline.
const OUTLINE: At = (0, 0);

/// Any other face of the solid.
struct Wall {
    face: Face,
    edges: Vec<(u64, Edge)>,
    /// Its edges but for those where a bore from the side comes in.
    onward: Vec<u64>,
    /// Of its middle.
    depth: f64,
    /// Of its lowest edge.
    lowest: f64,
}

/// Where something lies in the plane of the face, and how deep below it.
type Mark = ([f64; 2], f64);

/// The solid of the exported face, read for what lies behind the face.
pub(super) struct Sheet<'a> {
    frame: &'a ResolvedFrame,
    exact: Exact,
    /// The exported face first.
    sides: Vec<Side>,
    walls: Vec<Wall>,
    /// The walls that don't run straight down.
    slants: Vec<(usize, Slant)>,
    /// The rings and the walls at each edge.
    rings_at: HashMap<u64, Vec<At>>,
    walls_at: HashMap<u64, Vec<usize>>,
    /// Points along the edges of the walls, none for an edge the kernel can't read.
    marks_at: HashMap<u64, Vec<Mark>>,
    /// Whether the kernel failed to look through the part somewhere.
    unchecked: Cell<bool>,
    /// [`Self::back_plane`] once [`Self::blocked`] needed it.
    back: OnceCell<Option<f64>>,
}

/// What hangs together over edges.
#[derive(Default)]
struct Reach {
    walls: Vec<usize>,
    /// In order, as of two that lie equally deep the choice has to be the same each time.
    rings: BTreeSet<At>,
}

/// An opening on the other side, followed to where it starts and to where it ends.
struct Hole {
    /// The ring its walls end at on this side.
    top: Option<At>,
    /// Rings of the flat faces it passes, the one it was found by first.
    ends: Vec<At>,
    /// Edges between its walls that run around it at one depth.
    between: Vec<Ring>,
    /// Flat faces it passes in the middle, as in a counterbore.
    collars: Vec<usize>,
}

/// An opening to cut.
pub(super) struct Cut {
    pub(super) ring: Ring,
    /// How deep its own walls go, `None` for a slanted one.
    pub(super) end: Option<f64>,
}

/// An opening with material behind it.
pub(super) struct Pocket {
    pub(super) ring: Ring,
    /// How deep its walls and floors go.
    pub(super) bottom: f64,
}

/// What the file holds beside the outline and how many openings each note counts.
#[derive(Default)]
pub(super) struct Openings {
    pub(super) cut: Vec<Cut>,
    pub(super) pockets: Vec<Pocket>,
    /// What stands in the pockets as high as the face.
    islands: Vec<Ring>,
    blocked: usize,
    pub(super) slanted: usize,
    stepped: usize,
    pub(super) others: usize,
    missing: usize,
    pub(super) narrowed: usize,
    pub(super) raised: usize,
    pub(super) raised_holes: usize,
    /// Flat faces the holes pass on their way, as in a counterbore or a groove.
    passed: HashSet<usize>,
    /// Those with nothing flat behind them.
    unknown: usize,
    /// Whether the kernel failed to look through the part somewhere.
    unchecked: bool,
}

impl Openings {
    /// Leaves out what is cut for another opening already, as when a bore from the side that is
    /// wider than a hole leads its walls astray. Returns how many cuts that leaves in doubt.
    fn once(&mut self) -> usize {
        let against = |ring: &Ring, cut: &Cut| {
            let near = (0..2).all(|axis| {
                ring.bounds[0][axis] <= cut.ring.bounds[1][axis]
                    && cut.ring.bounds[0][axis] <= ring.bounds[1][axis]
            });
            near.then(|| cut.ring.against(ring))
        };
        let cuts = std::mem::take(&mut self.cut);
        let first = |at: usize| {
            cuts.iter().enumerate().position(|(other, cut)| {
                other != at
                    && match against(&cuts[at].ring, cut) {
                        Some(Lies::Alike) => other < at,
                        Some(Lies::Inside) => true,
                        _ => false,
                    }
            })
        };
        let kept: Vec<bool> = (0..cuts.len()).map(|at| first(at).is_none()).collect();
        let doubled = kept.iter().filter(|kept| !**kept).count();
        let cuts = cuts.into_iter().zip(kept);
        self.cut = cuts.filter_map(|(cut, kept)| kept.then_some(cut)).collect();

        let before = self.pockets.len();
        let cut = &self.cut;
        (self.pockets).retain(|pocket| {
            !(cut.iter()).any(|cut| against(&pocket.ring, cut) == Some(Lies::Alike))
        });
        doubled + before - self.pockets.len()
    }

    fn add(&mut self, other: Self) {
        self.cut.extend(other.cut);
        self.pockets.extend(other.pockets);
        self.islands.extend(other.islands);
        self.passed.extend(other.passed);
        self.blocked += other.blocked;
        self.slanted += other.slanted;
        self.stepped += other.stepped;
        self.others += other.others;
        self.missing += other.missing;
        self.narrowed += other.narrowed;
        self.raised += other.raised;
        self.raised_holes += other.raised_holes;
        self.unknown += other.unknown;
        self.unchecked |= other.unchecked;
    }

    /// How many openings the notes count, one for each note on it.
    pub(super) fn noted(&self) -> usize {
        let counts = [
            self.blocked,
            self.slanted,
            self.stepped,
            self.others,
            self.missing,
            self.narrowed,
            self.raised,
            self.raised_holes,
            self.unknown,
        ];
        self.pockets.len() + counts.iter().sum::<usize>()
    }

    /// The file of them within `outline`, with a note on each kind there is any of after `notes`.
    pub(super) fn into_flat(self, outline: Path2, mut notes: Vec<FlatNote>) -> Flat {
        if self.unknown > 0 {
            notes.push(FlatNote::UnknownDepth);
        }
        if self.unchecked {
            notes.push(FlatNote::Unchecked);
        }
        let counted = [
            (self.blocked, FlatNote::Blocked as fn(usize) -> FlatNote),
            (self.slanted, FlatNote::Slanted),
            (self.missing, FlatNote::Missing),
            (self.raised_holes, FlatNote::RaisedHoles),
            (self.raised, FlatNote::Raised),
            (self.pockets.len(), FlatNote::Pockets),
            (self.stepped, FlatNote::Stepped),
            (self.others, FlatNote::OtherPockets),
            (self.narrowed, FlatNote::Narrowed),
        ];
        notes.extend(
            counted
                .into_iter()
                .filter(|(count, _)| *count > 0)
                .map(|(count, note)| note(count)),
        );
        let paths = |rings: Vec<Ring>| rings.into_iter().map(|ring| ring.path);
        let pockets = self.pockets.into_iter().map(|pocket| pocket.ring.path);
        let cut = self.cut.into_iter().map(|cut| cut.ring.path);
        Flat {
            cut: std::iter::once(outline).chain(cut).collect(),
            pockets: pockets.chain(paths(self.islands)).collect(),
            notes,
        }
    }
}

impl<'a> Sheet<'a> {
    /// Reads what lies behind the `faces` of one side, which hang together.
    pub(super) fn read(
        solid: &Shape,
        faces: &[Face],
        frame: &'a ResolvedFrame,
        exact: Exact,
    ) -> Result<Self, FlatError> {
        let own: Vec<Shape> = faces.iter().map(Shape::from_face).collect();
        let faces = faces.iter().cloned();
        let mut flat: Vec<_> = faces.map(|face| (Kind::Face, 0.0, face)).collect();
        let mut walls = Vec::new();
        let is_own = |face: &Face| own.iter().any(|own| Shape::from_face(face).is_same(own));
        for other in solid.faces().filter(|face| !is_own(face)) {
            match level(&other, frame, exact) {
                Some((kind, depth)) => flat.push((kind, depth, other)),
                None => walls.push(other),
            }
        }
        let mut sides = Vec::new();
        for (kind, depth, faces) in joined(&flat, exact) {
            match rings(&faces, frame) {
                Ok(rings) => sides.push(Side { kind, depth, rings }),
                Err(error) if kind == Kind::Face => return Err(error),
                Err(_) => walls.extend(faces),
            }
        }
        let mut sheet = Self {
            sides,
            frame,
            exact,
            walls: Vec::new(),
            slants: Vec::new(),
            rings_at: HashMap::new(),
            walls_at: HashMap::new(),
            marks_at: HashMap::new(),
            unchecked: Cell::new(false),
            back: OnceCell::new(),
        };
        for face in walls {
            let edges: Vec<(u64, Edge)> = face
                .edges()
                .map(|edge| (Shape::from_edge(&edge).identity_hash(), edge))
                .collect();
            for (hash, edge) in &edges {
                let walls = sheet.walls_at.entry(*hash).or_default();
                walls.push(sheet.walls.len());
                (sheet.marks_at.entry(*hash)).or_insert_with(|| marks_along(edge, frame));
            }
            let marks: Vec<Mark> = (edges.iter())
                .flat_map(|(hash, _)| &sheet.marks_at[hash])
                .copied()
                .collect();
            let slant = Slant::of(&face, &edges, &marks, frame);
            sheet
                .slants
                .extend(slant.map(|slant| (sheet.walls.len(), slant)));
            let depths = marks.iter().map(|(_, depth)| *depth);
            let highest = depths.clone().fold(f64::MAX, f64::min);
            let lowest = depths.clone().fold(f64::MIN, f64::max);
            // Edges at one depth don't tell on which side of them a bulge lies.
            let depth = if lowest - highest > LEVEL {
                let count = u32::try_from(marks.len()).map_or(f64::INFINITY, f64::from);
                depths.sum::<f64>() / count
            } else {
                face.centroid().map_or(0.0, |p| depth(frame, &p))
            };
            sheet.walls.push(Wall {
                depth,
                lowest: lowest.max(depth),
                face,
                onward: edges.iter().map(|(edge, _)| *edge).collect(),
                edges,
            });
        }
        for (at, side) in sheet.sides.iter().enumerate() {
            for (ring, edges) in side.rings.iter().map(|ring| &ring.edges).enumerate() {
                for edge in edges {
                    sheet.rings_at.entry(*edge).or_default().push((at, ring));
                }
            }
        }
        sheet.close_mouths();
        Ok(sheet)
    }

    pub(super) fn flat(&self) -> Result<Flat, FlatError> {
        let written = |side: &&Side| matches!(side.kind, Kind::Face | Kind::Level);
        let mut rings = (self.sides.iter().filter(written)).flat_map(|side| &side.rings);
        if !rings.all(|ring| ring.path.closed()) {
            return Err(FlatError::Open);
        }
        let mut notes = Vec::new();
        let outline = self.outline(&mut notes);

        let mut found = Openings::default();
        let mut raised = HashSet::new();
        // Openings of the other side that belong to one of this side.
        let mut used = HashSet::new();
        let mut openings: Vec<At> = self.openings(0).collect();
        let mut next = 0;
        while let Some(&at) = openings.get(next) {
            next += 1;
            if self.is_raised(self.ring(at)) {
                raised.insert(at);
            } else if self.of_kind(Kind::Back).next().is_none() {
                found.cut.push(Cut {
                    ring: self.ring(at).clone(),
                    end: Some(self.deepest()),
                });
            } else {
                openings.extend(self.opening(at, &mut found, &mut used));
            }
        }
        let doubled = found.once();
        self.other_side(&outline, &raised, &used, &mut found);

        let differs = self.check(&outline, &found);
        if differs.goes_on {
            notes.push(FlatNote::GoesOn);
        }
        let unknown = self.of_kind(Kind::Back).next().is_none() && !found.cut.is_empty();
        found.unknown = usize::from(unknown);
        found.blocked = differs.blocked + doubled;
        found.raised = raised.len();
        found.unchecked = self.unchecked.get();
        let mut flat = found.into_flat(outline.path, notes);
        if differs.back && !unknown {
            flat.notes.push(FlatNote::OtherSideNotFlat);
        }
        Ok(flat)
    }

    /// Adds the opening of the face that `edge` bounds to `found`, as [`Self::flat`] does.
    /// `false` when the face has none there.
    #[must_use]
    pub(super) fn opening_at(&self, edge: u64, found: &mut Openings) -> bool {
        let bounded = self.rings_at.get(&edge).into_iter().flatten();
        let mut openings: Vec<At> = bounded
            .copied()
            .filter(|at| at.0 == 0 && at.1 > 0)
            .collect();
        if openings.is_empty() {
            return false;
        }
        let mut used = HashSet::new();
        let mut own = Openings::default();
        let unknown = self.of_kind(Kind::Back).next().is_none();
        while let Some(at) = openings.pop() {
            if self.is_raised(self.ring(at)) {
                own.raised += 1;
            } else {
                own.unknown += usize::from(unknown);
                openings.extend(self.opening(at, &mut own, &mut used));
            }
        }
        own.blocked = own.once() + self.blocked(&own);
        own.unchecked = self.unchecked.get();
        found.add(own);
        true
    }

    /// The outline to cut for each opening that comes out on the other side, `None` for one that
    /// isn't clear all the way, and whether it is wider elsewhere. They are those of the flat face
    /// that lies as high as the first one and has `edge` in its outline.
    pub(super) fn holes(&self, edge: u64) -> Vec<Option<(Ring, bool)>> {
        let sides = self.rings_at.get(&edge).into_iter().flatten();
        let sides = sides.filter(|at| at.1 == 0);
        let level = |side: &usize| matches!(self.sides[*side].kind, Kind::Face | Kind::Level);
        let openings = (sides.map(|at| at.0).filter(level))
            .flat_map(|side| self.openings(side))
            .filter(|at| !self.is_raised(self.ring(*at)));
        let hole = |at| {
            let mut found = Openings::default();
            let islands = self.opening(at, &mut found, &mut HashSet::new());
            let clear =
                islands.is_empty() && self.blocked(&found) == 0 && found.noted() == found.narrowed;
            let cut = found.cut.pop()?;
            Some((clear && found.cut.is_empty()).then_some((cut.ring, found.narrowed > 0)))
        };
        openings.filter_map(hole).collect()
    }

    fn of_kind(&self, kind: Kind) -> impl Iterator<Item = (usize, &Side)> {
        let sides = self.sides.iter().enumerate();
        sides.filter(move |(_, side)| side.kind == kind)
    }

    fn openings(&self, side: usize) -> impl Iterator<Item = At> {
        (1..self.sides[side].rings.len()).map(move |ring| (side, ring))
    }

    fn ring(&self, (side, ring): At) -> &Ring {
        &self.sides[side].rings[ring]
    }

    /// The outline to cut: the face's, or the largest around it under a slanted or rounded rim.
    fn outline(&self, notes: &mut Vec<FlatNote>) -> Ring {
        let own = self.ring(OUTLINE);
        // A step beside the face means the larger outline belongs to another level of the part.
        let stepped = |back: &Side| {
            self.of_kind(Kind::Ledge).any(|(_, ledge)| {
                ledge.depth < back.depth
                    && !matches!(ledge.rings[0].against(own), Lies::Inside | Lies::Alike)
                    && ledge.rings[0].against(&back.rings[0]) != Lies::Beside
            })
        };
        // A wall standing on the rim is no slanted one either.
        let walled = self.walls_of(own).any(|wall| wall.depth < -LEVEL);
        let backs = (self.of_kind(Kind::Back))
            .filter(|(_, back)| !stepped(back))
            .map(|(_, back)| back.rings[0].clone());
        let between = self
            .between(&self.reach(own, |_| false).walls)
            .into_iter()
            .filter_map(|(depth, ring)| (depth > LEVEL).then_some(ring));
        let larger = backs
            .chain(between)
            .filter(|ring| !walled && own.against(ring) == Lies::Inside)
            .max_by(|a, b| a.area().total_cmp(&b.area()));
        if larger.is_some() {
            notes.push(FlatNote::OtherSide);
        }
        larger.unwrap_or_else(|| own.clone())
    }

    fn walls_of<'s>(&'s self, ring: &'s Ring) -> impl Iterator<Item = &'s Wall> {
        let walls = ring.edges.iter().filter_map(|edge| self.walls_at.get(edge));
        walls.flatten().map(|wall| &self.walls[*wall])
    }

    /// Whether what `opening` runs around stands on the face.
    fn is_raised(&self, opening: &Ring) -> bool {
        let mut walls = self.walls_of(opening).peekable();
        walls.peek().is_some() && walls.all(|wall| wall.depth < -LEVEL)
    }

    /// Adds what the opening `at` needs in the file to `found` and gives the openings of the
    /// islands in it.
    fn opening(&self, at: At, found: &mut Openings, used: &mut HashSet<At>) -> Vec<At> {
        let opening = self.ring(at);
        let down = self.reach(opening, |side| side.kind == Kind::Ledge);
        let kind = |(side, _): &At| self.sides[*side].kind;
        // Walls that also lead elsewhere may meet the other side beyond solid material.
        let elsewhere = down.rings.iter().any(|ring| match kind(ring) {
            Kind::Face => *ring != at,
            Kind::Back => ring.1 == 0,
            Kind::Level | Kind::Ledge => false,
        });
        let exits = self.exits(opening, &down, elsewhere);
        let mut holes: Vec<Hole> = (exits.iter())
            .flat_map(|exit| self.tops(*exit, at).into_iter().map(|top| (*exit, top)))
            .map(|(exit, top)| self.hole(exit, at, top))
            .collect();
        used.extend(holes.iter().flat_map(|hole| &hole.ends));
        let ends = holes.iter().flat_map(|hole| &hole.ends);
        (found.passed).extend(ends.map(|end| end.0).filter(|side| self.is_collar(*side)));
        // Where no hole of this opening comes out after all.
        let left_out: Vec<At> = (exits.iter().copied())
            .filter(|exit| !holes.iter().any(|hole| hole.ends.contains(exit)))
            .collect();
        used.extend((down.rings.iter()).filter(|ring| {
            kind(ring) == Kind::Back
                && ring.1 > 0
                && !left_out.contains(ring)
                && self.ring(**ring).against(opening) != Lies::Beside
        }));

        let floors: Vec<usize> = (down.rings.iter())
            .filter(|ring| kind(ring) == Kind::Ledge && ring.1 == 0)
            .filter(|ring| {
                !elsewhere
                    || matches!(
                        self.ring(**ring).against(opening),
                        Lies::Inside | Lies::Alike
                    )
            })
            .map(|ring| ring.0)
            .filter(|floor| !holes.iter().any(|hole| hole.collars.contains(floor)))
            .collect();
        // A bar across a window is a floor within the hole, which is no hole of that floor.
        holes.retain(|hole| {
            let exit = self.ring(hole.ends[0]);
            let within = |floor: &usize| self.ring((*floor, 0)).against(exit);
            !(floors.iter()).any(|floor| matches!(within(floor), Lies::Inside | Lies::Alike))
        });
        if floors.is_empty() {
            // One that also leads into a recess is a pocket with a hole.
            if let ([hole], []) = (holes.as_slice(), left_out.as_slice()) {
                let cut = self.narrowest(hole, Some(at), found);
                found.cut.push(cut);
                return Vec::new();
            }
            let end = self.depth_under(opening);
            if holes.is_empty() && self.clear(opening.middle(), end) {
                // A straight one over the edge of a step comes out at no opening either.
                let straight = check::inside(opening).iter().all(|p| self.clear(*p, end));
                found.slanted += usize::from(!straight);
                found.cut.push(Cut {
                    ring: opening.clone(),
                    end: straight.then_some(end),
                });
                return Vec::new();
            }
        }

        let floors_and_walls = (down.rings.iter().map(|at| self.sides[at.0].depth))
            .chain(down.walls.iter().map(|wall| self.walls[*wall].lowest));
        found.pockets.push(Pocket {
            ring: opening.clone(),
            bottom: floors_and_walls.fold(0.0, f64::max),
        });
        for hole in &holes {
            let top = hole.top.filter(|top| *top != at);
            let cut = self.narrowest(hole, top, found);
            found.cut.push(cut);
        }
        let mut islands: Vec<usize> = (down.rings.iter())
            .filter(|ring| kind(ring) == Kind::Level && ring.1 == 0)
            .filter(|ring| self.ring(**ring).against(opening) == Lies::Inside)
            .map(|ring| ring.0)
            .collect();
        islands.sort_unstable();
        found
            .islands
            .extend(islands.iter().map(|island| self.ring((*island, 0)).clone()));

        // What else is in the floor: neither one of the holes nor an island as high as the face.
        let more = |ring: At| {
            let level = |side: &At| kind(side) == Kind::Level;
            !holes.iter().any(|hole| hole.top == Some(ring))
                && !self
                    .reach(self.ring(ring), |_| false)
                    .rings
                    .iter()
                    .any(level)
        };
        let mut in_floors = floors.iter().flat_map(|floor| self.openings(*floor));
        if floors.len() > 1 || in_floors.any(more) {
            found.stepped += 1;
        }
        islands
            .iter()
            .flat_map(|side| self.openings(*side))
            .collect()
    }

    /// Where the other side opens to what `opening` leads `down` to, whose walls may lead `elsewhere`
    /// as well.
    fn exits(&self, opening: &Ring, down: &Reach, elsewhere: bool) -> Vec<At> {
        let mut exits: Vec<At> = (down.rings.iter().copied())
            .filter(|ring| self.sides[ring.0].kind == Kind::Back && ring.1 > 0)
            .filter(|ring| {
                let exit = self.ring(*ring);
                let inner = match exit.against(opening) {
                    Lies::Beside => return !elsewhere,
                    Lies::Around => opening,
                    _ => exit,
                };
                !elsewhere || self.clear(inner.middle(), self.sides[ring.0].depth)
            })
            .collect();
        exits.sort_unstable();
        exits
    }

    /// The rings where the holes that come out at `exit` start, seen from `opening`. Several holes in
    /// the floor of a pocket may lead into one recess, and none when only other openings of the face
    /// lead there.
    fn tops(&self, exit: At, opening: At) -> Vec<Option<At>> {
        let reach = self.reach(self.ring(exit), |_| false);
        if reach.rings.contains(&opening) {
            return vec![Some(opening)];
        }
        let leads_down = |at: &At| {
            // What starts at the face is followed from there.
            self.sides[at.0].kind == Kind::Ledge
                && (self.reach(self.ring(*at), |_| false).rings).contains(&exit)
        };
        let above = self.above(&reach, exit, exit);
        let tops: Vec<Option<At>> = above.clone().filter(leads_down).map(Some).collect();
        if !tops.is_empty() {
            return tops;
        }
        let top = self.lowest(above);
        // One that starts at another opening is no hole of this one, and may be blind.
        let of_another =
            top.is_some_and(|at| matches!(self.sides[at.0].kind, Kind::Face | Kind::Level));
        if of_another {
            Vec::new()
        } else {
            vec![top]
        }
    }

    /// The openings of `reach` that lie higher than `from` and not beside `exit`.
    fn above<'s>(
        &'s self,
        reach: &'s Reach,
        from: At,
        exit: At,
    ) -> impl Iterator<Item = At> + Clone + 's {
        let depth = |at: At| self.sides[at.0].depth;
        (reach.rings.iter().copied())
            .filter(move |at| at.1 > 0 && depth(*at) < depth(from) - LEVEL)
            .filter(move |at| self.ring(*at).against(self.ring(exit)) != Lies::Beside)
    }

    fn lowest(&self, rings: impl Iterator<Item = At>) -> Option<At> {
        rings.max_by(|a, b| self.sides[a.0].depth.total_cmp(&self.sides[b.0].depth))
    }

    /// The hole from the ring `top` to `exit`, seen from `opening`.
    fn hole(&self, exit: At, opening: At, top: Option<At>) -> Hole {
        let mut hole = Hole {
            top: None,
            ends: vec![exit],
            between: Vec::new(),
            collars: Vec::new(),
        };
        let around = |walls: &[usize], ends: [Option<At>; 2]| {
            let rings = self.own(self.between(walls), ends.into_iter().flatten());
            (rings.into_iter()).filter(|ring| ring.against(self.ring(exit)) != Lies::Beside)
        };
        let depth = |at: At| self.sides[at.0].depth;

        let mut from = exit;
        loop {
            let reach = self.reach(self.ring(from), |_| false);
            let up = if from == exit {
                top
            } else if reach.rings.contains(&opening) {
                Some(opening)
            } else {
                self.lowest(self.above(&reach, from, exit))
            };
            if up.is_none() && from != exit {
                // The top of an island, whose sides lead down again.
                break;
            }
            hole.between.extend(around(&reach.walls, [Some(from), up]));
            if from != exit {
                let inner = (from.0, 1);
                hole.ends.extend([inner, from]);
                hole.collars.push(from.0);
            }
            hole.top = up;
            match up {
                Some(up) if up != opening && self.is_collar(up.0) => from = (up.0, 0),
                _ => break,
            }
        }

        // Down the counterbore of the other side, as long as it comes out again.
        let mut from = exit;
        let mut passed = Vec::new();
        let mut between = Vec::new();
        while self.is_collar(from.0) {
            from.1 = 1 - from.1;
            passed.push(from);
            let reach = self.reach(self.ring(from), |_| false);
            let below = (reach.rings.into_iter())
                .filter(|at| depth(*at) > depth(from) + LEVEL)
                .min_by(|a, b| depth(*a).total_cmp(&depth(*b)));
            between.extend(around(&reach.walls, [Some(from), below]));
            let Some(below) = below else {
                break;
            };
            from = below;
            passed.push(from);
            if self.sides[from.0].kind == Kind::Back && from.1 > 0 {
                hole.ends.append(&mut passed);
                hole.between.append(&mut between);
            }
        }
        hole
    }

    /// Those of the outlines `between` walls that run around the hole ending at `ends`. A bore from
    /// the side leads its walls on to others.
    fn own(&self, mut between: Vec<(f64, Ring)>, ends: impl Iterator<Item = At>) -> Vec<Ring> {
        let walls = |edge: &u64| self.walls_at.get(edge).into_iter().flatten().copied();
        let edges = ends.flat_map(|end| &self.ring(end).edges);
        let mut own: HashSet<usize> = edges.flat_map(walls).collect();
        let mut rings = Vec::new();
        while let Some(next) = (between.iter()).position(|(_, ring)| {
            ring.edges
                .iter()
                .flat_map(walls)
                .any(|wall| own.contains(&wall))
        }) {
            let (_, ring) = between.swap_remove(next);
            own.extend(ring.edges.iter().flat_map(walls));
            rings.push(ring);
        }
        rings
    }

    /// Whether a side is nothing but a ring between two circles around one center.
    fn is_collar(&self, side: usize) -> bool {
        let [outer, inner] = self.sides[side].rings.as_slice() else {
            return false;
        };
        let circles = outer.circle().zip(inner.circle());
        circles.is_some_and(|((a, _), (b, _))| apart(a, b) < JOIN)
    }

    /// The narrowest outline of `hole`, which starts at the ring `top`, or that ring when the hole
    /// comes out beside it.
    fn narrowest(&self, hole: &Hole, top: Option<At>, found: &mut Openings) -> Cut {
        let top = top.map(|top| self.ring(top));
        if let Some(top) = top {
            let exit = self.ring(hole.ends[0]);
            if matches!(exit.against(top), Lies::Across | Lies::Beside) {
                found.slanted += 1;
                return Cut {
                    ring: top.clone(),
                    end: None,
                };
            }
        }
        // The one of the face first, as equal ones may be sampled in other places.
        let all: Vec<&Ring> = (top.into_iter())
            .chain(hole.ends.iter().map(|at| self.ring(*at)))
            .chain(&hole.between)
            .collect();
        let narrowest = all[1..].iter().fold(all[0], |least, ring| {
            if ring.against(least) == Lies::Inside {
                ring
            } else {
                least
            }
        });
        if (all.iter()).any(|ring| narrowest.against(ring) == Lies::Inside) {
            found.narrowed += 1;
        }
        let ends = hole.ends.iter().map(|at| &self.sides[at.0]);
        Cut {
            ring: narrowest.clone(),
            end: ends
                .filter(|side| side.kind == Kind::Back)
                .map(|side| side.depth)
                .max_by(f64::total_cmp),
        }
    }

    /// Counts the pockets of the other side and the holes missing in the file, all but the openings
    /// `used` already.
    fn other_side(
        &self,
        outline: &Ring,
        raised: &HashSet<At>,
        used: &HashSet<At>,
        found: &mut Openings,
    ) {
        let mut backs: Vec<(usize, &Side)> = self.of_kind(Kind::Back).collect();
        // The outermost first, so the pocket in a pocket counts with it.
        backs.sort_by(|(_, a), (_, b)| b.depth.total_cmp(&a.depth));
        let mut seen = HashSet::new();
        let mut missing: Vec<&Ring> = Vec::new();
        for (at, back) in backs {
            for opening in self.openings(at) {
                let ring = self.ring(opening);
                if used.contains(&opening)
                    || seen.contains(&opening)
                    || self.is_foot(opening)
                    || self.is_beyond(opening)
                {
                    continue;
                }
                let up = self.reach(ring, |side| {
                    side.kind == Kind::Back && side.depth < back.depth - LEVEL
                });
                let through = up.rings.iter().any(|ring| raised.contains(ring));
                // A recess around a hole of the file, like the trap of a nut.
                let recess = up.rings.iter().any(|at| at.0 == OUTLINE.0 && at.1 > 0);
                seen.extend(up.rings);
                if ring.against(outline) == Lies::Beside {
                    continue;
                }
                if through {
                    found.raised_holes += 1;
                } else if !recess && self.clear(ring.middle(), back.depth) {
                    missing.push(ring);
                } else {
                    found.others += 1;
                }
            }
        }
        // Holes in the floor of a pocket that nothing in the file goes through.
        for opening in (self.of_kind(Kind::Ledge)).flat_map(|(floor, _)| self.openings(floor)) {
            let ring = self.ring(opening);
            let holds = |pocket: &Pocket| ring.against(&pocket.ring) == Lies::Inside;
            let apart = |other: &Ring| other.against(ring) == Lies::Beside;
            if found.pockets.iter().any(holds)
                && (found.cut.iter()).all(|cut| apart(&cut.ring))
                && missing.iter().all(|other| apart(other))
                && self.clear(ring.middle(), self.depth_under(ring))
            {
                missing.push(ring);
            }
        }
        found.missing += missing.len();
    }

    /// Whether what `opening` of the other side runs around stands on that side.
    fn is_foot(&self, opening: At) -> bool {
        let depth = self.sides[opening.0].depth;
        (self.walls_of(self.ring(opening))).all(|wall| wall.depth > depth)
    }

    /// Whether `at` lies behind a gap, as on the lower flange of a channel.
    fn is_beyond(&self, at: At) -> bool {
        let (ring, end) = (self.ring(at), self.sides[at.0].depth);
        let near = |kind| {
            self.of_kind(kind)
                .filter(move |(_, side)| {
                    side.depth < end - LEVEL && side.rings[0].holds(ring.middle())
                })
                .map(|(_, side)| side.depth)
        };
        let first = near(Kind::Back).min_by(f64::total_cmp);
        first.is_some_and(|first| near(Kind::Ledge).any(|ledge| ledge > first + LEVEL))
    }

    /// The walls that hang together with `from`, up to the flat faces they end at. Those faces
    /// that are `crossed` lead on to the walls at their other rings.
    fn reach(&self, from: &Ring, crossed: impl Fn(&Side) -> bool) -> Reach {
        let mut reach = Reach::default();
        let mut seen = HashSet::new();
        let mut next: Vec<u64> = from.edges.clone();
        while let Some(edge) = next.pop() {
            for wall in self.walls_at.get(&edge).into_iter().flatten() {
                if seen.insert(*wall) {
                    reach.walls.push(*wall);
                    next.extend(&self.walls[*wall].onward);
                }
            }
            for at in self.rings_at.get(&edge).into_iter().flatten() {
                let side = &self.sides[at.0];
                if reach.rings.insert(*at) && crossed(side) {
                    next.extend(side.rings.iter().flat_map(|ring| &ring.edges));
                }
            }
        }
        reach
    }

    /// The closed outlines the edges between `walls` make at one depth, with that depth.
    fn between(&self, walls: &[usize]) -> Vec<(f64, Ring)> {
        let mut seen = HashSet::new();
        let mut level: Vec<(f64, (Curve2, u64))> = Vec::new();
        for wall in walls.iter().map(|wall| &self.walls[*wall]) {
            for (hash, edge) in &wall.edges {
                if self.rings_at.contains_key(hash)
                    || !seen.insert(*hash)
                    || wall.face.is_seam(edge)
                {
                    continue;
                }
                let Some((_, at)) = self.marks_at[hash].first() else {
                    continue;
                };
                let marks = &self.marks_at[hash];
                let size = box_of(marks.iter().map(|(p, _)| *p)).map_or(0.0, |[a, b]| apart(a, b));
                let off = self.exact.over(size);
                if !(marks.iter()).all(|(_, depth)| (depth - at).abs() < off) {
                    continue;
                }
                if let Some(curve) = edge_curve(edge, self.frame) {
                    level.push((*at, (curve, *hash)));
                }
            }
        }
        level.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ends = |(_, (curve, _)): &(f64, (Curve2, u64))| [curve.start(), curve.end()];
        let size = box_of(level.iter().flat_map(ends)).map_or(0.0, |[a, b]| apart(a, b));
        level
            .chunk_by(|a, b| b.0 - a.0 < self.exact.over(size))
            .flat_map(|level| {
                let curves = level.iter().map(|(_, curve)| curve.clone()).collect();
                chained(curves, JOIN)
                    .into_iter()
                    .filter(|(path, _)| path.closed())
                    .map(|(path, edges)| (level[0].0, Ring::new(one_circle(path), edges)))
            })
            .collect()
    }

    /// The depth of the first flat face looking the other way under the middle of `opening`.
    fn depth_under(&self, opening: &Ring) -> f64 {
        let middle = opening.middle();
        let depth = |(_, back): (usize, &Side)| back.depth;
        let under = (self.of_kind(Kind::Back))
            .filter(|(_, back)| back.covers(middle))
            .map(depth)
            .min_by(f64::total_cmp);
        let deepest = || self.of_kind(Kind::Back).map(depth).max_by(f64::total_cmp);
        under.or_else(deepest).unwrap_or(0.0)
    }

    /// Whether nothing of the part lies between `p` on the face and the depth `to`.
    fn clear(&self, p: [f64; 2], to: f64) -> bool {
        !self.meets(p, -LEVEL, to + LEVEL)
    }

    fn lifted(&self, p: [f64; 2], depth: f64) -> Point {
        let ResolvedFrame {
            origin,
            x_axis,
            y_axis,
            normal,
        } = self.frame;
        let at = origin + x_axis * p[0] + y_axis * p[1] - normal * depth;
        Point::new(at.x, at.y, at.z)
    }
}

/// How far `p` lies below the plane of `frame`.
fn depth(frame: &ResolvedFrame, p: &Point) -> f64 {
    (frame.origin - Point3::new(p.x(), p.y(), p.z())).dot(&frame.normal)
}

fn marks_along(edge: &Edge, frame: &ResolvedFrame) -> Vec<Mark> {
    let points = edge.sample(5).into_iter().flatten();
    points
        .map(|p| (flattened(frame, &p), depth(frame, &p)))
        .collect()
}

/// Where `p` lies in the plane of `frame`.
fn flattened(frame: &ResolvedFrame, p: &Point) -> [f64; 2] {
    let p = frame.project(Point3::new(p.x(), p.y(), p.z()));
    [p.x, p.y]
}

/// Which side of the sheet the planar `face` is and how deep it lies, `None` for a wall.
fn level(face: &Face, frame: &ResolvedFrame, exact: Exact) -> Option<(Kind, f64)> {
    let facing = FaceNormal::Outward.of(face)?.dot(&frame.normal);
    if !exact.parallel(facing) {
        return None;
    }
    let plane = face.surface().as_plane()?.location();
    // The origin of a plane may lie far away from the face.
    let on = exact.angle.and_then(|_| face.centroid());
    let depth = depth(frame, &on.unwrap_or(plane));
    let kind = if facing < 0.0 {
        (depth > exact.depth).then_some(Kind::Back)?
    } else if depth.abs() <= exact.depth {
        Kind::Level
    } else {
        (depth > 0.0).then_some(Kind::Ledge)?
    };
    Some((kind, depth))
}

/// `faces` with the ones of one plane that share an edge taken together, the first one first.
fn joined(faces: &[(Kind, f64, Face)], exact: Exact) -> Vec<(Kind, f64, Vec<Face>)> {
    let mut at_edge: HashMap<u64, Vec<usize>> = HashMap::new();
    let edges: Vec<Vec<u64>> = (faces.iter().enumerate())
        .map(|(at, (.., face))| {
            let edges = face.edges();
            let edges: Vec<u64> = edges
                .map(|e| Shape::from_edge(&e).identity_hash())
                .collect();
            for edge in &edges {
                at_edge.entry(*edge).or_default().push(at);
            }
            edges
        })
        .collect();
    let one_plane = |a: usize, b: usize| {
        let back = |at: usize| faces[at].0 == Kind::Back;
        let near = || exact.angle.is_some() || (faces[a].1 - faces[b].1).abs() <= exact.depth;
        back(a) == back(b) && near()
    };
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for first in 0..faces.len() {
        if !seen.insert(first) {
            continue;
        }
        let mut group = vec![first];
        let mut next = 0;
        while let Some(&at) = group.get(next) {
            next += 1;
            for other in edges[at].iter().flat_map(|edge| &at_edge[edge]) {
                if one_plane(at, *other) && seen.insert(*other) {
                    group.push(*other);
                }
            }
        }
        groups.push(group);
    }
    let together = |group: Vec<usize>| {
        let (kind, depth, _) = faces[group[0]];
        let faces = group.iter().map(|at| faces[*at].2.clone()).collect();
        (kind, depth, faces)
    };
    groups.into_iter().map(together).collect()
}

/// The outline of the planar `faces`, which share edges, and then their openings, seen in `frame`.
fn rings(faces: &[Face], frame: &ResolvedFrame) -> Result<Vec<Ring>, FlatError> {
    let mut wires = Vec::new();
    let mut uses: HashMap<u64, usize> = HashMap::new();
    for face in faces {
        face.surface().as_plane().ok_or(FlatError::Curved)?;
        for wire in Shape::from_face(face).children() {
            let mut curves = Vec::new();
            for edge in wire.edges() {
                // An edge the face lies on both sides of bounds nothing.
                if face.is_seam(&edge) {
                    continue;
                }
                let curve = edge_curve(&edge, frame).ok_or(FlatError::Edge)?;
                let edge = Shape::from_edge(&edge).identity_hash();
                *uses.entry(edge).or_default() += 1;
                curves.push((curve, edge));
            }
            wires.push(curves);
        }
    }
    // The wires of several faces join where the edges between them are gone.
    let shares = |wire: &Vec<(Curve2, u64)>| wire.iter().any(|(_, edge)| uses[edge] > 1);
    let (split, mut wires): (Vec<_>, Vec<_>) = wires.into_iter().partition(shares);
    let split = split.into_iter().flatten();
    wires.push(split.filter(|(_, edge)| uses[edge] == 1).collect());
    let mut rings: Vec<Ring> = (wires.into_iter())
        .flat_map(|curves| chained(curves, JOIN))
        .map(|(path, edges)| Ring::new(one_circle(path), edges))
        .collect();
    rings.sort_by(|a, b| b.area().total_cmp(&a.area()));
    let outline = rings.first_mut().ok_or(FlatError::Edge)?;
    if outline.path.area() < 0.0 {
        outline.path = std::mem::take(&mut outline.path).reversed();
    }
    Ok(rings)
}

/// A circle for a `path` of arcs that make up one.
pub(super) fn one_circle(path: Path2) -> Path2 {
    let Some(&Curve2::Arc {
        center,
        radius,
        start,
        ..
    }) = path.curves.first()
    else {
        return path;
    };
    let mut turned = 0.0;
    for curve in &path.curves {
        match curve {
            Curve2::Arc {
                center: c,
                radius: r,
                sweep,
                ..
            } if apart(center, *c) < LEVEL && (radius - r).abs() < LEVEL => turned += sweep,
            _ => return path,
        }
    }
    if path.curves.len() < 2 || (turned.abs() - TAU).abs() > 1e-6 {
        return path;
    }
    Path2 {
        curves: vec![Curve2::Arc {
            center,
            radius,
            start,
            sweep: TAU,
        }],
    }
}

/// `edge` in `frame`, running the way it is oriented. Taken out of its face that is the way the
/// boundary of the face does.
pub(super) fn edge_curve(edge: &Edge, frame: &ResolvedFrame) -> Option<Curve2> {
    let flat = |p: [f64; 3]| {
        let p = frame.project(Point3::from(p));
        [p.x, p.y]
    };
    let sample = |count: usize| -> Option<Vec<[f64; 2]>> {
        let points = edge.sample(count)?;
        Some(points.iter().map(|p| flat([p.x(), p.y(), p.z()])).collect())
    };
    let (start, end) = edge.ends()?;
    let (start, end) = (flat(start), flat(end));
    if edge.is_line() {
        return Some(Curve2::Line([start, end]));
    }
    if let (Some(axis), Some(radius)) = (edge.circle_axis(), edge.circle_radius()) {
        let at = axis.location();
        let center = flat([at.x(), at.y(), at.z()]);
        let middle = sample(3)?[1];
        let from = angle(center, start);
        let turn = |to| (angle(center, to) - from).rem_euclid(TAU);
        let sweep = if apart(start, end) < LEVEL && apart(start, middle) > LEVEL {
            TAU
        } else if turn(middle) <= turn(end) {
            turn(end)
        } else {
            turn(end) - TAU
        };
        return Some(Curve2::Arc {
            center,
            radius,
            start: from,
            sweep,
        });
    }
    // Leave room for meeting the vertices of the edge and joining its neighbors.
    let chords = edge
        .spline_chords((-2.0_f64).mul_add(JOIN, CURVE_TOLERANCE))
        .ok()?;
    if chords.is_empty() {
        return sampled(sample, start, end);
    }
    let mut points: Vec<_> = chords.into_iter().map(flat).collect();
    let last = points.len() - 1;
    if apart(points[0], start) > apart(points[last], start) {
        points.reverse();
    }
    // An imported corner may lie off the ends of its edges, which all move onto it.
    points[0] = start;
    points[last] = end;
    Some(line_or_polyline(points))
}

/// A line where all of `points` lie on one, as many programs write a straight edge as a spline.
fn line_or_polyline(points: Vec<[f64; 2]>) -> Curve2 {
    let (start, end) = (points[0], points[points.len() - 1]);
    let straight =
        apart(start, end) > LEVEL && points.iter().all(|p| to_segment(*p, start, end) < LEVEL);
    if straight {
        Curve2::Line([start, end])
    } else {
        Curve2::Polyline(points)
    }
}

/// The curve `sample` gives any number of points of, as lines from `start` to `end`.
pub(super) fn sampled(
    sample: impl Fn(usize) -> Option<Vec<[f64; 2]>>,
    start: [f64; 2],
    end: [f64; 2],
) -> Option<Curve2> {
    /// Points looked at between two ends of a line.
    const BETWEEN: usize = 8;
    const MOST: usize = 1 << 13;
    let mut lines = 2;
    loop {
        let all = sample(lines * BETWEEN + 1)?;
        let off = all
            .windows(BETWEEN + 1)
            .step_by(BETWEEN)
            .flat_map(|piece| {
                piece
                    .iter()
                    .map(|p| to_segment(*p, piece[0], piece[BETWEEN]))
            })
            .fold(0.0, f64::max);
        if off > 0.9 * CURVE_TOLERANCE {
            if lines >= MOST {
                return None;
            }
            lines *= 2;
            continue;
        }
        let mut points: Vec<[f64; 2]> = all.into_iter().step_by(BETWEEN).collect();
        if apart(points[0], start) > apart(points[points.len() - 1], start) {
            points.reverse();
        }
        points[0] = start;
        let last = points.len() - 1;
        points[last] = end;
        return Some(line_or_polyline(points));
    }
}

/// The point `along` a line, from 0 at its start to 1 at its end.
fn between([a, b]: [[f64; 2]; 2], along: f64) -> [f64; 2] {
    [0, 1].map(|axis| (b[axis] - a[axis]).mul_add(along, a[axis]))
}

pub(super) fn segments_cross(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    // How far `r` lies off the line through `p` and `q`. On it the sign would be chance.
    let side = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        let along = [q[0] - p[0], q[1] - p[1]];
        let off = cross(along, [r[0] - p[0], r[1] - p[1]]);
        if off.abs() > LEVEL * along[0].hypot(along[1]) {
            off
        } else {
            0.0
        }
    };
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}
