//! The steps from solids to lines, in slices a caller can stop between.

use crate::axes::axes;
use crate::candidates::{Candidate, Exact};
use crate::cut::{runs, union, Cover, Occluder, Piece, Seen};
use crate::doubles::Doubles;
use crate::edges::edge;
use crate::frame::{Frame, Placed, Sheet};
use crate::grid::{Buckets, Cells};
use crate::join::Lines;
use crate::outlines::Outline;
use crate::section::{behind, contour, hatching, Corners, Section, Sweep, NEAR};
use crate::solid::{Solid, Surface};
use crate::vector::{dot, lerp, V2, V3};
use crate::{Item, LineKind, Options, Source, ViewLine};

/// How many [`Work::looks`] fit between two looks at the clock.
const CHUNK: usize = 2048;

/// A gap or a dash shorter than this, in millimeters on the model, comes from the triangles.
const DUST: f64 = 0.05;
/// What a section leaves of a line has to be longer than this.
const SPECK: f64 = 1e-3;
/// A line in more pieces than this was cut up by the triangles of one it lies on.
const CRUMBS: u32 = 8;

/// [`Work::reach`] of nothing yet.
const NO_REACH: [f64; 2] = [f64::INFINITY, f64::NEG_INFINITY];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Project,
    Occluders,
    /// Works out what the plane of a section cuts.
    Section,
    /// Counts the triangles of each cell of the grid, before the next step places them.
    Count,
    Room,
    Place,
    Edges,
    Outlines,
    Cut,
    Sort,
    Doubles,
    Lines,
    Axes,
    Done,
}

impl Step {
    const fn next(self) -> Self {
        match self {
            Self::Project => Self::Occluders,
            Self::Occluders => Self::Section,
            Self::Section => Self::Count,
            Self::Count => Self::Room,
            Self::Room => Self::Place,
            Self::Place => Self::Edges,
            Self::Edges => Self::Outlines,
            Self::Outlines => Self::Cut,
            Self::Cut => Self::Sort,
            Self::Sort => Self::Doubles,
            Self::Doubles => Self::Lines,
            Self::Lines => Self::Axes,
            Self::Axes | Self::Done => Self::Done,
        }
    }
}

/// How far a step came: the solid, its item, and a part of the item. A step over one list only counts parts.
#[derive(Debug, Clone, Copy, Default)]
struct At {
    solid: usize,
    item: usize,
    part: usize,
}

impl At {
    const fn next_solid(self) -> Self {
        Self {
            solid: self.solid + 1,
            item: 0,
            part: 0,
        }
    }

    const fn next_item(self) -> Self {
        Self {
            item: self.item + 1,
            part: 0,
            ..self
        }
    }
}

/// The cut through the solid at hand.
#[derive(Debug, Default)]
struct CutFaces {
    /// Per vertex how far it lies before the plane.
    before: Vec<f64>,
    corners: Corners,
    /// Its outline as the triangles have it.
    sides: Vec<[V2; 2]>,
    sweep: Sweep,
}

/// The lines of one view in the making.
#[derive(Debug)]
pub struct Work<'a> {
    /// Each solid with how it lies on the sheet.
    solids: Vec<(&'a Solid, Sheet)>,
    frame: Frame,
    options: Options,
    step: Step,
    at: At,
    looks: usize,
    /// Every vertex of every solid on the sheet, and where each solid's start.
    points: Vec<V3>,
    starts: Vec<usize>,
    /// Per vertex how far its normal turns to the viewer.
    facing: Vec<f64>,
    section: Option<Section>,
    /// Per solid whether the plane of the section takes something of it away.
    open: Vec<bool>,
    /// How far from the viewer and how near to them the solid being projected reaches.
    reach: [f64; 2],
    cut_faces: CutFaces,
    low: V2,
    high: V2,
    occluders: Vec<Occluder>,
    buckets: Buckets,
    seen: Seen,
    candidates: Vec<Candidate>,
    outline: Outline,
    /// The hidden stretches so far of the candidate being cut.
    hidden: Vec<(f64, f64)>,
    pieces: Vec<Piece>,
    doubles: Doubles,
    kept: Vec<Piece>,
    lines: Lines,
    axes: Vec<ViewLine>,
}

impl<'a> Work<'a> {
    /// The lines of `solids` seen in `frame`. The [`Source`] of a line counts the solids as they come.
    #[must_use]
    pub fn new(
        solids: impl IntoIterator<Item = Placed<'a>>,
        frame: Frame,
        options: Options,
    ) -> Self {
        let solids: Vec<(&Solid, Sheet)> = solids
            .into_iter()
            .map(|placed| (placed.solid, frame.sheet(&placed.at)))
            .collect();
        let mut starts = Vec::with_capacity(solids.len());
        let (mut count, mut triangles) = (0, 0);
        for (solid, _) in &solids {
            starts.push(count);
            count += solid.vertices.len();
            triangles += solid.triangles.len();
        }
        let none = Cells::over([0.0; 2], [1.0; 2], 1);
        Self {
            solids,
            frame,
            options,
            step: Step::Project,
            at: At::default(),
            looks: 0,
            points: Vec::with_capacity(count),
            starts,
            facing: Vec::with_capacity(count),
            section: None,
            open: Vec::new(),
            reach: NO_REACH,
            cut_faces: CutFaces::default(),
            low: [f64::INFINITY; 2],
            high: [f64::NEG_INFINITY; 2],
            // Growing it would copy all of it in one step.
            occluders: Vec::with_capacity(triangles),
            buckets: Buckets::new(none),
            seen: Seen::default(),
            candidates: Vec::new(),
            outline: Outline::default(),
            hidden: Vec::new(),
            pieces: Vec::new(),
            doubles: Doubles::new(none),
            kept: Vec::new(),
            lines: Lines::default(),
            axes: Vec::new(),
        }
    }

    /// Adds `trails`, each a line through its points in space. The solids hide what lies behind and
    /// within them.
    #[must_use]
    pub fn with_trails(mut self, trails: &[Vec<[f64; 3]>]) -> Self {
        for (number, trail) in trails.iter().enumerate() {
            let points: Vec<_> = trail.iter().map(|&at| self.frame.project(at)).collect();
            for leg in points.windows(2) {
                let candidate = Candidate {
                    points: leg.to_vec(),
                    on_mesh: Vec::new(),
                    outward: Vec::new(),
                    own: 0.0,
                    exact: Exact::Line,
                    kind: LineKind::Trail,
                    from: Source {
                        solid: u32::MAX,
                        item: Item::Trail(number as u32),
                    },
                    off: 0.0,
                };
                // One toward the viewer is a dot.
                if candidate.drawn() {
                    self.candidates.push(candidate);
                }
            }
        }
        self
    }

    /// Cuts the solids open along the plane of `section`.
    #[must_use]
    pub fn cut_open(mut self, section: Section) -> Self {
        self.section = Some(section);
        self
    }

    /// Where the plane lies that takes something of the solid `number` away.
    fn cut_at(&self, number: usize) -> Option<f64> {
        let section = self.section.as_ref()?;
        self.open[number].then_some(section.depth)
    }

    /// How many vertices, triangles, cells of the grid and segments of lines the work went over so
    /// far. It goes up by about two thousand between two times [`Self::advance`] asks whether to
    /// stop, and by more only where one line lies among many.
    /// Clearing the grid and sorting the lines, each done in one go, don't count.
    #[must_use]
    pub const fn looks(&self) -> usize {
        self.looks
    }

    /// Works until the lines are there or `enough` says so, which it is asked every fraction of a
    /// millisecond. Call it again to go on. The lines come once, a later call returns `None`.
    pub fn advance(&mut self, mut enough: impl FnMut() -> bool) -> Option<Vec<ViewLine>> {
        while self.step != Step::Done {
            let over = match self.step {
                Step::Project => self.project(),
                Step::Occluders => self.collect(),
                Step::Section => self.cut_faces(),
                Step::Count => self.count(),
                Step::Room => self.buckets.make_room(),
                Step::Place => self.place(),
                Step::Edges => self.edges(),
                Step::Outlines => self.outlines(),
                Step::Cut => self.cut(),
                Step::Sort => self.sort(),
                Step::Doubles => self.drop_doubles(),
                Step::Lines => self.write(),
                Step::Axes => self.axes(),
                Step::Done => true,
            };
            if over {
                self.step = self.step.next();
                self.at = At::default();
            }
            if self.step == Step::Done {
                let mut lines = std::mem::take(&mut self.lines).finish();
                lines.append(&mut self.axes);
                return Some(lines);
            }
            if enough() {
                return None;
            }
        }
        None
    }

    fn project(&mut self) -> bool {
        let Some((solid, sheet)) = self.solids.get(self.at.solid) else {
            return true;
        };
        let end = (self.at.part + CHUNK).min(solid.vertices.len());
        self.looks += end - self.at.part;
        for i in self.at.part..end {
            let point = sheet.project(solid.vertices[i]);
            for axis in 0..2 {
                self.low[axis] = self.low[axis].min(point[axis]);
                self.high[axis] = self.high[axis].max(point[axis]);
            }
            self.reach = [self.reach[0].min(point[2]), self.reach[1].max(point[2])];
            self.points.push(point);
            self.facing.push(dot(solid.normal(i as u32), sheet.viewer));
        }
        self.at.part = end;
        if end == solid.vertices.len() {
            let [far, near] = std::mem::replace(&mut self.reach, NO_REACH);
            self.open.push(self.section.as_ref().is_some_and(|section| {
                let is_cut = matches!(section.hatches.get(self.at.solid), Some(Some(_)));
                // One that stands whole goes all the same when all of it lies before the plane.
                let goes = is_cut || far >= section.depth - NEAR;
                goes && near > section.depth + NEAR
            }));
            self.at = self.at.next_solid();
        }
        false
    }

    fn collect(&mut self) -> bool {
        let Some(&(solid, _)) = self.solids.get(self.at.solid) else {
            return true;
        };
        let Some(face) = solid.faces.get(self.at.item) else {
            self.at = self.at.next_solid();
            return false;
        };
        let first = face.triangles.start + self.at.part;
        let end = (first + CHUNK).min(face.triangles.end);
        self.looks += end - first;
        let base = self.starts[self.at.solid] as u32;
        let depth = self.cut_at(self.at.solid);
        for corners in &solid.triangles[first..end] {
            let corners = corners.map(|i| i + base);
            if solid.closed {
                let [a, b, c] = corners.map(|i| self.points[i as usize]);
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if area <= 0.0 {
                    continue;
                }
            }
            let whole = [Some(corners), None];
            let parts = depth.map_or(whole, |depth| self.clipped(corners, depth));
            for corners in parts.into_iter().flatten() {
                self.occluders.extend(Occluder::new(
                    corners,
                    &self.points,
                    self.at.solid as u32,
                    face.off as f32,
                ));
            }
        }
        self.at.part += CHUNK;
        if end == face.triangles.end {
            self.at = self.at.next_item();
        }
        false
    }

    /// What of a triangle lies behind the plane at `depth`, with corners among the points.
    fn clipped(&mut self, corners: [u32; 3], depth: f64) -> [Option<[u32; 3]>; 2] {
        let near = corners.map(|i| self.points[i as usize][2]);
        let stays = near.map(|near| near < depth - NEAR);
        let count = stays.iter().filter(|stays| **stays).count();
        if count == 3 {
            return [Some(corners), None];
        }
        // The corner on its own side of the plane.
        let Some(lone) = (0..3)
            .find(|&i| stays[i] == (count == 1))
            .filter(|_| count > 0)
        else {
            return [None, None];
        };
        let turned = [0, 1, 2].map(|i| (lone + i) % 3);
        let [a, b, c] = turned.map(|i| corners[i]);
        let [from, ..] = turned;
        let mut crossing = |to: usize| {
            let [p, q] = [corners[from], corners[to]].map(|i| self.points[i as usize]);
            let along = (depth - near[from]) / (near[to] - near[from]);
            self.points.push(lerp(p, q, along.clamp(0.0, 1.0)));
            self.points.len() as u32 - 1
        };
        let (ab, ac) = (crossing(turned[1]), crossing(turned[2]));
        if count == 1 {
            [Some([a, ab, ac]), None]
        } else {
            [Some([ab, b, c]), Some([ab, c, ac])]
        }
    }

    /// Adds the outlines of the cuts, what fills them and their hatching.
    fn cut_faces(&mut self) -> bool {
        let number = self.at.solid;
        let Some((solid, sheet)) = self.solids.get(number) else {
            self.buckets = Buckets::new(self.cells(self.occluders.len()));
            return true;
        };
        let Some(depth) = self.cut_at(number) else {
            self.at = self.at.next_solid();
            return false;
        };
        let start = self.starts[number];
        let cut = &mut self.cut_faces;
        if self.at.item == 0 && self.at.part == 0 {
            let points = &self.points[start..start + solid.vertices.len()];
            cut.before = points.iter().map(|point| point[2] - depth).collect();
            cut.sides.clear();
            cut.corners = Corners::of(solid, sheet, depth);
            self.looks += points.len();
        }
        if let Some(face) = solid.faces.get(self.at.item) {
            let first = face.triangles.start + self.at.part;
            let end = (first + CHUNK).min(face.triangles.end);
            self.outline.feed(solid, &cut.before, first..end);
            self.looks += end - first;
            if end < face.triangles.end {
                self.at.part += CHUNK;
                return false;
            }
            let from = Source {
                solid: number as u32,
                item: Item::Cut(self.at.item as u32),
            };
            let outline = std::mem::take(&mut self.outline);
            self.looks += outline.crossings();
            let (sides, out) = (&mut cut.sides, &mut self.candidates);
            contour(
                &outline,
                face,
                from,
                (sheet, depth),
                &cut.corners,
                sides,
                out,
            );
            self.at = self.at.next_item();
            return false;
        }
        // An open body has nothing within.
        if !solid.closed || cut.sides.is_empty() {
            self.at = self.at.next_solid();
            return false;
        }
        if self.at.part == 0 {
            cut.sweep = Sweep::over(&cut.sides);
            self.at.part = 1;
        }
        let enough = self.looks + CHUNK;
        while self.looks < enough {
            let Some(looks) = cut.sweep.advance() else {
                for piece in std::mem::take(&mut cut.sweep).pieces {
                    let base = self.points.len() as u32;
                    self.points.extend(piece.map(|[x, y]| [x, y, depth]));
                    self.occluders
                        .extend([[0, 1, 2], [0, 2, 3]].iter().filter_map(|corners| {
                            let corners = corners.map(|i| base + i);
                            Occluder::new(corners, &self.points, number as u32, 0.0)
                        }));
                }
                let hatch = (self.section.as_ref())
                    .and_then(|section| *section.hatches.get(number)?)
                    .map(|hatch| hatching(&cut.sides, hatch, depth, number as u32));
                self.candidates.extend(hatch.into_iter().flatten());
                self.at = self.at.next_solid();
                return false;
            };
            self.looks += looks;
        }
        false
    }

    fn corners(&self, occluder: usize) -> [V2; 3] {
        self.occluders[occluder].corners.map(|i| {
            let p = self.points[i as usize];
            [p[0], p[1]]
        })
    }

    fn cells(&self, count: usize) -> Cells {
        if self.points.is_empty() {
            return Cells::over([0.0; 2], [1.0; 2], 1);
        }
        Cells::over(self.low, self.high, count.clamp(64, 1 << 22))
    }

    fn count(&mut self) -> bool {
        let enough = self.looks + CHUNK;
        while self.at.part < self.occluders.len() && self.looks < enough {
            let corners = self.corners(self.at.part);
            self.looks += self.buckets.count(&corners);
            self.at.part += 1;
        }
        // Yield after the last count so a caller can check the work done
        // before the grid reserves space for all those entries.
        self.at.part == self.occluders.len()
    }

    fn place(&mut self) -> bool {
        let enough = self.looks + CHUNK;
        while self.at.part < self.occluders.len() && self.looks < enough {
            let corners = self.corners(self.at.part);
            self.looks += self.buckets.place(&corners, self.at.part as u32);
            self.at.part += 1;
        }
        let last = self.at.part == self.occluders.len();
        if last {
            self.seen = Seen::over(self.occluders.len());
        }
        last
    }

    fn edges(&mut self) -> bool {
        let Some((solid, sheet)) = self.solids.get(self.at.solid) else {
            return true;
        };
        let enough = self.looks + CHUNK;
        while self.at.item < solid.edges.len() && self.looks < enough {
            let from = Source {
                solid: self.at.solid as u32,
                item: Item::Edge(self.at.item as u32),
            };
            let (number, smooth) = (self.at.item, self.options.smooth);
            edge(solid, from, number, sheet, smooth, &mut self.candidates);
            self.looks += solid.edges[number].points.len() * solid.edges[number].finer;
            self.at.item += 1;
        }
        if self.at.item == solid.edges.len() {
            self.at = self.at.next_solid();
        }
        false
    }

    fn outlines(&mut self) -> bool {
        let Some((solid, sheet)) = self.solids.get(self.at.solid) else {
            return true;
        };
        let Some(face) = solid.faces.get(self.at.item) else {
            self.at = self.at.next_solid();
            return false;
        };
        if face.surface != Surface::Plane {
            let first = face.triangles.start + self.at.part;
            let end = (first + CHUNK).min(face.triangles.end);
            let start = self.starts[self.at.solid];
            let facing = &self.facing[start..start + solid.vertices.len()];
            self.outline.feed(solid, facing, first..end);
            self.looks += end - first;
            if end < face.triangles.end {
                self.at.part += CHUNK;
                return false;
            }
            let from = Source {
                solid: self.at.solid as u32,
                item: Item::Face(self.at.item as u32),
            };
            let outline = std::mem::take(&mut self.outline);
            self.looks += outline.crossings();
            outline.finish(face, from, sheet, &mut self.candidates);
        }
        self.at = self.at.next_item();
        false
    }

    /// Cuts the candidate `at.item` from its segment `at.part` on.
    fn cut(&mut self) -> bool {
        let Some(candidate) = self.candidates.get(self.at.item) else {
            return true;
        };
        let cover = Cover {
            triangles: &self.occluders,
            points: &self.points,
            buckets: &self.buckets,
        };
        let enough = self.looks + CHUNK;
        let mut spans = Vec::new();
        while self.at.part < candidate.segments() && self.looks < enough {
            self.looks += 1 + cover.hides(candidate, self.at.part, &mut self.seen, &mut spans);
            union(&mut spans);
            let index = self.at.part as f64;
            self.hidden
                .extend(spans.iter().map(|&(a, b)| (index + a, index + b)));
            spans.clear();
            self.at.part += 1;
        }
        if self.at.part < candidate.segments() {
            return false;
        }
        union(&mut self.hidden);
        let (number, dashed) = (self.at.item as u32, self.options.hidden);
        let pieces = (runs(candidate, &self.hidden, DUST).into_iter())
            .filter(|&(_, _, hidden)| dashed || !hidden)
            .map(|(from, to, hidden)| Piece {
                candidate: number,
                from,
                to,
                hidden,
            });
        let plane = (self.section.as_ref())
            .filter(|_| match candidate.from.item {
                Item::Cut(_) | Item::Hatch => false,
                Item::Trail(_) => true,
                Item::Edge(_) | Item::Face(_) => self.open[candidate.from.solid as usize],
            })
            .map(|section| section.depth);
        if let Some(depth) = plane {
            let kept = behind(candidate, depth);
            self.pieces.extend(pieces.flat_map(|piece| {
                kept.iter().filter_map(move |&(from, to)| {
                    let (from, to) = (piece.from.max(from), piece.to.min(to));
                    (candidate.length(from, to) > SPECK).then_some(Piece { from, to, ..piece })
                })
            }));
        } else {
            self.pieces.extend(pieces);
        }
        self.hidden.clear();
        self.at = self.at.next_item();
        false
    }

    /// Puts first what stays where two lines lie on each other.
    fn sort(&mut self) -> bool {
        let candidates = &self.candidates;
        // Rims as wide as each other hide each other in turns where their triangles stand turned.
        // One that is whole there is the one to draw.
        let mut pieces = vec![[0_u32; 2]; candidates.len()];
        for piece in &self.pieces {
            pieces[piece.candidate as usize][usize::from(piece.hidden)] += 1;
        }
        self.pieces.sort_by_key(|piece| {
            let number = piece.candidate as usize;
            let kind = candidates[number].kind;
            let crumbs = pieces[number][usize::from(piece.hidden)] > CRUMBS;
            (piece.hidden, kind, crumbs, piece.candidate)
        });
        // The triangles are no longer needed.
        self.buckets = Buckets::new(self.cells(0));
        self.seen = Seen::default();
        self.occluders = Vec::new();
        let segments: usize = self.candidates.iter().map(Candidate::segments).sum();
        self.doubles = Doubles::new(self.cells(2 * segments));
        true
    }

    fn drop_doubles(&mut self) -> bool {
        let enough = self.looks + CHUNK;
        while self.at.part < self.pieces.len() && self.looks < enough {
            let piece = self.pieces[self.at.part];
            let before = self.doubles.looks;
            self.doubles.add(piece, &self.candidates, &mut self.kept);
            self.looks += self.doubles.looks - before;
            self.at.part += 1;
        }
        self.at.part == self.pieces.len()
    }

    fn write(&mut self) -> bool {
        let enough = self.looks + CHUNK;
        while self.at.part < self.kept.len() && self.looks < enough {
            let piece = self.kept[self.at.part];
            let candidate = &self.candidates[piece.candidate as usize];
            self.lines.add(piece, candidate);
            self.looks += candidate.stretch(piece.from, piece.to).count();
            self.at.part += 1;
        }
        self.at.part == self.kept.len()
    }

    fn axes(&mut self) -> bool {
        let Some((solid, sheet)) = self.solids.get(self.at.solid).filter(|_| self.options.axes)
        else {
            return true;
        };
        let number = self.at.solid as u32;
        let depth = self.cut_at(self.at.solid);
        self.axes.extend(axes(solid, number, sheet, depth));
        self.looks += solid.triangles.len();
        self.at = self.at.next_solid();
        false
    }
}
