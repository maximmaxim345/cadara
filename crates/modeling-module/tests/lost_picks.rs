//! Picks of edges and faces whose sketch line was deleted and drawn again another way. One saved
//! before picks knew their place is still repaired as it was.

use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleTip};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::{Edge, Shape};
use sketch_solver::math::hypot;
use uuid::Uuid;

mod common;
use common::add;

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

/// The profile through `corners`, picked and extruded by `depth`.
fn prism(plane: Plane, corners: &[At], depth: f64) -> PersistentData {
    let n = corners.len() as u128;
    let sketch = Sketch {
        plane: SketchPlane::World(plane),
        points: (0..)
            .zip(corners)
            .map(|(i, at)| (id(CORNERS + i), point(*at)))
            .collect(),
        entities: (0..n)
            .map(|i| (id(LINES + i), line(CORNERS + i, CORNERS + (i + 1) % n)))
            .collect(),
        ..Sketch::default()
    };
    let region = build_profile(id(SKETCH), &sketch).regions[0].clone();
    let picked = RegionRef {
        boundary: region.key.boundary.clone(),
        key: region.key,
        probe: region.probe,
        pattern: None,
        accepted: Vec::new(),
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(SKETCH),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::Regions(vec![picked]),
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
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
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(change),
        });
    }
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
    before: Vec<At>,
    after: Vec<At>,
    /// The corners drawn between the ends of the side.
    between: Vec<At>,
    side: usize,
    depth: f64,
}

fn case(dice: &mut Dice) -> Case {
    let (w, h, t) = (dice.mm(30, 90), dice.mm(24, 60), dice.mm(6, 10));
    let (plane, before) = match dice.below(0, 3) {
        0 => (Plane::XY, vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]),
        1 => (
            Plane::XZ,
            vec![(0.0, 0.0), (w, 0.0), (w, t), (t, t), (t, h), (0.0, h)],
        ),
        _ => (
            Plane::XZ,
            vec![
                (0.0, 0.0),
                (w, 0.0),
                (w, h),
                (w - t, h),
                (w - t, t),
                (t, t),
                (t, h),
                (0.0, h),
            ],
        ),
    };
    let n = before.len();
    let side = usize::try_from(dice.next()).unwrap() % n;
    let (from, to) = (before[side], before[(side + 1) % n]);
    let length = hypot(to.0 - from.0, to.1 - from.1);
    let along = ((to.0 - from.0) / length, (to.1 - from.1) / length);
    let on = |s: f64, out: f64| {
        (
            from.0 + along.0 * s * length + along.1 * out,
            from.1 + along.1 * s * length - along.0 * out,
        )
    };
    let deep = dice.mm(2, 5);
    let (a, b) = (dice.mm(1, 4) / 10.0, dice.mm(6, 9) / 10.0);
    let mut after = before.clone();
    let between = match dice.below(0, 8) {
        0 => vec![],
        1 => vec![on(a, 0.0)],
        2 => vec![on(a, 0.0), on(a, -deep), on(b, -deep), on(b, 0.0)],
        3 => vec![on(a, 0.0), on(a, deep), on(b, deep), on(b, 0.0)],
        4 => vec![on(a, 0.0), on(a, -deep)],
        5 => vec![on(0.05, -deep), on(0.95, -deep)],
        6 => {
            let out = if dice.below(0, 2) == 0 { deep } else { -deep };
            after[side] = on(0.0, out);
            after[(side + 1) % n] = on(1.0, out);
            vec![]
        }
        _ => {
            after[side] = on(0.0, deep);
            vec![]
        }
    };
    Case {
        plane,
        before,
        after,
        between,
        side,
        depth: dice.mm(10, 50),
    }
}

impl Case {
    fn drawn(&self) -> PersistentData {
        prism(self.plane, &self.before, self.depth)
    }

    fn redraw(&self, pd: &mut PersistentData) {
        redraw(
            pd,
            self.side as u128,
            self.before.len() as u128,
            &self.between,
        );
        for (i, (was, is)) in (0..).zip(self.before.iter().zip(&self.after)) {
            if was != is {
                let change = SketchChange::MovePoint {
                    id: id(CORNERS + i),
                    pos: Point2D::new(is.0, is.1),
                };
                pd.apply(ModelingTransaction::Edit {
                    step_id: id(SKETCH),
                    change: ModelingChange::Sketch(change),
                });
            }
        }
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
        let n = self.after.len();
        let mut through = vec![self.after[self.side]];
        through.extend(&self.between);
        through.push(self.after[(self.side + 1) % n]);
        through.windows(2).map(|w| (w[0], w[1])).collect()
    }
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
            Verdict::Lost => self.lost += 1,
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

const DRILLED: f64 = 2.0;

/// A hole of 1 mm into the face of the redrawn side at `at`.
fn hole(face: TopoRef, at: [f64; 3]) -> Hole {
    let mut hole = Hole::new(1.0);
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
        (name.step == id(STEP) && f.cylinder_radius().is_some()).then(|| f.centroid_and_area())?
    });
    let Some((centroid, _)) = wall else {
        return Verdict::Wrong;
    };
    let (x, y) = case.flat(centroid).0;
    let starts_on = |s: &(At, At)| {
        // Out of the material is to the right of a side drawn counterclockwise.
        let (dx, dy) = direction(*s);
        let mouth = (x + dy * DRILLED / 2.0, y - dx * DRILLED / 2.0);
        alike(*s, old) && is_on(mouth, *s)
    };
    match (starts_on(&old), case.new_sides().iter().any(starts_on)) {
        (true, true) => Verdict::Right,
        (false, true) if !stays => Verdict::Followed,
        _ => Verdict::Wrong,
    }
}

/// Counts how picks of `cases` random models stand after one of their sides is redrawn, saved
/// without their place and with it.
fn sweep(cases: u32) -> [[Count; 2]; 3] {
    let mut counts: [[Count; 2]; 3] = Default::default();
    let mut dice = Dice(1);
    for n in 0..cases {
        let case = case(&mut dice);
        let mut pd = case.drawn();
        let was = pd.build();
        let (from, to) = case.old_side();
        let half = (f64::midpoint(from.0, to.0), f64::midpoint(from.1, to.1));
        let end = if dice.below(0, 2) == 0 {
            0.0
        } else {
            case.depth
        };
        let edge_at = |at| {
            let mut all = was.shape.edges();
            Shape::from_edge(
                &all.find(|e| near(middle(e), at))
                    .expect("an edge lies there"),
            )
        };
        let long = picks(&was, &edge_at(case.space(half, end)));
        let corner = picks(&was, &edge_at(case.space(from, case.depth / 2.0)));
        let s = dice.mm(1, 9) / 10.0;
        let drilled = (from.0 + (to.0 - from.0) * s, from.1 + (to.1 - from.1) * s);
        let face = was.shape.faces().find(|f| {
            f.centroid_and_area()
                .is_some_and(|(at, _)| near(at, case.space(half, case.depth / 2.0)))
        });
        let face = picks(&was, &Shape::from_face(&face.expect("a face lies there")));

        case.redraw(&mut pd);
        let now = pd.build();
        assert!(now.errors.is_empty(), "{:?}", now.errors);
        let shown = |what: &str| {
            let (before, after) = (&case.before, case.new_sides());
            format!("{n} {what} side {} of {before:?} now {after:?}", case.side)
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
            let verdict = judge_hole(&case, &pd.build(), drilled);
            counts[2][rule].add(&verdict, || shown(&format!("hole at {s}")));
        }
    }
    counts
}

#[test]
fn a_redrawn_side_never_moves_a_pick_somewhere_else() {
    let cases = std::env::var("CADARA_SWEEP").map_or(60, |n| n.parse().expect("a number"));
    let counts = sweep(cases);
    for (what, count) in ["long edge", "corner edge", "hole"].iter().zip(&counts) {
        for (rule, count) in ["saved", "placed"].iter().zip(count) {
            println!(
                "{what} {rule}: right {} lost {} followed {} wrong {}",
                count.right, count.lost, count.followed, count.wrong
            );
        }
    }
    for [_, placed] in counts {
        assert_eq!((placed.wrong, placed.lost), (0, 0), "{:#?}", placed.cases);
    }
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
    let accept = warning.and_then(|w| w.accept.clone());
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

const LOST: &str = "1 of 2 picked edges was lost after an earlier step changed.";

#[test]
fn a_pick_repaired_to_an_edge_another_pick_holds_is_lost() {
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
    assert!(warnings(&built).contains(&LOST), "{:?}", warnings(&built));
}

#[test]
fn two_picks_of_the_halves_of_an_edge_drawn_whole_again_lose_nothing() {
    let corners = [
        PLATE[0], NOTCH[0], NOTCH[1], NOTCH[2], NOTCH[3], PLATE[1], PLATE[2], PLATE[3],
    ];
    let pd = prism(Plane::XY, &corners, HIGH);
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
fn a_rim_drawn_again_is_found_and_one_of_another_pillar_is_not() {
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
    let delete = |pd: &mut PersistentData| {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::DeletePoint {
                id: id(NEW_CORNERS + 100),
            }),
        });
    };
    delete(&mut pd);
    assert_eq!(found(&pd.build(), &pick).len(), 0);
    draw_circle(&mut pd, 2, (20.0, 80.0), 5.0);
    let [again] = &found(&pd.build(), &pick)[..] else {
        panic!("the rim is there again");
    };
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
