//! Picks of edges and faces whose sketch line was deleted and drawn again another way. One saved
//! before picks knew their place is still repaired as it was.

use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::flange::Flange;
use modeling_module::operation::gear::{Gear, GearCenter};
use modeling_module::operation::hole::{Hole, HoleTip};
use modeling_module::operation::lid::Lid;
use modeling_module::operation::loft::Loft;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::step_error::{ConvertError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::{Edge, Face, Shape};
use sketch_solver::math::hypot;
use uuid::Uuid;

mod common;
use common::add;
use common::hollow::{converted, shell, DOWN, UP};

const SKETCH: u128 = 100;
const EXTRUDE: u128 = 200;
const STEP: u128 = 300;
/// The first ids of the corners and the lines of the profile, and of those drawn again.
const CORNERS: u128 = 1000;
const LINES: u128 = 2000;
const NEW_CORNERS: u128 = 3000;
const NEW_LINES: u128 = 4000;

type At = (f64, f64);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const fn line(from: u128, to: u128) -> SketchEntity {
    SketchEntity::Line {
        start: Uuid::from_u128(from),
        end: Uuid::from_u128(to),
    }
}

fn point((x, y): At) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

/// The profile through `corners`.
fn outline(plane: Plane, corners: &[At]) -> Sketch {
    let n = corners.len() as u128;
    Sketch {
        plane: SketchPlane::World(plane),
        points: (0..)
            .zip(corners)
            .map(|(i, at)| (id(CORNERS + i), point(*at)))
            .collect(),
        entities: (0..n)
            .map(|i| (id(LINES + i), line(CORNERS + i, CORNERS + (i + 1) % n)))
            .collect(),
        ..Sketch::default()
    }
}

/// The profile through `corners`, picked and extruded by `depth`.
fn prism(plane: Plane, corners: &[At], depth: f64) -> PersistentData {
    extruded(outline(plane, corners), depth)
}

/// The one region of `sketch`, picked and extruded by `depth`.
fn extruded(sketch: Sketch, depth: f64) -> PersistentData {
    let region = build_profile(id(SKETCH), &sketch).regions[0].clone();
    let picked = RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe: region.probe,
        pattern: None,
        accepted: Vec::new(),
        must_keep_half: true,
        whole_sketch: false,
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(SKETCH),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::Regions(vec![picked]),
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

/// Applies `changes` to the sketch.
fn edit(pd: &mut PersistentData, changes: Vec<SketchChange>) {
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
}

/// Deletes the line after corner `side` of `n` and draws an arc around `center` in its place.
fn redraw_as_arc(pd: &mut PersistentData, side: u128, n: u128, center: At) {
    let changes = vec![
        SketchChange::DeleteEntity {
            id: id(LINES + side),
        },
        SketchChange::AddPoint {
            id: id(NEW_CORNERS),
            point: point(center),
        },
        SketchChange::AddEntity {
            id: id(NEW_LINES),
            entity: SketchEntity::Arc {
                center: id(NEW_CORNERS),
                start: id(CORNERS + side),
                end: id(CORNERS + (side + 1) % n),
            },
        },
    ];
    edit(pd, changes);
}

/// Deletes the line after corner `side` of `n` and draws one through `between` in its place.
fn redraw(pd: &mut PersistentData, side: u128, n: u128, between: &[At]) {
    let mut changes = vec![SketchChange::DeleteEntity {
        id: id(LINES + side),
    }];
    let mut last = CORNERS + side;
    for (i, at) in (0..).zip(between) {
        changes.push(SketchChange::AddPoint {
            id: id(NEW_CORNERS + i),
            point: point(*at),
        });
        changes.push(SketchChange::AddEntity {
            id: id(NEW_LINES + i),
            entity: line(last, NEW_CORNERS + i),
        });
        last = NEW_CORNERS + i;
    }
    changes.push(SketchChange::AddEntity {
        id: id(NEW_LINES + between.len() as u128),
        entity: line(last, CORNERS + (side + 1) % n),
    });
    edit(pd, changes);
}

/// A repeatable source of random numbers.
struct Dice(u64);

impl Dice {
    const fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    /// A whole number in `low..high`.
    const fn below(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low)
    }

    /// A length from `low` to `high` in steps of 0.5 mm.
    #[allow(clippy::cast_precision_loss, reason = "small numbers")]
    const fn mm(&mut self, low: u64, high: u64) -> f64 {
        self.below(2 * low, 2 * high + 1) as f64 / 2.0
    }
}

/// A profile drawn counterclockwise, with one of its sides redrawn.
struct Case {
    plane: Plane,
    /// The profile the picks were made on.
    picked: Vec<At>,
    /// The profile with its side moved since, or the same.
    before: Vec<At>,
    after: Vec<At>,
    /// The corners drawn between the ends of the side.
    between: Vec<At>,
    /// The center of the arc drawn in place of the side.
    arc: Option<At>,
    side: usize,
    depth: f64,
}

/// The outline of a U with walls of `t`.
fn channel(w: f64, h: f64, t: f64) -> Vec<At> {
    vec![
        (0.0, 0.0),
        (w, 0.0),
        (w, h),
        (w - t, h),
        (w - t, t),
        (t, t),
        (t, h),
        (0.0, h),
    ]
}

/// A random case, with its side moved between the picks and the redraw when `resized`.
fn case(dice: &mut Dice, resized: bool) -> Case {
    let (w, h, t) = (dice.mm(30, 90), dice.mm(24, 60), dice.mm(6, 10));
    let shape = dice.below(0, 4);
    let narrow = shape == 3;
    let (plane, picked) = match shape {
        0 => (Plane::XY, vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]),
        1 => (
            Plane::XZ,
            vec![(0.0, 0.0), (w, 0.0), (w, t), (t, t), (t, h), (0.0, h)],
        ),
        2 => (Plane::XZ, channel(w, h, t)),
        _ => {
            let plane = [Plane::XY, Plane::XZ][usize::try_from(dice.below(0, 2)).unwrap()];
            let outline = channel(dice.mm(10, 20), dice.mm(10, 100), dice.mm(2, 3));
            (plane, outline)
        }
    };
    let n = picked.len();
    let side = usize::try_from(dice.next()).unwrap() % n;
    // A step shorter than the thinnest wall and the narrowest gap.
    let step = |dice: &mut Dice| {
        if narrow {
            dice.mm(2, 3) / 4.0
        } else {
            dice.mm(2, 5)
        }
    };
    let ends = |outline: &[At]| (outline[side], outline[(side + 1) % n]);
    let on = |(from, to): (At, At), s: f64, out: f64| {
        let along = direction((from, to));
        let length = hypot(to.0 - from.0, to.1 - from.1);
        (
            from.0 + along.0 * s * length + along.1 * out,
            from.1 + along.1 * s * length - along.0 * out,
        )
    };
    let mut before = picked.clone();
    let (mut moved, mut out) = (0.0, 0.0);
    if resized {
        moved = step(dice);
        out = if dice.below(0, 2) == 0 { moved } else { -moved };
        before[side] = on(ends(&picked), 0.0, out);
        before[(side + 1) % n] = on(ends(&picked), 1.0, out);
    }
    let on = |s, out| on(ends(&before), s, out);
    // Half of the notches reach back to where the moved side was.
    let deep = if resized && dice.below(0, 2) == 0 {
        moved
    } else {
        step(dice)
    };
    let (a, b) = (dice.mm(1, 4) / 10.0, dice.mm(6, 9) / 10.0);
    let mut after = before.clone();
    let mut arc = None;
    let (from, to) = ends(&before);
    let length = hypot(to.0 - from.0, to.1 - from.1);
    // The walls of a gap have no room to bulge or tilt into it.
    let in_gap = n == 8 && (side == 3 || side == 5);
    let between = match dice.below(0, 11) {
        0 => vec![],
        1 => vec![on(a, 0.0)],
        2 => vec![on(a, 0.0), on(a, -deep), on(b, -deep), on(b, 0.0)],
        // A boss reaching to where the side was looks like a side cut at both corners.
        3 if !(resized && deep + out == 0.0) => {
            vec![on(a, 0.0), on(a, deep), on(b, deep), on(b, 0.0)]
        }
        4 => vec![on(a, 0.0), on(a, -deep)],
        5 => vec![on(0.05, -deep), on(0.95, -deep)],
        6 => {
            let out = if dice.below(0, 2) == 0 { deep } else { -deep };
            after[side] = on(0.0, out);
            after[(side + 1) % n] = on(1.0, out);
            vec![]
        }
        7 if !in_gap => {
            // Two thirds of a right angle between the ends of the arc.
            let half = std::f64::consts::PI / 6.0;
            let radius = length / 2.0 / sketch_solver::math::sin(half);
            arc = Some(on(0.5, -radius * sketch_solver::math::cos(half)));
            vec![]
        }
        8 if !in_gap => {
            // Tilted by 15 degrees.
            after[side] = on(0.0, 0.268 * length);
            vec![]
        }
        // Both corners cut, which after a resize looks like a boss on a side moved less.
        9 if !resized => {
            after[side] = on(0.0, -deep);
            after[(side + 1) % n] = on(1.0, -deep);
            vec![on(a, -deep), on(a, 0.0), on(b, 0.0), on(b, -deep)]
        }
        _ => {
            after[side] = on(0.0, deep);
            vec![]
        }
    };
    Case {
        plane,
        picked,
        before,
        after,
        between,
        arc,
        side,
        depth: dice.mm(10, if narrow { 100 } else { 50 }),
    }
}

impl Case {
    fn drawn(&self) -> PersistentData {
        prism(self.plane, &self.picked, self.depth)
    }

    fn redraw(&self, pd: &mut PersistentData) {
        let (side, n) = (self.side as u128, self.before.len() as u128);
        move_corners(pd, &self.picked, &self.before);
        match self.arc {
            Some(center) => redraw_as_arc(pd, side, n, center),
            None => redraw(pd, side, n, &self.between),
        }
        move_corners(pd, &self.before, &self.after);
    }

    /// Where a point lies in the sketch plane, and how far along the extrusion.
    fn flat(&self, [x, y, z]: [f64; 3]) -> (At, f64) {
        match self.plane {
            Plane::XY => ((x, y), z),
            _ => ((x, z), -y),
        }
    }

    fn space(&self, (x, y): At, along: f64) -> [f64; 3] {
        match self.plane {
            Plane::XY => [x, y, along],
            _ => [x, -along, y],
        }
    }

    fn old_side(&self) -> (At, At) {
        let n = self.before.len();
        (self.before[self.side], self.before[(self.side + 1) % n])
    }

    /// The lines drawn in place of the side, in the order of the profile.
    fn new_sides(&self) -> Vec<(At, At)> {
        if self.arc.is_some() {
            return Vec::new();
        }
        let n = self.after.len();
        let mut through = vec![self.after[self.side]];
        through.extend(&self.between);
        through.push(self.after[(self.side + 1) % n]);
        through.windows(2).map(|w| (w[0], w[1])).collect()
    }
}

/// Moves the corners of the profile `was` to those of `is`.
fn move_corners(pd: &mut PersistentData, was: &[At], is: &[At]) {
    let moved = (0..).zip(was.iter().zip(is)).filter(|(_, (a, b))| a != b);
    let changes = moved.map(|(i, (_, to))| SketchChange::MovePoint {
        id: id(CORNERS + i),
        pos: Point2D::new(to.0, to.1),
    });
    edit(pd, changes.collect());
}

fn direction((a, b): (At, At)) -> At {
    let length = hypot(b.0 - a.0, b.1 - a.1);
    ((b.0 - a.0) / length, (b.1 - a.1) / length)
}

/// Whether two sides of a profile face alike.
fn alike(a: (At, At), b: (At, At)) -> bool {
    let (a, b) = (direction(a), direction(b));
    a.0 * b.0 + a.1 * b.1 > 0.985
}

fn is_on(at: At, side: (At, At)) -> bool {
    let ((ax, ay), (dx, dy)) = (side.0, direction(side));
    let length = hypot(side.1 .0 - ax, side.1 .1 - ay);
    let along = (at.0 - ax) * dx + (at.1 - ay) * dy;
    let off = (at.0 - ax) * dy - (at.1 - ay) * dx;
    off.abs() < 1e-6 && along > -1e-6 && along < length + 1e-6
}

#[derive(Debug, Default)]
struct Count {
    /// Every piece left where the pick lay, or an honest error when none is.
    right: u32,
    /// Lost although a piece is still there.
    lost: u32,
    /// The side it lay on was moved, and it went along.
    followed: u32,
    wrong: u32,
    cases: Vec<String>,
}

enum Verdict {
    Right,
    Lost,
    Followed,
    Wrong,
}

impl Count {
    fn add(&mut self, verdict: &Verdict, case: impl Fn() -> String) {
        match verdict {
            Verdict::Right => self.right += 1,
            Verdict::Lost => {
                self.lost += 1;
                self.cases.push(format!("lost {}", case()));
            }
            Verdict::Followed => self.followed += 1,
            Verdict::Wrong => {
                self.wrong += 1;
                self.cases.push(case());
            }
        }
    }
}

fn middle(edge: &Edge) -> [f64; 3] {
    edge.centroid_and_length().expect("a straight edge").0
}

fn edges(built: &BuiltModel) -> Vec<Edge> {
    built.shape.edges().collect()
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The same pick as projects saved it before picks knew their place, and as they are saved now.
fn picks(built: &BuiltModel, sub: &Shape) -> [TopoRef; 2] {
    let saved = built
        .names
        .reference(sub, &built.shape)
        .expect("it has a name");
    let placed = built.placing()(&saved).expect("the model has it");
    [saved, placed]
}

fn found(built: &BuiltModel, pick: &TopoRef) -> Vec<Edge> {
    let found = built.names.resolve_all(pick).into_iter();
    found.filter_map(Shape::as_edge).collect()
}

/// How `found` stands for the long edge of the redrawn side at `along`.
fn judge_long(case: &Case, now: &BuiltModel, along: f64, found: &[Edge]) -> Verdict {
    let old = case.old_side();
    let kept = |e: &Edge| {
        let (at, z) = case.flat(middle(e));
        (z - along).abs() < 1e-6 && is_on(at, old) && parts(case, e, old)
    };
    let pieces = edges(now).iter().filter(|e| kept(e)).count();
    if pieces > 0 {
        return if found.is_empty() {
            Verdict::Lost
        } else if found.len() == pieces && found.iter().all(kept) {
            Verdict::Right
        } else {
            Verdict::Wrong
        };
    }
    let [only] = found else {
        return if found.is_empty() {
            Verdict::Right
        } else {
            Verdict::Wrong
        };
    };
    let (at, z) = case.flat(middle(only));
    let moved = |new: &(At, At)| alike(*new, old) && is_on(at, *new) && parts(case, only, *new);
    if (z - along).abs() < 1e-6 && case.new_sides().iter().any(moved) {
        Verdict::Followed
    } else {
        Verdict::Wrong
    }
}

/// Whether `edge` runs along `side`.
fn parts(case: &Case, edge: &Edge, side: (At, At)) -> bool {
    let (start, end) = edge.endpoints().expect("a straight edge");
    [start.point(), end.point()]
        .iter()
        .all(|p| is_on(case.flat([p.x(), p.y(), p.z()]).0, side))
}

/// How `found` stands for the edge along the extrusion at the start of the redrawn side.
fn judge_corner(case: &Case, found: &[Edge]) -> Verdict {
    let n = case.before.len();
    let last = (case.side + n - 1) % n;
    let (old, before) = (case.old_side(), (case.before[last], case.before[case.side]));
    let mut sides = vec![(case.after[last], case.after[case.side])];
    sides.extend(case.new_sides());
    let corners: Vec<At> = sides
        .windows(2)
        .filter(|w| alike(w[0], before) && alike(w[1], old))
        .map(|w| w[1].0)
        .collect();
    let same = |a: At, b: At| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    let stays = corners.iter().any(|c| same(*c, old.0));
    match found {
        [] if stays => Verdict::Lost,
        [] => Verdict::Right,
        [only] => {
            let at = case.flat(middle(only)).0;
            if same(at, old.0) && stays {
                Verdict::Right
            } else if !stays && corners.iter().any(|c| same(*c, at)) {
                Verdict::Followed
            } else {
                Verdict::Wrong
            }
        }
        _ => Verdict::Wrong,
    }
}

/// Less than any step of a redrawn side.
const DRILLED: f64 = 0.4;

/// A hole of 0.4 mm into the face of the redrawn side at `at`.
fn hole(face: TopoRef, at: [f64; 3]) -> Hole {
    let mut hole = Hole::new(0.4);
    hole.plane = SketchPlane::Face {
        reference: Box::new(face),
        frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
    };
    hole.centers = vec![Point2D::new(0.0, 0.0)];
    hole.extent = ExtrudeExtent::Blind { depth: DRILLED };
    hole.drill.as_mut().expect("a new hole has one").tip = HoleTip::Flat;
    hole
}

/// How the hole drilled into the redrawn side `at` a point in the sketch plane stands now.
fn judge_hole(case: &Case, now: &BuiltModel, at: At) -> Verdict {
    let old = case.old_side();
    let held = |s: &(At, At)| alike(*s, old) && is_on(at, *s);
    let stays = case.new_sides().iter().any(held);
    if !now.errors.is_empty() {
        return if stays { Verdict::Lost } else { Verdict::Right };
    }
    let wall = now.shape.faces().find_map(|f| {
        let name = now.names.name_of(&Shape::from_face(&f))?;
        (name.step == id(STEP)).then(|| f.cylinder_span())?
    });
    let Some(wall) = wall else {
        return Verdict::Wrong;
    };
    let ends = [wall.start, wall.end].map(|end| case.flat(end).0);
    let starts_on = |s: &(At, At)| alike(*s, old) && ends.iter().any(|end| is_on(*end, *s));
    match (starts_on(&old), case.new_sides().iter().any(starts_on)) {
        (true, true) => Verdict::Right,
        (false, true) if !stays => Verdict::Followed,
        _ => Verdict::Wrong,
    }
}

/// Counts how picks of `cases` random models stand after one of their sides is redrawn, saved
/// without their place and with it.
fn sweep(cases: u32, resized: bool) -> [[Count; 2]; 3] {
    let mut counts: [[Count; 2]; 3] = Default::default();
    let mut dice = Dice(1);
    // Cases whose side was redrawn across another one, which leaves nothing to extrude.
    let mut crossed = 0;
    for n in 0..cases {
        let case = case(&mut dice, resized);
        let mut pd = case.drawn();
        let was = pd.build();
        let count = case.picked.len();
        let (from, to) = (case.picked[case.side], case.picked[(case.side + 1) % count]);
        let half = (f64::midpoint(from.0, to.0), f64::midpoint(from.1, to.1));
        let end = if dice.below(0, 2) == 0 {
            0.0
        } else {
            case.depth
        };
        let long = picks(&was, &edge_at(&was, case.space(half, end)));
        let corner = picks(&was, &edge_at(&was, case.space(from, case.depth / 2.0)));
        let s = dice.mm(1, 9) / 10.0;
        let at = |(from, to): (At, At)| {
            let along = |a: f64, b: f64| a + (b - a) * s;
            (along(from.0, to.0), along(from.1, to.1))
        };
        let (drilled, center) = (at((from, to)), at(case.old_side()));
        let face = was.shape.faces().find(|f| {
            f.centroid_and_area()
                .is_some_and(|(at, _)| near(at, case.space(half, case.depth / 2.0)))
        });
        let face = picks(&was, &Shape::from_face(&face.expect("a face lies there")));

        case.redraw(&mut pd);
        let now = pd.build();
        if !now.errors.is_empty() {
            crossed += 1;
            continue;
        }
        let shown = |what: &str| {
            let (picked, before, after) = (&case.picked, case.old_side(), case.new_sides());
            let (side, depth) = (case.side, case.depth);
            format!("{n} {what} side {side} of {picked:?} by {depth}, {before:?} now {after:?}")
        };
        for (rule, pick) in long.iter().enumerate() {
            let verdict = judge_long(&case, &now, end, &found(&now, pick));
            counts[0][rule].add(&verdict, || shown("long"));
        }
        for (rule, pick) in corner.iter().enumerate() {
            let verdict = judge_corner(&case, &found(&now, pick));
            counts[1][rule].add(&verdict, || shown("corner"));
        }
        for (rule, pick) in face.into_iter().enumerate() {
            let mut pd = pd.clone();
            let hole = hole(pick, case.space(drilled, case.depth / 2.0));
            add(&mut pd, STEP, ModelingOperation::Hole(hole));
            let verdict = judge_hole(&case, &pd.build(), center);
            counts[2][rule].add(&verdict, || shown(&format!("hole at {s}")));
        }
    }
    assert!(crossed * 50 <= cases, "{crossed} of {cases} cases crossed");
    counts
}

/// How many random models each sweep builds.
fn cases() -> u32 {
    std::env::var("CADARA_SWEEP").map_or(60, |n| n.parse().expect("a number"))
}

fn swept(resized: bool) -> [Count; 3] {
    let kinds = ["long edge", "corner edge", "hole"];
    printed(kinds, sweep(cases(), resized))
}

/// Prints `counts` of picks of each of `kinds` and hands out those of picks with a place.
fn printed<const N: usize>(kinds: [&str; N], counts: [[Count; 2]; N]) -> [Count; N] {
    let mut names = kinds.iter();
    counts.map(|both| {
        let what = names.next().expect("a name for each kind");
        for (rule, count) in ["saved", "placed"].iter().zip(&both) {
            println!(
                "{what} {rule}: right {} lost {} followed {} wrong {}",
                count.right, count.lost, count.followed, count.wrong
            );
            if *rule == "placed" {
                println!("{:#?}", count.cases);
            }
        }
        let [_, placed] = both;
        placed
    })
}

#[test]
fn a_redrawn_side_never_moves_a_pick_somewhere_else() {
    for placed in swept(false) {
        assert_eq!((placed.wrong, placed.lost), (0, 0), "{:#?}", placed.cases);
    }
}

#[test]
fn a_side_moved_and_then_redrawn_never_moves_a_pick_somewhere_else() {
    for placed in swept(true) {
        assert_eq!(placed.wrong, 0, "{:#?}", placed.cases);
        assert!(placed.lost * 5 < placed.right, "{placed:?}");
    }
}

/// A profile with straight left and right sides and arcs bulging outward in front and behind, a
/// slot when both are half circles.
#[derive(Debug, Clone, Copy)]
struct Bulged {
    front: f64,
    back: f64,
    width: f64,
    /// Half the angle each arc covers.
    half: f64,
}

/// The first id of the centers of the front and the back arc.
const CENTERS: u128 = 1100;

const fn arc(center: u128, start: u128, end: u128) -> SketchEntity {
    SketchEntity::Arc {
        center: Uuid::from_u128(center),
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    }
}

impl Bulged {
    const fn corners(&self) -> [At; 4] {
        [
            (0.0, self.front),
            (self.width, self.front),
            (self.width, self.back),
            (0.0, self.back),
        ]
    }

    /// The center and the radius of the arc covering twice `half` in front, or behind.
    fn arc(&self, behind: bool, half: f64) -> (At, f64) {
        let radius = self.width / 2.0 / sketch_solver::math::sin(half);
        let deep = radius * sketch_solver::math::cos(half);
        let y = if behind {
            self.back - deep
        } else {
            self.front + deep
        };
        ((self.width / 2.0, y), radius)
    }

    fn drawn(&self, depth: f64) -> PersistentData {
        let mut points: Vec<_> = (0..)
            .zip(self.corners())
            .map(|(i, at)| (id(CORNERS + i), point(at)))
            .collect();
        for (i, behind) in [(0, false), (1, true)] {
            points.push((id(CENTERS + i), point(self.arc(behind, self.half).0)));
        }
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points,
            entities: vec![
                (id(LINES), arc(CENTERS, CORNERS, CORNERS + 1)),
                (id(LINES + 1), line(CORNERS + 1, CORNERS + 2)),
                (id(LINES + 2), arc(CENTERS + 1, CORNERS + 2, CORNERS + 3)),
                (id(LINES + 3), line(CORNERS + 3, CORNERS)),
            ],
            ..Sketch::default()
        };
        extruded(sketch, depth)
    }
}

/// How the arc of a [`Bulged`] is drawn again.
#[derive(Debug, Clone, Copy)]
enum Again {
    Straight,
    /// As an arc covering twice this angle.
    Arc(f64),
    Inward,
    /// On the same circle but for a gap, or only its first half.
    Notched,
    Half,
}

/// Deletes the arc of `profile` in front, or behind, and draws it `again`.
fn redraw_bulge(pd: &mut PersistentData, profile: &Bulged, behind: bool, again: Again) {
    let side = if behind { 2 } else { 0 };
    let (from, to) = (CORNERS + side, CORNERS + side + 1);
    let mut changes = vec![SketchChange::DeleteEntity {
        id: id(LINES + side),
    }];
    let half = match again {
        Again::Arc(half) => half,
        _ => profile.half,
    };
    let (center, radius) = profile.arc(behind, half);
    let out = if behind { 1.0 } else { -1.0 };
    // A point of the circle at `turn` of the way from its middle to the end of the arc.
    let on = |turn: f64, radius: f64| {
        let (sin, cos) = (
            sketch_solver::math::sin(turn * half),
            sketch_solver::math::cos(turn * half),
        );
        (center.0 - out * radius * sin, center.1 + out * radius * cos)
    };
    let mut points = vec![(NEW_CORNERS, center)];
    let new = |i: u128| NEW_CORNERS + i;
    let entities = match again {
        Again::Straight => vec![line(from, to)],
        Again::Arc(_) => vec![arc(new(0), from, to)],
        Again::Inward => {
            points[0].1 .1 = 2.0 * profile.corners()[usize::from(behind) * 2].1 - center.1;
            vec![arc(new(0), to, from)]
        }
        Again::Half => {
            points.push((new(1), on(0.0, radius)));
            vec![arc(new(0), from, new(1)), line(new(1), to)]
        }
        Again::Notched => {
            let deep = radius * 0.8;
            for (i, at) in [(-0.3, radius), (-0.3, deep), (0.3, deep), (0.3, radius)]
                .into_iter()
                .enumerate()
            {
                points.push((new(1 + i as u128), on(at.0, at.1)));
            }
            vec![
                arc(new(0), from, new(1)),
                line(new(1), new(2)),
                line(new(2), new(3)),
                line(new(3), new(4)),
                arc(new(0), new(4), to),
            ]
        }
    };
    let points = points.into_iter().map(|(n, at)| SketchChange::AddPoint {
        id: id(n),
        point: point(at),
    });
    changes.extend(points);
    let entities = (0..).zip(entities);
    changes.extend(entities.map(|(i, entity)| SketchChange::AddEntity {
        id: id(NEW_LINES + i),
        entity,
    }));
    edit(pd, changes);
}

/// The center, the radius and the middle of an arc or a round face.
fn round(shape: &Shape) -> Option<(At, f64, [f64; 3])> {
    let (axis, radius, middle) = if let Some(edge) = shape.as_edge() {
        let middle = edge.centroid_and_length()?.0;
        (edge.circle_axis()?, edge.circle_radius()?, middle)
    } else {
        let face = shape.as_face()?;
        let middle = face.centroid_and_area()?.0;
        (face.revolution_axis()?, face.cylinder_radius()?, middle)
    };
    let center = axis.location();
    Some(((center.x(), center.y()), radius, middle))
}

/// How `found` stands for the round edge or face `picked` on the arc of `was`, `now` drawn `again`.
fn judge_round(
    (picked, now): (&Shape, &BuiltModel),
    (profile, behind, again): (&Bulged, bool, Again),
    found: &[&Shape],
) -> Verdict {
    let (_, _, was) = round(picked).expect("the picked side is round");
    // The arcs of the redrawn side at the height of the pick, on the circle of twice `half`.
    let lies = |shape: &Shape, half: f64| {
        let ((center, radius), Some((at, r, middle))) = (profile.arc(behind, half), round(shape))
        else {
            return false;
        };
        let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let outside = if behind {
            middle[1] > profile.back
        } else {
            middle[1] < profile.front
        };
        outside
            && same(at.0, center.0)
            && same(at.1, center.1)
            && same(r, radius)
            && same(middle[2], was[2])
    };
    let all: Vec<Shape> = if picked.as_edge().is_some() {
        now.shape.edges().map(|e| Shape::from_edge(&e)).collect()
    } else {
        now.shape.faces().map(|f| Shape::from_face(&f)).collect()
    };
    let half = match again {
        Again::Arc(half) => half,
        _ => profile.half,
    };
    let pieces = all.iter().filter(|s| lies(s, half)).count();
    let redrawn = matches!(again, Again::Arc(half) if (half - profile.half).abs() > 1e-9);
    if found.is_empty() {
        return if pieces > 0 {
            Verdict::Lost
        } else {
            Verdict::Right
        };
    }
    if found.len() != pieces || !found.iter().all(|s| lies(s, half)) {
        Verdict::Wrong
    } else if redrawn {
        Verdict::Followed
    } else {
        Verdict::Right
    }
}

/// Like [`sweep`], for the top edge and the face of an arc of random plates and slots.
fn round_sweep(cases: u32, resized: bool) -> [[Count; 2]; 2] {
    let mut counts: [[Count; 2]; 2] = Default::default();
    let mut dice = Dice(1);
    let right = std::f64::consts::PI / 2.0;
    for n in 0..cases {
        let slot = dice.below(0, 2) == 0;
        let half = if slot {
            right
        } else {
            right * dice.mm(2, 8) / 10.0
        };
        let width = if slot {
            dice.mm(6, 20)
        } else {
            dice.mm(20, 90)
        };
        let was = Bulged {
            front: 0.0,
            back: dice.mm(4, 60),
            width,
            half,
        };
        let behind = dice.below(0, 2) == 0;
        let depth = dice.mm(5, 50);
        let mut pd = was.drawn(depth);
        let built = pd.build();
        assert_eq!(built.errors, []);
        let on_side = |s: &Shape, high: f64| {
            round(s).is_some_and(|(_, _, [_, y, z])| {
                (z - high).abs() < 1e-6 && if behind { y > was.back } else { y < was.front }
            })
        };
        let mut edges = built.shape.edges().map(|e| Shape::from_edge(&e));
        let edge = edges.find(|e| on_side(e, depth));
        let mut faces = built.shape.faces().map(|f| Shape::from_face(&f));
        let face = faces.find(|f| on_side(f, depth / 2.0));
        let picked = [edge, face].map(|s| s.expect("the side has one"));

        let mut now = was;
        if resized {
            let step = dice.mm(1, 6);
            let step = if dice.below(0, 2) == 0 { step } else { -step };
            if behind {
                now.back += step.max(1.0 - was.back);
            } else {
                now.front -= step.max(1.0 - was.back);
            }
            move_corners(&mut pd, &was.corners(), &now.corners());
            let center = SketchChange::MovePoint {
                id: id(CENTERS + u128::from(behind)),
                pos: Point2D::new(now.arc(behind, half).0 .0, now.arc(behind, half).0 .1),
            };
            edit(&mut pd, vec![center]);
        }
        let again = match dice.below(0, 6) {
            0 => Again::Straight,
            1 => Again::Arc(half),
            2 => Again::Arc(right * dice.mm(2, 9) / 10.0),
            3 if !slot => Again::Inward,
            4 => Again::Notched,
            _ => Again::Half,
        };
        redraw_bulge(&mut pd, &now, behind, again);
        let drawn = pd.build();
        if !drawn.errors.is_empty() {
            continue;
        }
        for (sub, count) in picked.iter().zip(&mut counts) {
            for (pick, count) in picks(&built, sub).iter().zip(count) {
                let found = drawn.names.resolve_all(pick);
                let verdict = judge_round((sub, &drawn), (&now, behind, again), &found);
                count.add(&verdict, || {
                    format!("{n} {was:?} by {depth}, behind {behind}, now {now:?} {again:?}")
                });
            }
        }
    }
    counts
}

#[test]
fn a_redrawn_round_side_never_moves_a_pick_somewhere_else() {
    for resized in [false, true] {
        let [edge, face] = printed(["round edge", "round face"], round_sweep(cases(), resized));
        for placed in [edge, face] {
            assert_eq!(placed.wrong, 0, "{:#?}", placed.cases);
            // Each piece of an arc cut after a move bulges another way than the whole one did.
            let whole = |case: &String| !case.ends_with("Notched") && !case.ends_with("Half");
            assert_eq!(placed.cases.iter().find(|c| !resized || whole(c)), None);
        }
    }
}

/// The names of the edge and the face of the front arc of `profile`, `depth` high, as picked now.
fn front_picks(pd: &PersistentData, depth: f64) -> [TopoRef; 2] {
    let was = pd.build();
    let front = |s: &Shape, high: f64| {
        round(s).is_some_and(|(_, _, [_, y, z])| y < 0.0 && (z - high).abs() < 1e-6)
    };
    let mut edges = was.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = edges.find(|e| front(e, depth)).expect("the front has one");
    let mut faces = was.shape.faces().map(|f| Shape::from_face(&f));
    let face = faces.find(|f| front(f, depth / 2.0));
    [edge, face.expect("the front has one")].map(|sub| {
        let [_, placed] = picks(&was, &sub);
        placed
    })
}

#[test]
fn a_round_side_drawn_straight_never_moves_its_picks_to_the_other_one() {
    let plate = Bulged {
        front: 0.0,
        back: 50.0,
        width: 80.0,
        half: std::f64::consts::PI / 6.0,
    };
    let slot = Bulged {
        front: 0.0,
        back: 17.0,
        width: 8.0,
        half: std::f64::consts::PI / 2.0,
    };
    for (profile, depth) in [(plate, 10.0), (slot, 20.0)] {
        let mut pd = profile.drawn(depth);
        let picked = front_picks(&pd, depth);
        fillet(&mut pd, vec![picked[0].clone()]);
        redraw_bulge(&mut pd, &profile, false, Again::Straight);
        let now = pd.build();
        for pick in &picked {
            assert_eq!(now.names.resolve_all(pick).len(), 0, "{profile:?}");
        }
        let failed: Vec<_> = now.errors.iter().map(|e| e.step).collect();
        assert_eq!(failed, [id(STEP)]);
    }
}

#[test]
fn a_free_form_side_is_told_from_the_one_across() {
    const MIDDLE: u128 = SKETCH + 1;
    const TOP: u128 = SKETCH + 2;
    let mut pd = PersistentData::default();
    for (step, first, high, out) in [
        (SKETCH, CORNERS, 0.0, 0.0),
        (MIDDLE, CORNERS + 10, 20.0, 8.0),
        (TOP, CORNERS + 20, 40.0, 0.0),
    ] {
        let corners = [
            (0.0, -out),
            (60.0, -out),
            (60.0, 40.0 + out),
            (0.0, 40.0 + out),
        ];
        let lines = first + LINES - CORNERS;
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY).with_offset(high),
            points: (0..)
                .zip(corners)
                .map(|(i, at)| (id(first + i), point(at)))
                .collect(),
            entities: (0..4)
                .map(|i| (id(lines + i), line(first + i, first + (i + 1) % 4)))
                .collect(),
            ..Sketch::default()
        };
        add(&mut pd, step, ModelingOperation::Sketch(sketch));
    }
    let loft = Loft {
        sections: [SKETCH, MIDDLE, TOP].map(id).into(),
        mode: ExtrudeMode::Add,
        owns_faces: false,
        centerline: CurveChain::default(),
        ..Loft::default()
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Loft(loft));
    let was = pd.build();
    assert_eq!(was.errors, []);
    let mut faces = was.shape.faces();
    let middle = |f: &Face| f.centroid_and_area().map(|(at, _)| at);
    let front = faces.find(|f| f.is_spline() && middle(f).is_some_and(|at| at[1] < 0.0));
    let front = Shape::from_face(&front.expect("the front is a free form"));
    let [_, picked] = picks(&was, &front);
    redraw(&mut pd, 0, 4, &[]);
    let now = pd.build();
    assert_eq!(now.errors, []);
    let found = now.names.resolve_all(&picked);
    let faces: Vec<_> = found.iter().filter_map(|s| middle(&s.as_face()?)).collect();
    assert_eq!(faces.len(), 1);
    assert!(faces[0][1] < 0.0, "{faces:?}");
}

const PLATE: [At; 4] = [(0.0, 0.0), (80.0, 0.0), (80.0, 50.0), (0.0, 50.0)];
const HIGH: f64 = 10.0;

fn plate() -> PersistentData {
    prism(Plane::XY, &PLATE, HIGH)
}

fn edge_at(built: &BuiltModel, at: [f64; 3]) -> Shape {
    let mut edges = built.shape.edges();
    let edge = edges.find(|e| near(middle(e), at));
    Shape::from_edge(&edge.expect("an edge lies there"))
}

fn fillet(pd: &mut PersistentData, edges: Vec<TopoRef>) {
    let fillet = Fillet {
        radius: 2.0,
        target: FilletTarget::Edges(edges),
        more_sets: vec![],
        end: None,
    };
    add(pd, STEP, ModelingOperation::Fillet(fillet));
}

/// The length of the edges the fillet of 2 rounded, from what it took off `whole`.
fn rounded(built: &BuiltModel, whole: f64) -> f64 {
    (whole - built.shape.volume()) / (4.0 - std::f64::consts::PI)
}

/// The warnings of the step on the picks, the extrusion warns of its redrawn region too.
fn warnings(built: &BuiltModel) -> Vec<&str> {
    let of_step = built.warnings.iter().filter(|w| w.step == id(STEP));
    of_step.map(|w| w.message.as_str()).collect()
}

/// The front of the plate with a notch of 20 by 10 in its middle.
const NOTCH: [At; 4] = [(30.0, 0.0), (30.0, 10.0), (50.0, 10.0), (50.0, 0.0)];
const NOTCHED: f64 = (80.0 * 50.0 - 20.0 * 10.0) * HIGH;

#[test]
fn a_saved_pick_is_repaired_as_the_build_that_saved_it_did() {
    let mut pd = plate();
    let was = pd.build();
    let [saved, placed] = picks(&was, &edge_at(&was, [40.0, 0.0, HIGH]));
    redraw(&mut pd, 0, 4, &NOTCH);
    // The whole back edge stands in for the front one, 80 long.
    let mut old = pd.clone();
    fillet(&mut old, vec![saved]);
    let old = old.build();
    assert!((rounded(&old, NOTCHED) - 80.0).abs() < 0.1);
    assert_eq!(
        warnings(&old),
        ["A pick was repaired from its neighbors, check it."]
    );
    fillet(&mut pd, vec![placed]);
    let new = pd.build();
    assert!((rounded(&new, NOTCHED) - 60.0).abs() < 0.1);
    assert_eq!(
        warnings(&new),
        ["A pick was repaired from its position, check it."]
    );
}

#[test]
fn looks_right_stores_every_piece_of_a_cut_edge() {
    let mut pd = plate();
    let was = pd.build();
    let [_, front] = picks(&was, &edge_at(&was, [40.0, 0.0, HIGH]));
    let [_, back] = picks(&was, &edge_at(&was, [40.0, 50.0, HIGH]));
    fillet(&mut pd, vec![front, back.clone()]);
    redraw(&mut pd, 0, 4, &NOTCH);
    let before = pd.build();
    let warning = before.warnings.iter().find(|w| w.step == id(STEP));
    let accept = warning.and_then(|w| w.accept.first().cloned());
    let accept = accept.expect("the edge was found");
    pd.apply(accept);
    let ModelingOperation::Fillet(Fillet {
        target: FilletTarget::Edges(edges),
        ..
    }) = &pd.steps()[2].operation
    else {
        panic!("the step is a fillet");
    };
    assert_eq!(edges.len(), 3);
    assert_eq!(edges[2], back);
    let after = pd.build();
    assert_eq!(warnings(&after), [""; 0]);
    assert!((after.shape.volume() - before.shape.volume()).abs() < 1e-6);
}

/// The fillet of 2 on the edges of `pd` at `picks`, with `changes` to its sketch after they were picked.
fn filleted(pd: &PersistentData, picked: [[f64; 3]; 2], changes: Vec<SketchChange>) -> BuiltModel {
    let mut pd = pd.clone();
    let was = pd.build();
    let edges = picked.map(|at| {
        let [_, placed] = picks(&was, &edge_at(&was, at));
        placed
    });
    fillet(&mut pd, edges.into());
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
    pd.build()
}

/// Zeros of both signs are equal, so one of them would hash equal picks apart.
#[test]
fn a_place_holds_no_negative_zero() {
    let was = plate().build();
    for edge in edges(&was) {
        let [_, placed] = picks(&was, &Shape::from_edge(&edge));
        let RefSelector::Near(place) = placed.selector else {
            panic!("a new pick knows its place");
        };
        let sides = place.sides.iter().flat_map(|s| [s.normal, s.inward]);
        let ends = [place.min, place.max].into_iter().chain(place.bulge);
        for x in sides.chain(ends).flatten() {
            assert!(x != 0.0 || x.is_sign_positive(), "{place:?}");
        }
    }
}

const LOST: &str = "1 of 2 picked edges was lost after an earlier step changed.";

#[test]
fn an_edge_another_pick_holds_does_not_stand_in_for_a_lost_one() {
    // Two steps of 10 facing the same way, the lower one deleted.
    let steps = [
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 10.0),
        (50.0, 10.0),
        (50.0, 20.0),
        (0.0, 20.0),
    ];
    let pd = prism(Plane::XZ, &steps, 80.0);
    let changes = vec![
        SketchChange::DeletePoint {
            id: id(CORNERS + 2),
        },
        SketchChange::MovePoint {
            id: id(CORNERS + 1),
            pos: Point2D::new(50.0, 0.0),
        },
        SketchChange::AddEntity {
            id: id(NEW_LINES),
            entity: line(CORNERS + 1, CORNERS + 3),
        },
    ];
    let built = filleted(&pd, [[60.0, -40.0, 10.0], [50.0, -40.0, 20.0]], changes);
    assert_eq!(built.errors, []);
    assert!((rounded(&built, 50.0 * 20.0 * 80.0) - 80.0).abs() < 0.1);
    assert_eq!(warnings(&built), [LOST]);
}

#[test]
fn two_picks_of_the_halves_of_an_edge_drawn_whole_again_lose_nothing() {
    let corners = [
        PLATE[0], NOTCH[0], NOTCH[1], NOTCH[2], NOTCH[3], PLATE[1], PLATE[2], PLATE[3],
    ];
    let mut pd = prism(Plane::XY, &corners, HIGH);
    // Redrawing most of the outline at once would lose the picked region.
    pd.apply(ModelingTransaction::Edit {
        step_id: id(EXTRUDE),
        change: ModelingChange::Extrude(ExtrudeChange::SetRegions(RegionSelection::All)),
    });
    let mut changes: Vec<SketchChange> = (1..5)
        .map(|corner| SketchChange::DeletePoint {
            id: id(CORNERS + corner),
        })
        .collect();
    changes.push(SketchChange::AddEntity {
        id: id(NEW_LINES),
        entity: line(CORNERS, CORNERS + 5),
    });
    let built = filleted(&pd, [[15.0, 0.0, HIGH], [65.0, 0.0, HIGH]], changes);
    assert_eq!(built.errors, []);
    assert!((rounded(&built, 80.0 * 50.0 * HIGH) - 80.0).abs() < 0.1);
    let lost = |w: &&str| w.contains("lost");
    assert!(!warnings(&built).iter().any(lost), "{:?}", warnings(&built));
}

/// The edge at `at` of `pd` as picked now.
fn picked(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let was = pd.build();
    let [_, placed] = picks(&was, &edge_at(&was, at));
    placed
}

/// The face of `pd` with its middle `at` as picked now.
fn picked_face(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let was = pd.build();
    let mut faces = was.shape.faces();
    let face = faces.find(|f| f.centroid_and_area().is_some_and(|(c, _)| near(c, at)));
    let [_, placed] = picks(&was, &Shape::from_face(&face.expect("a face lies there")));
    placed
}

#[test]
fn a_moved_edge_is_not_taken_for_a_notch_reaching_its_old_place() {
    let mut pd = plate();
    let front = picked(&pd, [40.0, 0.0, HIGH]);
    fillet(&mut pd, vec![front]);
    let moved = [(0.0, -20.0), (80.0, -20.0), PLATE[2], PLATE[3]];
    move_corners(&mut pd, &PLATE, &moved);
    let notch = [(30.0, -20.0), (30.0, 0.0), (50.0, 0.0), (50.0, -20.0)];
    redraw(&mut pd, 0, 4, &notch);
    let built = pd.build();
    assert_eq!(built.errors, []);
    let whole = (80.0 * 70.0 - 20.0 * 20.0) * HIGH;
    assert!((rounded(&built, whole) - 60.0).abs() < 0.1);
    assert_eq!(
        warnings(&built),
        ["A pick was repaired from its neighbors, check it."]
    );
}

#[test]
fn a_side_cut_back_at_both_corners_keeps_its_middle() {
    let mut pd = plate();
    let front = picked(&pd, [40.0, 0.0, HIGH]);
    fillet(&mut pd, vec![front]);
    let tongue = [(20.0, 10.0), (20.0, 0.0), (60.0, 0.0), (60.0, 10.0)];
    redraw(&mut pd, 0, 4, &tongue);
    move_corners(
        &mut pd,
        &PLATE,
        &[(0.0, 10.0), (80.0, 10.0), PLATE[2], PLATE[3]],
    );
    let built = pd.build();
    assert_eq!(built.errors, []);
    let whole = (80.0 * 40.0 + 40.0 * 10.0) * HIGH;
    assert!((rounded(&built, whole) - 40.0).abs() < 0.1);
}

/// Another edge facing the same way close by, which touches most of the neighbors the picked one had.
#[test]
fn the_next_step_or_wall_never_stands_in_for_a_lost_one() {
    // Both risers face left, the lower one is redrawn as an arc.
    let stairs = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (10.0, 20.0),
        (10.0, 10.0),
        (0.0, 10.0),
    ];
    let mut pd = prism(Plane::XY, &stairs, 80.0);
    let riser = picked(&pd, [0.0, 5.0, 80.0]);
    let face = picked_face(&pd, [0.0, 5.0, 40.0]);
    redraw_as_arc(&mut pd, 5, 6, (5.0, 5.0));
    let now = pd.build();
    assert_eq!(now.errors, []);
    assert_eq!(found(&now, &riser).len(), 0);
    assert_eq!(now.names.resolve_all(&face).len(), 0);

    // The far wall of a slot along a whole block touches the block's top and both ends.
    let mut pd = prism(
        Plane::XZ,
        &[(0.0, 0.0), (15.0, 0.0), (15.0, 20.0), (0.0, 20.0)],
        100.0,
    );
    let slot = Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: (0..)
            .zip([(3.0, 5.0), (12.0, 5.0), (12.0, 20.0), (3.0, 20.0)])
            .map(|(i, at)| (id(NEW_CORNERS + 200 + i), point(at)))
            .collect(),
        entities: (0..4)
            .map(|i| {
                let ends = (NEW_CORNERS + 200 + i, NEW_CORNERS + 200 + (i + 1) % 4);
                (id(NEW_LINES + 200 + i), line(ends.0, ends.1))
            })
            .collect(),
        ..Sketch::default()
    };
    add(&mut pd, SKETCH + 1, ModelingOperation::Sketch(slot));
    let cut = Extrude {
        sketch_id: id(SKETCH + 1),
        extent: ExtrudeExtent::Blind { depth: 100.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, EXTRUDE + 1, ModelingOperation::Extrude(cut));
    assert_eq!(pd.build().errors, []);
    let outer = picked(&pd, [0.0, -50.0, 20.0]);
    let face = picked_face(&pd, [0.0, -50.0, 10.0]);
    redraw_as_arc(&mut pd, 3, 4, (10.0, 10.0));
    let now = pd.build();
    assert_eq!(now.errors, []);
    assert_eq!(found(&now, &outer).len(), 0);
    assert_eq!(now.names.resolve_all(&face).len(), 0);
}

#[test]
fn an_extrude_of_a_face_a_notch_cut_pulls_every_piece() {
    let mut pd = plate();
    let front = picked_face(&pd, [40.0, 0.0, 5.0]);
    let pull = Extrude {
        sketch_id: id(SKETCH),
        extent: ExtrudeExtent::Blind { depth: 4.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: vec![front],
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, STEP, ModelingOperation::Extrude(pull));
    redraw(&mut pd, 0, 4, &NOTCH);
    let built = pd.build();
    assert_eq!(built.errors, []);
    let expected = NOTCHED + 60.0 * HIGH * 4.0;
    assert!((built.shape.volume() - expected).abs() < 1e-6);
    assert_eq!(
        warnings(&built),
        ["A pick was repaired from its position, check it."]
    );
}

#[test]
fn a_step_taking_one_piece_of_a_cut_edge_or_face_says_so() {
    let pd = plate();
    let project = |edge: TopoRef| {
        let reference = std::sync::Arc::new(edge);
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            entities: vec![(id(NEW_LINES + 300), SketchEntity::Projected { reference })],
            ..Sketch::default()
        })
    };
    // The notch lies in the exact middle, so both halves are as near.
    let edge = project(picked(&pd, [40.0, 0.0, HIGH]));
    let face = ModelingOperation::Hole(hole(picked_face(&pd, [40.0, 0.0, 5.0]), [15.0, 0.0, 5.0]));
    for (operation, message) in [
        (
            edge,
            "A picked edge was cut and its nearest piece is used, check it.",
        ),
        (
            face,
            "A picked face was cut and its nearest piece is used, check it.",
        ),
    ] {
        let mut pd = pd.clone();
        add(&mut pd, STEP, operation);
        assert_eq!(pd.build().warnings, []);
        redraw(&mut pd, 0, 4, &NOTCH);
        let built = pd.build();
        assert_eq!(built.errors, []);
        assert_eq!(warnings(&built), [message]);
        let accept = (built.warnings.iter())
            .find_map(|w| w.accept.first().cloned().filter(|_| w.step == id(STEP)));
        let Some(ModelingTransaction::ReplaceReferences { replacements, .. }) = &accept else {
            panic!("Looks right keeps the nearest piece");
        };
        let [(_, kept)] = replacements.as_slice() else {
            panic!("one piece is kept, not {replacements:?}");
        };
        assert!((kept.fingerprint.centroid[0] - 15.0).abs() < 1e-6);
        pd.apply(accept.expect("matched above"));
        assert_eq!(warnings(&pd.build()), [""; 0]);
    }
}

/// A face of `built` lying flat at `high`, the largest first.
fn tops(built: &BuiltModel, high: f64) -> Vec<Shape> {
    let mut tops: Vec<(f64, Shape)> = built
        .shape
        .faces()
        .filter_map(|f| {
            let ([.., z], area) = f.centroid_and_area()?;
            let flat = f.surface().as_plane().is_some();
            (flat && (z - high).abs() < 1e-6).then(|| (area, Shape::from_face(&f)))
        })
        .collect();
    tops.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    tops.into_iter().map(|(_, top)| top).collect()
}

/// Has the extrusion take every closed curve of its sketch.
fn extrude_all(pd: &mut PersistentData) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(EXTRUDE),
        change: ModelingChange::Extrude(ExtrudeChange::SetRegions(RegionSelection::All)),
    });
}

/// Adds a circle of `radius` around `center` to the first sketch.
fn draw_circle(pd: &mut PersistentData, n: u128, center: At, radius: f64) {
    let (at, circle) = (id(NEW_CORNERS + 100 + n), id(NEW_LINES + 100 + n));
    let entity = SketchEntity::Circle { center: at, radius };
    for change in [
        SketchChange::AddPoint {
            id: at,
            point: point(center),
        },
        SketchChange::AddEntity { id: circle, entity },
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
}

#[test]
fn a_pillar_drawn_again_is_found_and_another_like_it_is_not() {
    let mut pd = plate();
    // Two pillars behind the plate.
    extrude_all(&mut pd);
    draw_circle(&mut pd, 0, (20.0, 80.0), 5.0);
    draw_circle(&mut pd, 1, (60.0, 80.0), 5.0);
    let was = pd.build();
    let rims = |built: &BuiltModel| -> Vec<Edge> {
        let mut rims = edges(built);
        rims.retain(|e| e.circle_radius().is_some() && (middle(e)[2] - HIGH).abs() < 1e-6);
        rims
    };
    let [left] = &rims(&was)
        .into_iter()
        .filter(|e| middle(e)[0] < 40.0)
        .collect::<Vec<_>>()[..]
    else {
        panic!("one rim lies on the left");
    };
    let [_, pick] = picks(&was, &Shape::from_edge(left));
    let round = |s: &Shape| {
        let c = NameRegistry::fingerprint(s).centroid;
        s.as_face().unwrap().cylinder_radius().is_some() && near(c, [20.0, 80.0, HIGH / 2.0])
    };
    let mut faces = was.shape.faces().map(|f| Shape::from_face(&f));
    let [_, side] = picks(&was, &faces.find(round).expect("the left pillar is round"));
    let delete = |pd: &mut PersistentData| {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::DeletePoint {
                id: id(NEW_CORNERS + 100),
            }),
        });
    };
    delete(&mut pd);
    let without = pd.build();
    assert_eq!(found(&without, &pick).len(), 0);
    assert_eq!(without.names.resolve_all(&side).len(), 0);
    draw_circle(&mut pd, 2, (20.0, 80.0), 5.0);
    let with = pd.build();
    let [again] = &found(&with, &pick)[..] else {
        panic!("the rim is there again");
    };
    assert!(matches!(with.names.resolve_all(&side)[..], [again] if round(again)));
    assert!(near(middle(again), [20.0, 80.0, HIGH]));
}

#[test]
fn a_face_cut_in_two_is_both_pieces_and_never_the_pillar_in_its_gap() {
    let u = |t: f64| {
        [
            (0.0, 0.0),
            (80.0, 0.0),
            (80.0, 50.0),
            (80.0 - t, 50.0),
            (80.0 - t, t),
            (t, t),
            (t, 50.0),
            (0.0, 50.0),
        ]
    };
    let mut pd = prism(Plane::XY, &u(10.0), HIGH);
    // A pillar as high as the U, standing in its gap.
    extrude_all(&mut pd);
    draw_circle(&mut pd, 0, (40.0, 30.0), 5.0);
    let was = pd.build();
    let [_, pick] = picks(&was, &tops(&was, HIGH)[0]);
    // A slot through the bottom of the U.
    let slot = [(50.0, 0.0), (50.0, 10.0), (30.0, 10.0), (30.0, 0.0)];
    for (n, side) in [(0, 0), (4, 4)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::DeleteEntity {
                id: id(LINES + side),
            }),
        });
        for (i, at) in (n..).zip(&slot[(n as usize) / 2..][..2]) {
            pd.apply(ModelingTransaction::Edit {
                step_id: id(SKETCH),
                change: ModelingChange::Sketch(SketchChange::AddPoint {
                    id: id(NEW_CORNERS + i),
                    point: point(*at),
                }),
            });
        }
    }
    let joins = [
        (CORNERS, NEW_CORNERS + 5),
        (NEW_CORNERS + 5, NEW_CORNERS + 4),
        (NEW_CORNERS + 4, CORNERS + 5),
        (CORNERS + 4, NEW_CORNERS + 1),
        (NEW_CORNERS + 1, NEW_CORNERS),
        (NEW_CORNERS, CORNERS + 1),
    ];
    for (n, (from, to)) in (0..).zip(joins) {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::AddEntity {
                id: id(NEW_LINES + n),
                entity: line(from, to),
            }),
        });
    }
    let now = pd.build();
    assert_eq!(now.errors, []);
    let found = now.names.resolve_all(&pick);
    let tops = tops(&now, HIGH);
    assert_eq!((found.len(), tops.len()), (2, 3));
    let largest = &tops[..2];
    assert!(found.iter().all(|f| largest.iter().any(|t| t.is_same(f))));
}

/// Adds `operation`, which takes the picked face or edge, draws the side of the pick again with a
/// gap in it through `again` and builds.
#[track_caller]
fn cut_apart(
    mut pd: PersistentData,
    operation: ModelingOperation,
    again: impl Fn(&mut PersistentData),
) -> BuiltModel {
    add(&mut pd, STEP, operation);
    let whole = pd.build();
    assert_eq!(whole.errors, []);
    assert_eq!(whole.warnings, []);
    again(&mut pd);
    pd.build()
}

const CUT_FACE: &str = "A picked face was cut and its nearest piece is used, check it.";
const CUT_EDGE: &str = "A picked edge was cut and its nearest piece is used, check it.";

#[test]
fn a_split_by_a_face_a_notch_cut_cuts_along_its_whole_plane() {
    let corners = [
        (0.0, 0.0),
        (80.0, 0.0),
        (80.0, 10.0),
        (30.0, 10.0),
        (30.0, 50.0),
        (0.0, 50.0),
    ];
    let pd = prism(Plane::XY, &corners, HIGH);
    let split = Split {
        bodies: vec![pd.build().bodies[0].id.clone()],
        tool: Some(SplitTool::Face(Box::new(picked_face(
            &pd,
            [55.0, 10.0, 5.0],
        )))),
    };
    let notch = [(65.0, 10.0), (65.0, 5.0), (45.0, 5.0), (45.0, 10.0)];
    let built = cut_apart(pd, ModelingOperation::Split(split), |pd| {
        redraw(pd, 2, 6, &notch);
    });
    assert_eq!(built.errors, []);
    assert_eq!(warnings(&built), [CUT_FACE]);
    let mut volumes: Vec<f64> = built.bodies.iter().map(|b| b.shape.volume()).collect();
    volumes.sort_by(f64::total_cmp);
    let [base, column] = volumes[..] else {
        panic!("{volumes:?}");
    };
    assert!((base - (80.0 * 10.0 - 20.0 * 5.0) * HIGH).abs() < 1e-6);
    assert!((column - 30.0 * 40.0 * HIGH).abs() < 1e-6);
}

/// The middle of the end of the gear.
fn gear_end(built: &BuiltModel) -> [f64; 3] {
    let end = built.shape.faces().find(|face| {
        let name = built.names.name_of(&Shape::from_face(face));
        name.is_some_and(|n| n.tag == NameTag::GearEnd { side: CapSide::End })
    });
    let (at, _) = end.and_then(|end| end.centroid_and_area()).unwrap();
    at
}

fn gear(center: GearCenter) -> ModelingOperation {
    ModelingOperation::Gear(Gear {
        center,
        teeth: 10,
        ..Gear::default()
    })
}

#[test]
fn a_gear_on_a_face_a_notch_cut_stands_on_the_nearest_piece() {
    let pd = prism(Plane::XY, &PLATE, 60.0);
    let center = GearCenter::Face(picked_face(&pd, [40.0, 0.0, 30.0]));
    let built = cut_apart(pd, gear(center), |pd| redraw(pd, 0, 4, &NOTCH));
    assert_eq!(built.errors, []);
    assert_eq!(warnings(&built), [CUT_FACE]);
    let at = gear_end(&built);
    assert!(near(at, [15.0, -10.0, 30.0]), "{at:?}");
}

#[test]
fn a_gear_on_a_round_edge_a_notch_cut_keeps_its_center() {
    let profile = Bulged {
        front: 0.0,
        back: 40.0,
        width: 60.0,
        half: std::f64::consts::FRAC_PI_3,
    };
    let pd = profile.drawn(HIGH);
    let ((x, y), _) = profile.arc(false, profile.half);
    let [edge, _] = front_picks(&pd, HIGH);
    let center = GearCenter::Edge(edge);
    let built = cut_apart(pd, gear(center), |pd| {
        redraw_bulge(pd, &profile, false, Again::Notched);
    });
    assert_eq!(built.errors, []);
    assert_eq!(warnings(&built), [CUT_EDGE]);
    let at = gear_end(&built);
    assert!(near(at, [x, y, HIGH + 10.0]), "{at:?}");
}

#[test]
fn a_lid_on_a_rim_a_groove_cut_lies_on_the_nearest_piece() {
    let corners = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 30.0),
        (32.0, 30.0),
        (32.0, 4.0),
        (0.0, 4.0),
    ];
    let mut pd = PersistentData::default();
    let sketch = outline(Plane::XZ, &corners);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let revolve = Revolve {
        sketch_id: id(SKETCH),
        axis: Some(Axis::world(WorldAxis::Z)),
        angle: std::f64::consts::TAU,
        mode: ExtrudeMode::Add,
        owns_faces: false,
        regions: RegionSelection::All,
        extent: RevolveExtent::OneSide,
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Revolve(revolve));
    let rim = Some(picked_face(&pd, [0.0, 0.0, 30.0]));
    let lid = Lid {
        rim,
        ..Lid::default()
    };
    let groove = [(38.0, 30.0), (38.0, 24.0), (34.0, 24.0), (34.0, 30.0)];
    let built = cut_apart(pd, ModelingOperation::Lid(lid), |pd| {
        redraw(pd, 2, 6, &groove);
    });
    assert_eq!(built.errors, []);
    assert_eq!(warnings(&built), [CUT_FACE]);
    assert_eq!(built.bodies.len(), 2);
    let (min, max) = built.shape.bounding_box().expect("it has a size");
    assert!(near(min, [-40.0, -40.0, 0.0]) && near(max, [40.0, 40.0, 32.0]));
}

#[test]
fn a_sheet_from_a_face_a_notch_cut_says_what_keeps_it_from_being_one() {
    let corners = [
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 2.0),
        (2.0, 2.0),
        (2.0, 40.0),
        (0.0, 40.0),
    ];
    let pd = prism(Plane::XZ, &corners, 30.0);
    let was = pd.build();
    let mut convert = converted(&pd, DOWN);
    let placed = |pick: &TopoRef| {
        let sub = was.names.resolve_single(pick).expect("just picked");
        let [_, placed] = picks(&was, sub);
        placed
    };
    convert.face = convert.face.as_ref().map(placed);
    convert.bends = convert.bends.iter().map(placed).collect();
    let notch = [(20.0, 0.0), (20.0, 0.5), (40.0, 0.5), (40.0, 0.0)];
    let built = cut_apart(pd, ModelingOperation::ConvertToSheet(convert), |pd| {
        redraw(pd, 0, 6, &notch);
    });
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    let [WalkError::ConvertToSheet(ConvertError::Thinner { .. })] = errors[..] else {
        panic!("{errors:?}");
    };
    assert!(warnings(&built).contains(&CUT_FACE));
}

const FROM_PLACE: &str = "A pick was repaired from its position, check it.";

/// Looks right on `built`, the last build of `pd`, which has to leave the part as it is.
#[track_caller]
fn keep_what_was_found(pd: &mut PersistentData, built: &BuiltModel) {
    let warning = built.warnings.iter().find(|w| w.step == id(STEP));
    let accept = warning.expect("the edge was found").accept.clone();
    let [ModelingTransaction::ReplaceReferences { .. }, ModelingTransaction::Edit { .. }] =
        accept.as_slice()
    else {
        panic!("one piece takes the place of the edge and an edit stores all, not {accept:?}");
    };
    // Builds before this one read the first write as one edge for one, so it may not mean more now.
    let edges = |pd: &PersistentData| match &pd.steps().last().expect("the step").operation {
        ModelingOperation::Flange(flange) => flange.edges.len(),
        ModelingOperation::ConvertToSheet(convert) => convert.bends.len(),
        other => panic!("{other:?} has no numbered edges"),
    };
    let count = edges(pd);
    let mut writes = accept.into_iter();
    pd.apply(writes.next().expect("matched above"));
    assert_eq!(edges(pd), count);
    writes.for_each(|write| pd.apply(write));
    assert_eq!(edges(pd), count + 1);
    let after = pd.build();
    assert_eq!(after.errors, built.errors);
    assert_eq!(warnings(&after), [""; 0]);
    let volume = built.shape.volume();
    assert!((after.shape.volume() - volume).abs() < 1e-6);
}

#[test]
fn a_flange_on_an_edge_a_notch_cut_bends_and_keeps_every_piece() {
    let mut pd = prism(Plane::XY, &PLATE, 2.0);
    let front = picked(&pd, [40.0, 0.0, 2.0]);
    let back = picked(&pd, [40.0, 50.0, 2.0]);
    let flange = Flange {
        edges: vec![front, back.clone()],
        ..Flange::default()
    };
    add(&mut pd, STEP, ModelingOperation::Flange(flange));
    assert_eq!(pd.build().warnings, []);
    redraw(&mut pd, 0, 4, &NOTCH);
    let built = pd.build();
    assert_eq!(built.errors, []);
    assert_eq!(warnings(&built), [FROM_PLACE]);
    let bent = built.shape.volume() - NOTCHED / HIGH * 2.0;
    keep_what_was_found(&mut pd, &built);
    let ModelingOperation::Flange(flange) = &pd.steps()[2].operation else {
        panic!("the step is a flange");
    };
    assert_eq!(flange.edges.len(), 3);
    assert_eq!(flange.edges[2], back);
    // Both pieces of the front stand up, 60 of its 80, beside the 80 of the back.
    let per_length = bent / 140.0;
    assert!(per_length > 30.0 && per_length < 50.0, "{per_length}");
}

#[test]
fn a_sheet_bent_along_an_edge_a_notch_cut_keeps_every_piece() {
    let mut pd = plate();
    shell(&mut pd, &[UP]);
    let mut convert = converted(&pd, DOWN);
    let was = pd.build();
    let placed = |pick: &TopoRef| {
        let sub = was.names.resolve_single(pick).expect("just picked");
        let [_, placed] = picks(&was, sub);
        placed
    };
    convert.bends = convert.bends.iter().map(placed).collect();
    let count = convert.bends.len();
    add(&mut pd, STEP, ModelingOperation::ConvertToSheet(convert));
    let whole = pd.build();
    assert_eq!(whole.errors, []);
    assert_eq!(whole.warnings, []);
    redraw(&mut pd, 0, 4, &NOTCH);
    let built = pd.build();
    // The walls of the notch hang on no bend yet, the ones beside it do.
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&ConvertError::LooseWall.into()]);
    assert_eq!(warnings(&built), [FROM_PLACE]);
    keep_what_was_found(&mut pd, &built);
    let ModelingOperation::ConvertToSheet(convert) = &pd.steps()[3].operation else {
        panic!("the step makes a sheet");
    };
    assert_eq!(convert.bends.len(), count + 1);
}
