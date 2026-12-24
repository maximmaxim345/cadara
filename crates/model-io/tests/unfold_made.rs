//! Sheets folded from random numbers, laid flat and compared with the flat sheet worked out from
//! the same numbers.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::unfold::{DoubtKind, Refused, Unfolded};
use model_io::path2::{Curve2, Path2};
use modeling_module::snap::FaceNormal;
use nalgebra::{Point2, Point3, Rotation3, Unit, Vector2, Vector3};
use occara::geom::{Axis, Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, Wire};
use std::f64::consts::{PI, TAU};

type P2 = Point2<f64>;
type P3 = Point3<f64>;

/// The gap left between what must not touch.
const GAP: f64 = 0.5;

/// Numbers that look random and are the same for a seed everywhere.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }

    #[allow(clippy::cast_precision_loss)]
    fn between(&mut self, low: f64, high: f64) -> f64 {
        let share = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        (high - low).mul_add(share, low)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn chance(&mut self, share: f64) -> bool {
        self.between(0.0, 1.0) < share
    }
}

/// A rectangle of the sheet, in the flat sheet and in the folded part.
///
/// Its corners are at 0, `size[0]` along `u`, both, and `size[1]` along `v`, and its edges go from
/// each to the next. All but the first panel hang on their last edge.
struct Panel {
    flat: P2,
    u: Vector2<f64>,
    v: Vector2<f64>,
    at: P3,
    x: Vector3<f64>,
    y: Vector3<f64>,
    /// Out of the side that `at` lies on.
    out: Vector3<f64>,
    size: [f64; 2],
    /// Into [`Made::folds`].
    tabs: [Vec<usize>; 4],
}

/// The bend to a panel narrower than the edge it hangs on.
struct Fold {
    from: usize,
    /// Where it starts, in the flat sheet and the part, with the way along the edge and away from
    /// it in both.
    flat: P2,
    along: Vector2<f64>,
    away: Vector2<f64>,
    at: P3,
    line: Vector3<f64>,
    ahead: Vector3<f64>,
    /// From where to where on the edge.
    range: [f64; 2],
    angle: f64,
    radius: f64,
    /// Towards [`Panel::out`].
    up: bool,
    /// In the flat sheet.
    length: f64,
    panel: usize,
}

/// What an opening looks like in the flat sheet.
enum Opening {
    Round(P2, f64),
    Corners([P2; 4]),
    /// Drilled at a right angle to the panel before the fold, `ahead` of the bend and `along` it.
    Drilled {
        fold: usize,
        ahead: f64,
        along: f64,
        radius: f64,
        /// The outline inside the bend goes around the one outside.
        wider: bool,
    },
}

/// What differs between two tabs that touch.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Touch {
    Angle,
    Radius,
    Way,
}

struct Made {
    thickness: f64,
    k: f64,
    panels: Vec<Panel>,
    folds: Vec<Fold>,
    openings: Vec<Opening>,
    /// What they take of the flat sheet.
    taken: Vec<[P2; 2]>,
    solid: Shape,
}

fn point(p: P3) -> Point {
    Point::new(p.x, p.y, p.z)
}

/// The prism over the flat outline through `corners`.
fn prism(corners: [P3; 4], along: Vector3<f64>) -> Shape {
    let along = Vector::new(along.x, along.y, along.z);
    face(corners).extrude(&along).unwrap()
}

fn face(corners: [P3; 4]) -> Face {
    let edges = [0, 1, 2, 3].map(|i| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        Edge::line(&point(a), &point(b)).unwrap()
    });
    let edges = edges.each_ref().map(|edge| edge as &dyn AddableToWire);
    Wire::new(&edges).unwrap().face().unwrap()
}

impl Panel {
    fn corner(&self, at: usize) -> [f64; 2] {
        let [l, w] = self.size;
        [[0.0, 0.0], [l, 0.0], [l, w], [0.0, w]][at % 4]
    }

    fn flat_at(&self, [x, y]: [f64; 2]) -> P2 {
        self.flat + self.u * x + self.v * y
    }

    fn at(&self, [x, y]: [f64; 2]) -> P3 {
        self.at + self.x * x + self.y * y
    }

    /// The length of an edge, and the way along it and away from it in `x` and `y`.
    fn edge(&self, edge: usize) -> (f64, [f64; 2], [f64; 2]) {
        let along = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
        let away = along[(edge + 3) % 4];
        (self.size[edge % 2], along[edge], away)
    }
}

impl Fold {
    fn width(&self) -> f64 {
        self.range[1] - self.range[0]
    }

    /// The axis it turns around and the way it turns.
    fn axis(&self, out: Vector3<f64>, thickness: f64) -> (P3, Unit<Vector3<f64>>) {
        let turn = Unit::new_normalize(self.ahead.cross(&out));
        if self.up {
            (self.at + out * self.radius, turn)
        } else {
            (self.at - out * (self.radius + thickness), -turn)
        }
    }

    /// Where `ahead` of the bend and `along` it lies in the flat sheet.
    fn flat_at(&self, ahead: f64, along: f64) -> P2 {
        self.flat + self.away * ahead + self.along * along
    }
}

impl Made {
    /// `None` for one that runs into itself.
    fn new(seed: u64) -> Option<Self> {
        let mut n = Numbers(seed);
        let thickness = n.between(0.5, 4.0);
        let turned = Rotation3::from_euler_angles(
            n.between(-PI, PI),
            n.between(-PI, PI),
            n.between(-PI, PI),
        );
        // Every second one is a mirrored one.
        let y = if n.chance(0.5) { 1.0 } else { -1.0 };
        let first = Panel {
            flat: P2::origin(),
            u: Vector2::x(),
            v: Vector2::y(),
            at: P3::from([0; 3].map(|_| n.between(-200.0, 200.0))),
            x: turned * Vector3::x(),
            y: turned * Vector3::y() * y,
            out: turned * Vector3::z(),
            size: [0; 2].map(|_| n.between(15.0, 60.0)),
            tabs: Default::default(),
        };
        let mut made = Self {
            thickness,
            k: n.between(0.3, 0.5),
            solid: made_of(&first, thickness),
            panels: vec![first],
            folds: Vec::new(),
            openings: Vec::new(),
            taken: Vec::new(),
        };
        let mut volume = made.solid.volume();
        let folds = 1 + n.below(6);
        for _ in 0..40 {
            if made.folds.len() == folds {
                break;
            }
            for piece in made.fold(&mut n) {
                volume += piece.volume();
                made.solid = made.solid.fuse(&piece).unwrap();
            }
        }
        if (made.solid.volume() / volume - 1.0).abs() > 1e-7 {
            return None;
        }
        for panel in 0..made.panels.len() {
            for _ in 0..n.below(3) {
                made.hole(&mut n, panel);
            }
        }
        for fold in 0..made.folds.len() {
            match n.below(5) {
                0 => made.window(&mut n, fold, false),
                1 => made.window(&mut n, fold, true),
                2 | 3 => made.drill(&mut n, fold),
                _ => {}
            }
        }
        Some(made)
    }

    /// Adds a tab to a free piece of an edge and gives its pieces of the part.
    fn fold(&mut self, n: &mut Numbers) -> Vec<Shape> {
        let from = n.below(self.panels.len());
        let edge = n.below(if from == 0 { 4 } else { 3 });
        let panel = &self.panels[from];
        let (length, ..) = panel.edge(edge);

        // A full edge, unless another bend starts at one of its corners.
        let full = |at: usize| (panel.tabs[at].iter()).map(|tab| self.folds[*tab].range);
        let last = full((edge + 3) % 4).any(|[_, b]| b > panel.size[(edge + 1) % 2] - 1e-9);
        let next = full((edge + 1) % 4).any(|[a, _]| a < 1e-9);
        let bent = from != 0;
        let low = if last || (bent && edge == 0) {
            GAP
        } else {
            0.0
        };
        let high = length
            - if next || (bent && edge == 2) {
                GAP
            } else {
                0.0
            };
        let range = if n.chance(0.4) {
            [low, high]
        } else {
            let a = n.between(GAP, length - GAP);
            [a, n.between(a, length - GAP)]
        };
        let taken = |[a, b]: [f64; 2]| range[0] < b + GAP && a < range[1] + GAP;
        if range[1] - range[0] < 3.0 || full(edge).any(taken) {
            return Vec::new();
        }
        let angle = n.between(10.0, 170.0).to_radians();
        let radius = self.thickness * n.between(0.3, 4.0);
        self.tab(n, (from, edge), range, (angle, radius, None))
    }

    /// Adds a tab at that `range` of an `edge` of the panel `from`, bent by an angle with a radius,
    /// `up` when that is given, and gives its pieces of the part.
    fn tab(
        &mut self,
        n: &mut Numbers,
        (from, edge): (usize, usize),
        range: [f64; 2],
        (angle, radius, up): (f64, f64, Option<bool>),
    ) -> Vec<Shape> {
        let panel = &self.panels[from];
        let (_, along, away) = panel.edge(edge);
        let mut start = panel.corner(edge);
        (0..2).for_each(|i| start[i] += along[i] * range[0]);
        let flat = |[x, y]: [f64; 2]| panel.u * x + panel.v * y;
        let space = |[x, y]: [f64; 2]| panel.x * x + panel.y * y;
        let fold = Fold {
            from,
            flat: panel.flat_at(start),
            along: flat(along),
            away: flat(away),
            at: panel.at(start),
            line: space(along),
            ahead: space(away),
            range,
            angle,
            radius,
            up: up.unwrap_or_else(|| n.chance(0.5)),
            length: angle * self.thickness.mul_add(self.k, radius),
            panel: self.panels.len(),
        };
        let (center, turn) = fold.axis(panel.out, self.thickness);
        let turned = Rotation3::from_axis_angle(&turn, angle);
        let next = Panel {
            flat: fold.flat_at(fold.length, 0.0),
            u: fold.away,
            v: fold.along,
            at: center + turned * (fold.at - center),
            x: turned * fold.ahead,
            y: fold.line,
            out: turned * panel.out,
            size: [n.between(4.0, 40.0), fold.width()],
            tabs: Default::default(),
        };
        let pieces = vec![
            made_of(&next, self.thickness),
            self.bent(&fold, [0.0, fold.width()], [0.0, angle], 0.0),
        ];
        self.panels[from].tabs[edge].push(self.folds.len());
        self.panels.push(next);
        self.folds.push(fold);
        pieces
    }

    /// Adds a tab right beside another, bent by another angle, with another radius or the other
    /// way, `None` when there is no room for one.
    fn touch(&mut self, n: &mut Numbers) -> Option<Touch> {
        let first = n.below(self.folds.len());
        let beside = &self.folds[first];
        let tabs = &self.panels[beside.from].tabs;
        let edge = tabs.iter().position(|tabs| tabs.contains(&first))?;
        let room = self.panels[beside.from].edge(edge).0 - GAP;
        let after = (tabs[edge].iter()).map(|tab| self.folds[*tab].range[0]);
        let after = after.filter(|start| *start > beside.range[0]);
        let room = after.fold(room, |room, start| room.min(start - GAP)) - beside.range[1];
        if room < 3.0 {
            return None;
        }
        let range = [beside.range[1], beside.range[1] + n.between(3.0, room)];
        let (mut angle, mut radius, mut up) = (beside.angle, beside.radius, beside.up);
        let touch = [Touch::Angle, Touch::Radius, Touch::Way][n.below(3)];
        match touch {
            Touch::Angle => angle *= n.between(0.2, 0.9),
            Touch::Radius => radius *= n.between(0.2, 0.9),
            Touch::Way => up = !up,
        }
        let pieces = self.tab(n, (beside.from, edge), range, (angle, radius, Some(up)));
        let volume = pieces
            .iter()
            .fold(self.solid.volume(), |all, piece| all + piece.volume());
        for piece in pieces {
            self.solid = self.solid.fuse(&piece).unwrap();
        }
        ((self.solid.volume() / volume - 1.0).abs() < 1e-7).then_some(touch)
    }

    /// The bend between two places `along` it and two `angles`, `more` thicker on both sides.
    fn bent(&self, fold: &Fold, along: [f64; 2], angles: [f64; 2], more: f64) -> Shape {
        let out = self.panels[fold.from].out;
        let (center, turn) = fold.axis(out, self.thickness);
        let turned = Rotation3::from_axis_angle(&turn, angles[0]);
        let [a, b] = along.map(|along| fold.at + fold.line * along);
        let (above, below) = (out * more, -out * (self.thickness + more));
        let corners = [a + above, b + above, b + below, a + below];
        let section = face(corners.map(|p| center + turned * (p - center)));
        let turn = Direction::new(turn.x, turn.y, turn.z).unwrap();
        let axis = Axis::new(&point(center), &turn);
        let bent = section.revolve_op(&axis, angles[1] - angles[0]);
        bent.shape().unwrap()
    }

    /// Whether the box between two corners of the flat sheet is free, which is taken then.
    fn take(&mut self, [a, b]: [P2; 2]) -> bool {
        let (low, high) = (a.inf(&b), a.sup(&b));
        let clear = |[c, d]: &[P2; 2]| (0..2).any(|i| low[i] > d[i] + GAP || c[i] > high[i] + GAP);
        let free = self.taken.iter().all(clear);
        if free {
            self.taken.push([low, high]);
        }
        free
    }

    fn cut(&mut self, tool: &Shape) {
        self.solid = self.solid.subtract(tool).unwrap();
    }

    /// A round hole in a panel, which may come close to its bends.
    fn hole(&mut self, n: &mut Numbers, panel: usize) {
        let at = &self.panels[panel];
        let [l, w] = at.size;
        let radius = n.between(0.4, l.min(w) / 3.0);
        let far = |size: f64| [radius + 0.05, size - radius - 0.05];
        let [[a, b], [c, d]] = [far(l), far(w)];
        // Next to the bend it hangs on, or anywhere.
        let x = if n.chance(0.3) { a } else { n.between(a, b) };
        let center = [x, n.between(c, d)];
        let (flat, out) = (at.flat_at(center), at.out);
        let from = at.at(center) - out * (self.thickness + 0.01);
        let corner = Vector2::repeat(radius);
        if self.take([flat - corner, flat + corner]) {
            self.drilled(from, out, radius, self.thickness + 0.02);
            self.openings.push(Opening::Round(flat, radius));
        }
    }

    fn drilled(&mut self, from: P3, along: Vector3<f64>, radius: f64, length: f64) {
        let along = Direction::new(along.x, along.y, along.z).unwrap();
        let axis = point(from).plane_axis_with(&along);
        self.cut(&Shape::cylinder(&axis, radius, length).unwrap());
    }

    /// A window with square corners within a bend, or a slot all the way over it.
    fn window(&mut self, n: &mut Numbers, fold: usize, over: bool) {
        let at = &self.folds[fold];
        let (width, out) = (at.width(), self.panels[at.from].out);
        let a = n.between(GAP, width - 2.0 * GAP);
        let along = [a, n.between(a + GAP / 2.0, width - GAP)];
        let mut angles = [0.0, at.angle];
        let (mut before, mut after) = (0.0, 0.0);
        if over {
            let edge = (self.panels[at.from].tabs.iter())
                .position(|tabs| tabs.contains(&fold))
                .unwrap();
            before = n.between(0.1, self.panels[at.from].size[(edge + 1) % 2] / 2.0);
            after = n.between(0.1, self.panels[at.panel].size[0] / 2.0);
        } else {
            angles[0] = n.between(0.02, 0.8 * at.angle);
            angles[1] = n.between(angles[0] + 0.05, at.angle - 0.02);
        }
        let ends = [
            angles[0].mul_add(at.length / at.angle, -before),
            angles[1].mul_add(at.length / at.angle, after),
        ];
        let corners = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(i, j)| at.flat_at(ends[i], along[j]));
        let more = 0.02;
        let mut tools = vec![self.bent(at, along, angles, more)];
        if over {
            let next = &self.panels[at.panel];
            let slab = |start: P3, ahead: Vector3<f64>, out: Vector3<f64>| {
                let [a, b] = along.map(|along| start + at.line * along + out * more);
                let along = -out * 2.0f64.mul_add(more, self.thickness);
                prism([a, b, b + ahead, a + ahead], along)
            };
            tools.push(slab(at.at, -at.ahead * before, out));
            tools.push(slab(next.at, next.x * after, next.out));
        }
        if self.take([corners[0], corners[2]]) {
            tools.iter().for_each(|tool| self.cut(tool));
            self.openings.push(Opening::Corners(corners));
        }
    }

    /// A hole drilled straight through the panel before the bend and over it, or beside it.
    fn drill(&mut self, n: &mut Numbers, fold: usize) {
        let at = &self.folds[fold];
        let (t, r, width) = (self.thickness, at.radius, at.width());
        let radius = n.between(0.3, (width / 3.0).min(5.0));
        let along = n.between(radius + GAP, width - radius - GAP);
        // How far ahead the drill may reach.
        let most = (at.angle - 0.05).min(1.2).sin() * r;
        let ahead = most - radius - n.between(0.0, most + radius);
        let [low, high] = [ahead - radius, ahead + radius];
        let edge = (self.panels[at.from].tabs.iter())
            .position(|tabs| tabs.contains(&fold))
            .unwrap();
        let room = self.panels[at.from].size[(edge + 1) % 2] - GAP;
        // One that hardly reaches the bend is as large on both sides.
        let wider = (high / r).asin() - (high / (r + t)).asin();
        if high < 0.05 || wider * r < 0.03 || -low > room {
            return;
        }
        // The hole is larger inside the bend. Its outside may still stick out there, as the bend
        // pulls both sides away from its start by other lengths.
        let mut out_by = 0.0f64;
        for step in 0..360 {
            let (s, c) = f64::from(step).to_radians().sin_cos();
            let x = radius.mul_add(c, ahead);
            let inside = if x > 0.0 {
                r * (x / (r + t)).asin().sin()
            } else {
                x
            };
            out_by = out_by.max((inside - ahead).hypot(radius * s) - radius);
        }
        if (0.006..0.03).contains(&out_by) {
            return;
        }
        let over = (high / r).asin() * at.length / at.angle;
        let near = low.min(0.0);
        let corners = [
            at.flat_at(near, along - radius),
            at.flat_at(over, along + radius),
        ];
        let out = self.panels[at.from].out;
        let inside = r - (r * r - high * high).sqrt();
        let [bottom, top] = if at.up {
            [-t - 0.02, inside + 0.02]
        } else {
            [-t - inside - 0.02, 0.02]
        };
        let from = at.at + at.ahead * ahead + at.line * along + out * bottom;
        if self.take(corners) {
            self.drilled(from, out, radius, top - bottom);
            self.openings.push(Opening::Drilled {
                fold,
                ahead,
                along,
                radius,
                wider: out_by < 0.01,
            });
        }
    }

    /// The outline of the flat sheet from the start of `edge` of `panel` to the end of `last`.
    fn outline(&self, panel: usize, last: usize, into: &mut Vec<P2>) {
        let at = &self.panels[panel];
        for edge in 0..=last {
            into.push(at.flat_at(at.corner(edge)));
            let mut tabs: Vec<&Fold> = at.tabs[edge].iter().map(|tab| &self.folds[*tab]).collect();
            tabs.sort_by(|a, b| a.range[0].total_cmp(&b.range[0]));
            for tab in tabs {
                into.push(tab.flat);
                self.outline(tab.panel, 2, into);
                into.push(self.panels[tab.panel].flat_at(self.panels[tab.panel].corner(3)));
                into.push(tab.flat_at(0.0, tab.width()));
            }
        }
    }

    /// The corners of the flat sheet, without the points on its straight sides.
    fn corners(&self) -> Vec<P2> {
        let mut all = Vec::new();
        self.outline(0, 3, &mut all);
        loop {
            let before = all.len();
            let mut at = 0;
            while at < all.len() {
                let (last, next) = ((at + all.len() - 1) % all.len(), (at + 1) % all.len());
                let (a, b) = (all[at] - all[last], all[next] - all[at]);
                if a.perp(&b).abs() < 1e-9 {
                    all.remove(at);
                } else {
                    at += 1;
                }
            }
            if all.len() == before {
                return all;
            }
        }
    }

    /// How deep two tabs of the flat sheet lie in one another at most, negative when all are apart.
    fn overlap(&self) -> f64 {
        let boxes: Vec<[P2; 2]> = (self.panels.iter().enumerate())
            .map(|(at, panel)| {
                let start = self.folds.iter().find(|fold| fold.panel == at);
                let start = start.map_or(panel.flat, |fold| fold.flat);
                let end = panel.flat_at(panel.size);
                [start.inf(&end), start.sup(&end)]
            })
            .collect();
        let mut most = f64::NEG_INFINITY;
        for (at, a) in boxes.iter().enumerate() {
            for (other, b) in boxes.iter().enumerate().skip(at + 1) {
                if !(self.folds.iter()).any(|fold| (fold.from, fold.panel) == (at, other)) {
                    let deep = |i: usize| a[1][i].min(b[1][i]) - a[0][i].max(b[0][i]);
                    most = most.max(deep(0).min(deep(1)));
                }
            }
        }
        most
    }

    /// The face of `panel` on the side it looks `out` of, or on the other one.
    fn base(&self, panel: usize, front: bool) -> Face {
        let at = &self.panels[panel];
        let out = if front { at.out } else { -at.out };
        let middle = at.at(at.size.map(|size| size / 2.0));
        let middle = if front {
            middle
        } else {
            middle - at.out * self.thickness
        };
        let place = |face: &Face| {
            let p = face.centroid().unwrap();
            P3::new(p.x(), p.y(), p.z())
        };
        let level = |face: &Face| {
            let own = FaceNormal::Outward.of(face);
            own.is_some_and(|own| (own - out).norm() < 1e-7)
                && (place(face) - middle).dot(&out).abs() < 1e-6
        };
        let faces = self.solid.faces().filter(level);
        let far = |face: &Face| (place(face) - middle).norm();
        faces.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap()
    }

    /// Lays it flat from a side of a panel and compares everything with the numbers.
    fn check(&self, panel: usize, front: bool) -> Result<&'static str, String> {
        let deep = self.overlap();
        if deep.abs() < 0.03 {
            return Ok("touches itself");
        }
        let base = self.base(panel, front);
        let flat = match Unfolded::of(&self.solid, Some(&base), self.k) {
            Err(error) if deep > 0.0 && error.why == Refused::Overlap => return Ok("overlaps"),
            Err(error) => return Err(format!("refused: {error}, overlap {deep}")),
            Ok(_) if deep > 0.0 => return Err(format!("laid flat with an overlap of {deep}")),
            Ok(flat) => flat,
        };
        let at = &self.panels[panel];
        // Where the panel was picked from, everything lies in its plane.
        let place = |[x, y]: [f64; 2]| {
            let frame = &flat.frame;
            let p = frame.origin + frame.x_axis * x + frame.y_axis * y - at.at;
            let off = p.dot(&at.out) + if front { 0.0 } else { self.thickness };
            assert!(off.abs() < 1e-6, "{off} out of the plane of the base");
            at.flat_at([p.dot(&at.x), p.dot(&at.y)])
        };

        let [outline, cut @ ..] = flat.flat.cut.as_slice() else {
            return Err("no outline".into());
        };
        let found = outline.curves.iter().map(|curve| place(curve.start()));
        same(&found.collect::<Vec<_>>(), &self.corners()).map_err(|e| format!("outline {e}"))?;
        if outline.area() < 0.0 {
            return Err("the outline runs clockwise".into());
        }
        if !(flat.flat.notes.is_empty() && flat.flat.pockets.is_empty()) {
            return Err(format!("notes {:?}", flat.flat.notes));
        }
        if cut.len() != self.openings.len() {
            return Err(format!("{} of {} openings", cut.len(), self.openings.len()));
        }
        let mut doubted = [0, 0];
        for (n, opening) in self.openings.iter().enumerate() {
            let found = cut.iter().map(|path| self.is(opening, path, &place, front));
            let found: Vec<Result<Option<bool>, String>> = found.collect();
            let Some(ok) = found.iter().flatten().next() else {
                return Err(format!("opening {n}: {found:?}"));
            };
            if let Some(wider) = ok {
                doubted[usize::from(*wider)] += 1;
            }
        }
        self.bends(&flat, &place, front)?;

        let mut doubts = [0, 0];
        for doubt in &flat.doubts {
            match doubt.kind {
                DoubtKind::Slanted => doubts[0] += 1,
                DoubtKind::Wider(_) => doubts[1] += 1,
                // The larger size of a drilled hole takes a little more than the drill.
                DoubtKind::Volume { told: true, .. } if doubted != [0, 0] => {}
                other => return Err(format!("doubt {other:?}")),
            }
        }
        if doubts != doubted {
            return Err(format!("doubts {:?}, not {doubted:?}", flat.doubts));
        }
        Ok("fits")
    }

    /// Whether `path` is `opening`, and whether that is given at its larger size, `None` for the
    /// same size on both sides.
    fn is(
        &self,
        opening: &Opening,
        path: &Path2,
        place: &impl Fn([f64; 2]) -> P2,
        front: bool,
    ) -> Result<Option<bool>, String> {
        match opening {
            Opening::Round(center, radius) => match path.curves[..] {
                [Curve2::Arc {
                    center: c,
                    radius: r,
                    sweep,
                    ..
                }] if (place(c) - center).norm() < 1e-6
                    && (r - radius).abs() < 1e-6
                    && (sweep.abs() - TAU).abs() < 1e-9 =>
                {
                    Ok(None)
                }
                _ => Err("not the hole".into()),
            },
            Opening::Corners(corners) => {
                let found: Vec<P2> = path.curves.iter().map(|c| place(c.start())).collect();
                same(&found, corners).map(|()| None)
            }
            Opening::Drilled {
                fold,
                ahead,
                along,
                radius,
                wider,
            } => {
                let fold = &self.folds[*fold];
                // The file has the larger one, or that of the base when neither is.
                let r = if *wider || fold.up == front {
                    fold.radius
                } else {
                    fold.radius + self.thickness
                };
                let mut reach = [f64::INFINITY, f64::NEG_INFINITY];
                for p in path.points(1e-3) {
                    let p = place(p) - fold.flat;
                    let (far, side) = (p.dot(&fold.away), p.dot(&fold.along));
                    // Back to where the drill went through the sheet.
                    let angle = far.max(0.0) * fold.angle / fold.length;
                    let through = angle.sin().mul_add(r, far.min(0.0));
                    let off = (through - ahead).hypot(side - along) - radius;
                    if off.abs() > 0.02 {
                        return Err(format!("{off} off the drill"));
                    }
                    reach = [reach[0].min(far), reach[1].max(far)];
                }
                let end = |at: f64| {
                    let over = (at.max(0.0) / r).asin() * fold.length / fold.angle;
                    over + at.min(0.0)
                };
                let ends = [end(ahead - radius), end(ahead + radius)];
                if (0..2).any(|i| (reach[i] - ends[i]).abs() > 0.02) {
                    return Err(format!("from {reach:?}, not {ends:?}"));
                }
                Ok(Some(*wider))
            }
        }
    }

    /// The angle, the radius, the direction and the line of each bend.
    fn bends(
        &self,
        flat: &Unfolded,
        place: &impl Fn([f64; 2]) -> P2,
        front: bool,
    ) -> Result<(), String> {
        if flat.bends.len() != self.folds.len() {
            let found = flat.bends.len();
            return Err(format!("{found} of {} bends", self.folds.len()));
        }
        for (n, fold) in self.folds.iter().enumerate() {
            let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
            let own = |bend: &&model_io::flat::unfold::Bend| {
                near(bend.angle, fold.angle) && near(bend.radius, fold.radius)
            };
            let Some(bend) = flat.bends.iter().find(own) else {
                return Err(format!("bend {n} is missing"));
            };
            if bend.up != (fold.up == front) {
                return Err(format!("bend {n} goes the other way"));
            }
            // Openings in the middle of the bend cut its line.
            let middle = fold.length / 2.0;
            let mut ends = vec![0.0, fold.width()];
            let mut drilled = false;
            for opening in &self.openings {
                match opening {
                    Opening::Corners(corners) => {
                        let place = |p: &P2| {
                            let p = p - fold.flat;
                            [p.dot(&fold.away), p.dot(&fold.along)]
                        };
                        let [[a, c], [b, d]] = [place(&corners[0]), place(&corners[2])];
                        if a < middle && b > middle && c > 0.0 && d < fold.width() {
                            ends.extend([c, d]);
                        }
                    }
                    Opening::Drilled { fold, .. } => drilled |= *fold == n,
                    Opening::Round(..) => {}
                }
            }
            let ends: Vec<P2> = ends
                .iter()
                .map(|along| fold.flat_at(middle, *along))
                .collect();
            let found: Vec<P2> = bend.lines.iter().flatten().map(|p| place(*p)).collect();
            if drilled {
                let on = |p: &P2| ((p - fold.flat).dot(&fold.away) - middle).abs() < 1e-6;
                if !found.iter().all(on) || !found.len().is_multiple_of(2) {
                    return Err(format!("the line of bend {n} is {found:?}"));
                }
            } else {
                same(&found, &ends).map_err(|e| format!("the line of bend {n} {e}"))?;
            }
        }
        Ok(())
    }
}

/// The piece of the part a panel is.
fn made_of(panel: &Panel, thickness: f64) -> Shape {
    let corners = [0, 1, 2, 3].map(|at| panel.at(panel.corner(at)));
    prism(corners, -panel.out * thickness)
}

/// Every one of `points` lies at one of `found`, and there are no more.
fn same(found: &[P2], points: &[P2]) -> Result<(), String> {
    let all = (points.iter()).all(|p| found.iter().any(|q| (p - q).norm() < 1e-5));
    if all && found.len() == points.len() {
        return Ok(());
    }
    Err(format!("{found:.4?}\nis not\n{points:.4?}"))
}

#[test]
fn sheets_folded_from_numbers_lie_flat_as_worked_out_from_them() {
    // From one bend to six, and every kind of opening.
    for (seed, result) in [
        (2, "fits"),
        (3, "fits"),
        (4, "fits"),
        (6, "overlaps"),
        (12, "fits"),
        (17, "fits"),
        (18, "fits"),
        (19, "fits"),
        (25, "fits"),
        (28, "fits"),
        (35, "fits"),
        (36, "fits"),
    ] {
        let made = Made::new(seed).expect("these don't run into themselves");
        for (panel, front) in [(0, true), (made.panels.len() - 1, false)] {
            assert_eq!(made.check(panel, front), Ok(result), "{seed} from {panel}");
        }
    }
}

#[test]
fn tabs_that_touch_are_refused_from_every_side() {
    for (seed, touch) in [
        (4, Touch::Angle),
        (18, Touch::Angle),
        (10, Touch::Way),
        (3, Touch::Radius),
    ] {
        let mut made = Made::new(seed).expect("these don't run into themselves");
        assert_eq!(made.touch(&mut Numbers(seed + 7000)), Some(touch));
        let last = made.folds.last().expect("the one that touches");
        for panel in [0, last.from, last.panel] {
            for front in [true, false] {
                let base = made.base(panel, front);
                let error = Unfolded::of(&made.solid, Some(&base), made.k).unwrap_err();
                let why = match touch {
                    Touch::Angle => Refused::TwoAngles,
                    // The wall of one stands on the other.
                    Touch::Radius | Touch::Way => Refused::Raised,
                };
                assert_eq!(error.why, why, "{seed} from {panel}");
            }
        }
    }
}
