//! Bent sheets laid flat, checked against lengths worked out by hand and against their volume.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::unfold::{DoubtKind, Refused, UnfoldError, Unfolded};
use model_io::flat::FlatNote;
use model_io::path2::{bounds, Curve2, Path2};
use modeling_module::expression::LengthUnit;
use modeling_module::snap::FaceNormal;
use nalgebra::Vector3;
use occara::geom::{Axis, Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, Wire};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI, TAU};

const K: f64 = 0.44;

/// The face over the closed outline through `corners`, `at` placing each.
fn face(corners: &[[f64; 2]], at: impl Fn([f64; 2]) -> [f64; 3]) -> Face {
    let at = |i: usize| {
        let [x, y, z] = at(corners[i % corners.len()]);
        Point::new(x, y, z)
    };
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&at(i), &at(i + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

/// A profile of `corners` in X and Z, from `y` on `width` wide.
fn profile(corners: &[[f64; 2]], y: f64, width: f64) -> Shape {
    let face = face(corners, |[x, z]| [x, y, z]);
    face.extrude(&Vector::new(0.0, width, 0.0)).unwrap()
}

fn block(low: [f64; 3], high: [f64; 3]) -> Shape {
    let corners = [
        [low[0], low[2]],
        [high[0], low[2]],
        [high[0], high[2]],
        [low[0], high[2]],
    ];
    profile(&corners, low[1], high[1] - low[1])
}

/// `shape` with the edges along Y through each corner rounded.
fn round(shape: &Shape, corners: &[([f64; 2], f64)]) -> Shape {
    let mut fillet = shape.fillet().unwrap();
    for ([x, z], radius) in corners {
        let edge = shape
            .edges()
            .find(|edge| {
                let points = edge.sample(3).unwrap();
                let on = |p: &Point| (p.x() - x).abs() < 1e-9 && (p.z() - z).abs() < 1e-9;
                points.iter().all(on)
            })
            .expect("an edge runs through the corner");
        fillet.add(*radius, &edge).unwrap();
    }
    fillet.build().unwrap()
}

fn rod(from: [f64; 3], along: [f64; 3], radius: f64, length: f64) -> Shape {
    let [x, y, z] = along;
    let along = Direction::new(x, y, z).unwrap();
    let axis = Point::new(from[0], from[1], from[2]).plane_axis_with(&along);
    Shape::cylinder(&axis, radius, length).unwrap()
}

fn cut(shape: &Shape, tool: &Shape) -> Shape {
    shape.subtract(tool).unwrap()
}

/// The corners of an L of 60 along X and 40 up, 2 mm thick.
const L: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [60.0, 0.0],
    [60.0, 2.0],
    [2.0, 2.0],
    [2.0, 40.0],
    [0.0, 40.0],
];

/// The L, 30 mm wide, bent with a radius of 2 mm inside.
fn bracket() -> Shape {
    round(
        &profile(&L, 0.0, 30.0),
        &[([0.0, 0.0], 4.0), ([2.0, 2.0], 2.0)],
    )
}

/// The largest flat face of `shape` looking towards `normal`.
fn facing(shape: &Shape, normal: [f64; 3]) -> Face {
    let normal = Vector3::from(normal).normalize();
    let looks = |face: &Face| {
        let own = FaceNormal::Outward.of(face);
        own.is_some_and(|own| (own - normal).norm() < 1e-9)
    };
    let faces = shape.faces().filter(looks);
    faces
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("a face looks that way")
}

fn unfold(shape: &Shape) -> Unfolded {
    Unfolded::of(shape, None, K).unwrap()
}

fn refused(shape: &Shape) -> UnfoldError {
    Unfolded::of(shape, None, K).unwrap_err()
}

/// The size of the box around everything cut, the longer side first.
fn size(unfolded: &Unfolded) -> [f64; 2] {
    let [low, high] = bounds(&unfolded.flat.cut).unwrap();
    let mut size = [high[0] - low[0], high[1] - low[1]];
    size.sort_by(|a, b| b.total_cmp(a));
    size
}

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() < tolerance, "{a} is not {b}");
}

/// The area left once the openings are cut out.
fn area(unfolded: &Unfolded) -> f64 {
    let areas = unfolded.flat.cut.iter().map(|path| path.area().abs());
    let areas: Vec<f64> = areas.collect();
    areas[0] - areas[1..].iter().sum::<f64>()
}

fn doubts(unfolded: &Unfolded) -> Vec<DoubtKind> {
    unfolded.doubts.iter().map(|doubt| doubt.kind).collect()
}

/// Where a point of the flat sheet lies in the part.
fn placed(unfolded: &Unfolded, [x, y]: [f64; 2]) -> [f64; 3] {
    let frame = &unfolded.frame;
    (frame.origin + frame.x_axis * x + frame.y_axis * y).into()
}

/// Every one of `points` lies at one of `found`, and there are no more.
fn same_places(found: &[[f64; 3]], points: &[[f64; 3]]) {
    let at = |p: &[f64; 3], q: &[f64; 3]| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-3);
    let all = points.iter().all(|p| found.iter().any(|q| at(p, q)));
    assert!(
        all && found.len() == points.len(),
        "{found:.3?}\nis not\n{points:.3?}"
    );
}

/// The corners of the outline in the part.
fn corners(unfolded: &Unfolded) -> Vec<[f64; 3]> {
    let curves = unfolded.flat.cut[0].curves.iter();
    curves.map(|c| placed(unfolded, c.start())).collect()
}

/// The middle of each opening in the part.
fn middles(unfolded: &Unfolded) -> Vec<[f64; 3]> {
    let openings = unfolded.flat.cut[1..].iter();
    openings
        .map(|path| {
            let [low, high] = bounds([path]).unwrap();
            placed(unfolded, [0, 1].map(|i| f64::midpoint(low[i], high[i])))
        })
        .collect()
}

/// The doubts beside the one that the sheet leaves out this share of the solid, which the notes
/// account for.
fn told(unfolded: &Unfolded, share: f64) -> Vec<DoubtKind> {
    let mut doubts = doubts(unfolded);
    let is_volume = |kind: &DoubtKind| matches!(kind, DoubtKind::Volume { .. });
    let volume = doubts.iter().position(is_volume);
    let volume = volume.map(|at| doubts.remove(at));
    let Some(DoubtKind::Volume { left_out, told }) = volume else {
        panic!("nothing left out: {:?}", unfolded.doubts);
    };
    near(left_out, share, 1e-4);
    assert!(told, "{:?}", unfolded.doubts);
    doubts
}

/// Nothing to doubt and nothing to note.
fn plain(unfolded: &Unfolded) {
    assert_eq!(doubts(unfolded), []);
    assert_eq!(unfolded.flat.notes, []);
    assert!(unfolded.flat.paths().all(Path2::closed));
}

#[test]
fn a_bracket_has_the_length_worked_out_by_hand_from_either_side() {
    let shape = bracket();
    // Flat legs of 36 and 56, between them a quarter turn at 2 + K * 2.
    for (k_factor, length) in [(0.44, 96.5239), (0.33, 96.1783), (0.5, 96.7124)] {
        let by_hand = FRAC_PI_2.mul_add(2.0f64.mul_add(k_factor, 2.0), 36.0 + 56.0);
        near(by_hand, length, 1e-4);
        for (base, up) in [
            ([0.0, 0.0, -1.0], false),
            ([0.0, 0.0, 1.0], true),
            ([-1.0, 0.0, 0.0], false),
            ([1.0, 0.0, 0.0], true),
        ] {
            let base = facing(&shape, base);
            let flat = Unfolded::of(&shape, Some(&base), k_factor).unwrap();
            plain(&flat);
            let [long, wide] = size(&flat);
            near(long, by_hand, 1e-9);
            near(wide, 30.0, 1e-9);
            assert_eq!(flat.flat.cut[0].curves.len(), 4, "{:?}", flat.flat.cut);
            near(flat.thickness, 2.0, 1e-9);
            let [bend] = flat.bends.as_slice() else {
                panic!("not one bend: {:?}", flat.bends);
            };
            near(bend.angle, FRAC_PI_2, 1e-9);
            near(bend.radius, 2.0, 1e-9);
            assert_eq!((bend.up, bend.faces.len()), (up, 2));
        }
    }
}

#[test]
fn steps_in_the_rim_smaller_than_its_ends_are_joined_at_leave_no_gap() {
    // Without the second of two such steps the lines beside them would lie too far apart to be joined.
    let one = vec![[60.0, 20.0], [60.0005, 20.0]];
    let two = vec![[60.0, 20.0], [60.0007, 20.0], [60.0012, 20.0005]];
    let three = [two.clone(), vec![[60.002, 20.0005]]].concat();
    for steps in [one, two, three] {
        let end = steps[steps.len() - 1][0];
        let corners = [
            vec![[0.0, 0.0], [60.0, 0.0]],
            steps,
            vec![[end, 40.0], [0.0, 40.0]],
        ];
        let mut corners = corners.concat();
        // Whichever of its edges comes first, and either way around.
        for _ in 0..corners.len() {
            corners.rotate_left(1);
            for way in [1.0, -1.0] {
                let plate = face(&corners, |[x, y]| [x * way, y, 0.0]);
                let plate = plate.extrude(&Vector::new(0.0, 0.0, 2.0)).unwrap();
                near(area(&unfold(&plate)), 2400.0, 0.05);
            }
        }
    }
}

#[test]
fn the_flat_sheet_lies_in_the_plane_of_its_base_with_the_bend_line_in_the_middle_of_the_bend() {
    let shape = bracket();
    let base = facing(&shape, [0.0, 0.0, 1.0]);
    let flat = Unfolded::of(&shape, Some(&base), K).unwrap();

    near(flat.frame.origin.z, 2.0, 1e-9);
    let [low, high] = bounds(&flat.flat.cut).unwrap();
    // The base itself stays where it is in the part, from the end of the bend on.
    let bent = FRAC_PI_2 * 2.88;
    near(high[0], 60.0, 1e-9);
    near(low[0], 4.0 - bent - 36.0, 1e-9);
    let [[a, b]] = flat.bends[0].lines[..] else {
        panic!("not one line");
    };
    near(a[0], 4.0 - bent / 2.0, 1e-9);
    near(b[0], a[0], 1e-9);
    near((a[1] - b[1]).abs(), 30.0, 1e-9);
}

/// A 2 mm sheet that turns by `angle` with a radius of 3 mm inside, both legs 15 mm long.
fn bent_by(angle: f64) -> Shape {
    // Around the axis at the origin, from the leg below it on.
    let at = |radius: f64, turned: f64, along: f64| {
        let (s, c) = turned.sin_cos();
        [
            radius.mul_add(c, -(along * s)),
            radius.mul_add(s, along * c),
        ]
    };
    let leg = |from: f64, [low, high]: [f64; 2]| {
        let corners = [
            at(3.0, from, low),
            at(5.0, from, low),
            at(5.0, from, high),
            at(3.0, from, high),
        ];
        profile(&corners, 0.0, 10.0)
    };
    let section = face(
        &[[3.0, 0.0], [5.0, 0.0], [5.0, 10.0], [3.0, 10.0]],
        |[x, y]| [x, y, 0.0],
    );
    let axis = Axis::new(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, -1.0, 0.0).unwrap(),
    );
    let bend = section.revolve_op(&axis, angle).shape().unwrap();
    let fused = leg(0.0, [-15.0, 0.0]).fuse(&bend).unwrap();
    fused.fuse(&leg(angle, [0.0, 15.0])).unwrap()
}

#[test]
fn a_bend_of_any_angle_takes_its_share_of_the_length() {
    for degrees in [15.0f64, 45.0, 90.0, 120.0, 150.0, 180.0, 200.0] {
        let angle = degrees.to_radians();
        let flat = unfold(&bent_by(angle));
        plain(&flat);
        near(size(&flat)[0], angle.mul_add(3.88, 30.0), 1e-6);
        near(flat.bends[0].angle, angle, 1e-9);
        near(flat.bends[0].radius, 3.0, 1e-9);
    }
}

/// Two bends of opposite direction in a 2 mm sheet, 25 mm wide.
fn z_shape() -> Shape {
    let corners = [
        [0.0, 0.0],
        [32.0, 0.0],
        [32.0, 20.0],
        [60.0, 20.0],
        [60.0, 22.0],
        [30.0, 22.0],
        [30.0, 2.0],
        [0.0, 2.0],
    ];
    round(
        &profile(&corners, 0.0, 25.0),
        &[
            ([32.0, 0.0], 3.0),
            ([30.0, 2.0], 1.0),
            ([32.0, 20.0], 1.0),
            ([30.0, 22.0], 3.0),
        ],
    )
}

#[test]
fn two_bends_go_opposite_ways_and_survive_a_step_file() {
    let shape = z_shape();
    let step = occara::step::write(&occara::step::Product {
        name: "z".into(),
        content: occara::step::Content::Part(shape.clone(), None),
    });
    let read = occara::step::read(&step.unwrap()).unwrap();
    for shape in [&shape, &read.solids[0].shape] {
        let flat = unfold(shape);
        plain(&flat);
        // Flat parts of 29, 16 and 27 mm less what the radii take.
        near(
            size(&flat)[0],
            2.0f64.mul_add(FRAC_PI_2 * 1.88, 29.0 + 16.0 + 27.0),
            1e-6,
        );
        let mut up: Vec<bool> = flat.bends.iter().map(|bend| bend.up).collect();
        up.sort_unstable();
        assert_eq!(up, [false, true]);
    }
}

#[test]
fn the_middle_of_the_sheet_holds_the_whole_volume() {
    let holed = cut(
        &bracket(),
        &rod([5.0, 15.0, -5.0], [0.0, 0.0, 1.0], 2.0, 10.0),
    );
    for shape in [bracket(), z_shape(), bent_by(1.0), holed] {
        let flat = Unfolded::of(&shape, None, 0.5).unwrap();
        let both = match flat.doubts.first() {
            // The larger of two outlines holds a little less.
            Some(_) => 3e-3,
            None => 1e-9,
        };
        near(area(&flat) * flat.thickness / shape.volume(), 1.0, both);
    }
}

#[test]
fn a_hole_drilled_across_a_bend_keeps_its_larger_size() {
    // Straight up through the bend, 1 mm of it past the end of the flat part at x = 4.
    let shape = cut(
        &bracket(),
        &rod([5.0, 15.0, -5.0], [0.0, 0.0, 1.0], 2.0, 10.0),
    );
    let flat = unfold(&shape);

    // The drill ends at x = 3, 1 mm into the bend. Around the axis at x = 4 that is asin(1/4)
    // outside and asin(1/2) inside, laid out at 2.88 mm each.
    let ends = [0.25f64, 0.5].map(|sin| 2.88 * sin.asin());
    let [outside, inside] = ends;
    near(outside, 0.7277, 1e-3);
    near(inside, 1.508, 1e-3);
    let hole = bounds([&flat.flat.cut[1]]).unwrap();
    near(hole[1][0] - hole[0][0], 3.0 + inside, 0.02);
    near(hole[1][1] - hole[0][1], 4.0, 0.02);
    let [DoubtKind::Wider(by)] = doubts(&flat)[..] else {
        panic!("{:?}", flat.doubts);
    };
    near(by, inside - outside, 0.05);
    assert!(!flat.doubts[0].at.is_empty());
    assert_eq!(flat.flat.cut.len(), 2);
}

#[test]
fn a_slot_across_a_bend_leaves_one_bend_in_two_lines() {
    let slot = block([-5.0, 12.0, -5.0], [20.0, 18.0, 20.0]);
    let flat = unfold(&cut(&bracket(), &slot));
    near(size(&flat)[0], 96.5239, 1e-4);
    let [bend] = flat.bends.as_slice() else {
        panic!("not one bend");
    };
    assert_eq!(bend.lines.len(), 2);
    for [a, b] in &bend.lines {
        near((a[1] - b[1]).hypot(a[0] - b[0]), 12.0, 1e-6);
    }
    assert_eq!(flat.flat.cut.len(), 2);
    assert_eq!(doubts(&flat), []);
}

#[test]
fn what_a_flat_part_has_is_judged_as_in_the_export_of_a_face() {
    let up = [0.0, 0.0, 1.0];
    let at = |x: f64| [x, 15.0, 0.0];
    let mut shape = bracket();
    // A counterbore, a pocket and a boss with a hole through it.
    for tool in [
        rod(at(20.0), up, 1.5, 5.0),
        rod([20.0, 15.0, 1.0], up, 3.0, 5.0),
        rod([30.0, 15.0, 1.0], up, 3.0, 5.0),
    ] {
        shape = cut(&shape, &tool);
    }
    let boss = shape.fuse(&rod([45.0, 15.0, 1.0], up, 4.0, 9.0)).unwrap();
    let shape = cut(&boss, &rod([45.0, 15.0, -1.0], up, 2.0, 20.0));

    let base = facing(&shape, up);
    let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
    // The holes of 3 and 4 mm take 6.25 pi mm2 of the sheet.
    let sheet = (6.25 * PI).mul_add(-2.0, bracket().volume());
    assert_eq!(told(&flat, 1.0 - sheet / shape.volume()), []);
    assert_eq!(
        flat.flat.notes,
        [
            FlatNote::Raised(1),
            FlatNote::Pockets(1),
            FlatNote::Narrowed(1)
        ]
    );
    assert_eq!((flat.flat.cut.len(), flat.flat.pockets.len()), (3, 1));
    let [Curve2::Arc { radius, sweep, .. }] = flat.flat.cut[1].curves[..] else {
        panic!("not a circle: {:?}", flat.flat.cut[1]);
    };
    near(radius, 1.5, 1e-9);
    near(sweep.abs(), TAU, 1e-9);
}

#[test]
fn a_window_with_a_bar_in_it_is_told_of() {
    let window = cut(&bracket(), &block([25.0, 5.0, -1.0], [50.0, 25.0, 3.0]));
    plain(&unfold(&window));
    let along = [1.0, 0.0, 0.0];
    let round = rod([24.0, 15.0, 1.0], along, 0.5, 27.0);
    let square = block([24.0, 14.0, 0.5], [51.0, 16.0, 1.5]);
    for (bar, notes, cut) in [
        (round, vec![FlatNote::Blocked(1)], 2),
        (square, vec![FlatNote::Blocked(1), FlatNote::Pockets(1)], 1),
    ] {
        let flat = unfold(&window.fuse(&bar).unwrap());
        assert_eq!(flat.flat.notes, notes);
        assert_eq!(flat.flat.cut.len(), cut);
    }
}

#[test]
fn a_slanted_hole_is_doubted_with_its_edges() {
    let drill = rod([30.0, 15.0, -10.0], [0.6, 0.0, 0.8], 2.0, 30.0);
    let flat = unfold(&cut(&bracket(), &drill));
    assert_eq!(doubts(&flat), [DoubtKind::Slanted]);
    assert!(!flat.doubts[0].at.is_empty());
    assert_eq!(flat.flat.cut.len(), 2);
}

#[test]
fn a_tube_is_refused_until_it_is_cut_open() {
    let corners = |r: f64| -> Vec<([f64; 2], f64)> {
        [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]]
            .map(|[x, z]: [f64; 2]| {
                let grow = 4.0 - r;
                let inward = |v: f64, max: f64| if v == 0.0 { grow } else { max - grow };
                ([inward(x, 40.0), inward(z, 20.0)], r)
            })
            .to_vec()
    };
    let outer = round(&block([0.0; 3], [40.0, 30.0, 20.0]), &corners(4.0));
    let inner = block([2.0, -1.0, 2.0], [38.0, 31.0, 18.0]);
    let tube = cut(&outer, &round(&inner, &corners(2.0)));
    assert_eq!(refused(&tube).why, Refused::Closed);

    let open = cut(&tube, &block([19.0, -1.0, 15.0], [21.0, 31.0, 25.0]));
    let flat = unfold(&open);
    plain(&flat);
    assert_eq!(flat.bends.len(), 4);
    near(
        size(&flat)[0],
        4.0f64.mul_add(FRAC_PI_2 * 2.88, 2.0 * (32.0 + 12.0) - 2.0),
        1e-6,
    );
}

/// A square base of 40 mm with a flange up at X = 40 and one at Y = 40.
fn tray() -> Shape {
    let bent = |swap: bool| {
        // Outside radius 4, inside 2, around the axis at 40 and 4 up.
        let section = face(
            &[[0.0, 0.0], [0.0, 40.0], [2.0, 40.0], [2.0, 0.0]],
            |[z, y]| {
                if swap {
                    [y, 40.0, z]
                } else {
                    [40.0, y, z]
                }
            },
        );
        let along = if swap {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, -1.0, 0.0]
        };
        let at = if swap {
            [0.0, 40.0, 4.0]
        } else {
            [40.0, 0.0, 4.0]
        };
        let axis = Axis::new(
            &Point::new(at[0], at[1], at[2]),
            &Direction::new(along[0], along[1], along[2]).unwrap(),
        );
        let bend = section.revolve_op(&axis, FRAC_PI_2).shape().unwrap();
        let flange = if swap {
            block([0.0, 42.0, 4.0], [40.0, 44.0, 20.0])
        } else {
            block([42.0, 0.0, 4.0], [44.0, 40.0, 20.0])
        };
        bend.fuse(&flange).unwrap()
    };
    let base = block([0.0; 3], [40.0, 40.0, 2.0]);
    base.fuse(&bent(false)).unwrap().fuse(&bent(true)).unwrap()
}

#[test]
fn two_bends_that_meet_are_doubted_until_a_relief_parts_them() {
    let flat = unfold(&tray());
    assert_eq!(doubts(&flat), [DoubtKind::NoRelief]);
    assert!(flat.doubts[0].at.len() >= 2);
    assert_eq!(flat.bends.len(), 2);
    let [long, wide] = size(&flat);
    near(long, FRAC_PI_2.mul_add(2.88, 56.0), 1e-6);
    near(wide, long, 1e-6);

    let relieved = cut(&tray(), &block([38.0, 38.0, -1.0], [50.0, 50.0, 30.0]));
    let flat = unfold(&relieved);
    plain(&flat);
    assert_eq!(flat.bends.len(), 2);
}

#[test]
fn a_rounded_corner_is_refused_as_stretched() {
    let rounded = |low: [f64; 3], high: [f64; 3], radius: f64| {
        let block = block(low, high);
        let mut fillet = block.fillet().unwrap();
        for edge in block.edges() {
            let points = edge.sample(3).unwrap();
            let at =
                |v: fn(&Point) -> f64, to: f64| points.iter().all(|p| (v(p) - to).abs() < 1e-9);
            let [x, y, z] = [
                at(Point::x, high[0]),
                at(Point::y, high[1]),
                at(Point::z, low[2]),
            ];
            if [x, y, z].iter().filter(|on| **on).count() == 2 {
                fillet.add(radius, &edge).unwrap();
            }
        }
        fillet.build().unwrap()
    };
    let outer = rounded([0.0; 3], [40.0, 40.0, 20.0], 4.0);
    let shell = cut(
        &outer,
        &rounded([-10.0, -10.0, 2.0], [38.0, 38.0, 30.0], 2.0),
    );
    let error = refused(&shell);
    assert_eq!(error.why, Refused::Stretched);
    assert_eq!(error.at.len(), 1);
}

#[test]
fn flanges_that_would_lie_on_one_another_are_refused() {
    // One flange goes up and one down, each reaching past the corner of the base.
    let up = block([42.0, 0.0, 10.0], [44.0, 70.0, 20.0]);
    let tray = tray().fuse(&up).unwrap();
    let down = Shape::fuse(&tray, &block([0.0, 42.0, 10.0], [38.0, 44.0, 20.0])).unwrap();
    assert!(Unfolded::of(&down, None, K).is_ok(), "nothing overlaps yet");
    let mirrored = {
        let section = face(
            &[[0.0, 0.0], [0.0, 40.0], [2.0, 40.0], [2.0, 0.0]],
            |[z, x]| [x, 0.0, z],
        );
        let axis = Axis::new(
            &Point::new(0.0, 0.0, -2.0),
            &Direction::new(1.0, 0.0, 0.0).unwrap(),
        );
        let bend = section.revolve_op(&axis, FRAC_PI_2).shape().unwrap();
        bend.fuse(&block([0.0, -4.0, -20.0], [70.0, -2.0, -2.0]))
            .unwrap()
    };
    let long = block([42.0, -30.0, 10.0], [44.0, 40.0, 20.0]);
    let shape = tray.fuse(&long).unwrap().fuse(&mirrored).unwrap();
    let error = refused(&shape);
    assert_eq!(error.why, Refused::Overlap);
    assert_eq!(error.at.len(), 2);
}

#[test]
fn a_corner_without_its_radii_says_which_to_make() {
    let sharp = profile(&L, 0.0, 30.0);
    let error = refused(&sharp);
    assert_eq!(
        error.to_string(),
        "This edge has no bend. Round it inside by 2 mm and outside by 4 mm with Fillet. \
         Convert to sheet bends the edges of a hollow part at once."
    );
    assert_eq!(error.at.len(), 1);

    let outside = refused(&round(&sharp, &[([0.0, 0.0], 5.0)]));
    assert_eq!(
        outside.to_string(),
        "This edge has no bend. Round it inside by 3 mm with Fillet."
    );

    let inside = refused(&round(&sharp, &[([2.0, 2.0], 1.5)]));
    assert_eq!(
        inside.to_string(),
        "The outside of this bend doesn't follow its inside, which has a radius of 1.5 mm. \
         Round it outside by 3.5 mm with Fillet."
    );

    let alike = refused(&round(&sharp, &[([0.0, 0.0], 2.0), ([2.0, 2.0], 2.0)]));
    assert_eq!(
        alike.why,
        Refused::Uneven {
            inside: 2.0,
            outside: 4.0
        }
    );
}

#[test]
fn a_chamfered_rim_keeps_the_full_size_and_a_rounded_one_does_not_count() {
    let shape = bracket();
    let rim = |z: f64| {
        shape
            .edges()
            .find(|edge| {
                let points = edge.sample(3).unwrap();
                let on = |p: &Point| (p.x() - 60.0).abs() < 1e-9 && (p.z() - z).abs() < 1e-9;
                points.iter().all(on)
            })
            .unwrap()
    };
    let rounded = |rims: &[f64]| {
        let mut fillet = shape.fillet().unwrap();
        for z in rims {
            fillet.add(0.8, &rim(*z)).unwrap();
        }
        fillet.build().unwrap()
    };
    let below = rounded(&[0.0]);
    for (up, notes) in [(-1.0, vec![FlatNote::OtherSide]), (1.0, vec![])] {
        let base = facing(&below, [0.0, 0.0, up]);
        let flat = Unfolded::of(&below, Some(&base), K).unwrap();
        near(size(&flat)[0], 96.5239, 1e-4);
        assert_eq!((flat.flat.notes.clone(), doubts(&flat)), (notes, vec![]));
    }
    let error = refused(&rounded(&[0.0, 2.0]));
    assert_eq!(error.why, Refused::RoundedRim);
    assert!(!error.at.is_empty());
}

#[test]
fn a_rib_on_the_sheet_is_left_out_and_one_at_its_rim_refused() {
    let inside = bracket()
        .fuse(&block([20.0, 10.0, 1.0], [22.0, 20.0, 10.0]))
        .unwrap();
    let flat = unfold(&inside);
    assert_eq!(flat.flat.notes, [FlatNote::Raised(1)]);
    assert_eq!(flat.flat.cut.len(), 1);
    assert_eq!(told(&flat, 1.0 - bracket().volume() / inside.volume()), []);

    let across = bracket()
        .fuse(&block([20.0, 0.0, 1.0], [22.0, 30.0, 10.0]))
        .unwrap();
    let error = refused(&across);
    assert_eq!(error.why, Refused::Raised);
    assert_eq!(error.at.len(), 1);
}

#[test]
fn a_change_of_thickness_is_refused_or_doubted() {
    // Thicker towards the end, flush with the outside.
    let thick = bracket()
        .fuse(&block([50.0, 0.0, 0.0], [60.0, 30.0, 4.0]))
        .unwrap();
    let error = refused(&thick);
    assert_eq!(
        error.to_string(),
        "The sheet is 2 mm at the base face, but 4 mm here."
    );
    assert_eq!(error.at.len(), 1);
    // In one piece below, so only the step above tells.
    let mut stepped = vec![[60.0, 0.0], [60.0, 4.0], [50.0, 4.0], [50.0, 2.0]];
    stepped.splice(0..0, [L[0]]);
    stepped.extend(&L[3..]);
    let stepped = round(
        &profile(&stepped, 0.0, 30.0),
        &[([0.0, 0.0], 4.0), ([2.0, 2.0], 2.0)],
    );
    let changes = |thickness, here| Refused::Thickness {
        thickness,
        here: Some(here),
    };
    assert_eq!(refused(&stepped).why, changes(2.0, 4.0));

    let thin = cut(&bracket(), &block([50.0, -1.0, 1.0], [61.0, 31.0, 5.0]));
    let flat = unfold(&thin);
    let left_out = 1.0 - bracket().volume() / thin.volume();
    assert_eq!(told(&flat, left_out), [DoubtKind::Thinner]);
    near(size(&flat)[0], 96.5239, 1e-4);
}

#[test]
fn a_refusal_names_its_sizes_in_the_unit_asked_for() {
    let thick = bracket()
        .fuse(&block([50.0, 0.0, 0.0], [60.0, 30.0, 4.0]))
        .unwrap();
    let sharp = profile(&L, 0.0, 30.0);
    let uneven = round(&sharp, &[([0.0, 0.0], 3.0), ([2.0, 2.0], 2.0)]);
    for (shape, inches) in [
        (
            thick,
            "The sheet is 0.07874 in at the base face, but 0.15748 in here.",
        ),
        (
            sharp,
            "This edge has no bend. Round it inside by 0.07874 in and outside by 0.15748 in \
             with Fillet. Convert to sheet bends the edges of a hollow part at once.",
        ),
        (
            uneven,
            "The outside of this bend doesn't follow its inside, which has a radius of 0.07874 \
             in. Round it outside by 0.15748 in with Fillet.",
        ),
    ] {
        let error = refused(&shape);
        assert_eq!(error.text(LengthUnit::Inch), inches);
        assert_eq!(error.text(LengthUnit::Millimeter), error.to_string());
        assert!(error.to_string().contains("2 mm"), "{error}");
    }
}

#[test]
fn a_flange_of_another_thickness_is_named_from_either_side() {
    // A flange joined to the end of a plate, up or down and flush with its bottom or its top. Its
    // bend starts at the plate or after a flat part.
    let part = |[plate, flange]: [f64; 2], up: bool, bottom: f64, flat: f64, y: [f64; 2]| {
        let (from, x) = (30.0, 60.0 + flat + 2.0 + flange);
        let (low, high, inner) = (bottom, bottom + flange, x - flange);
        let (section, radii) = if up {
            let end = low + 30.0;
            let start = [[from, low], [x, low], [x, end]];
            let section = [&start[..], &[[inner, end], [inner, high], [from, high]]].concat();
            (section, [([x, low], 2.0 + flange), ([inner, high], 2.0)])
        } else {
            let end = high - 30.0;
            let start = [[from, low], [inner, low], [inner, end]];
            let section = [&start[..], &[[x, end], [x, high], [from, high]]].concat();
            (section, [([x, high], 2.0 + flange), ([inner, low], 2.0)])
        };
        let whole = round(&profile(&section, y[0], y[1]), &radii);
        let flange = cut(&whole, &block([20.0, -10.0, -10.0], [60.0, 90.0, 10.0]));
        let plate = block([0.0; 3], [60.0, 50.0, plate]);
        plate.fuse(&flange).unwrap()
    };
    for [plate, flange] in [[3.0, 2.0], [2.0, 3.0]] {
        for up in [true, false] {
            for bottom in [0.0, plate - flange] {
                for (flat, y) in [(0.0, [0.0, 50.0]), (0.0, [10.0, 30.0]), (6.0, [10.0, 30.0])] {
                    let shape = part([plate, flange], up, bottom, flat, y);
                    let side = if up { 1.0 } else { -1.0 };
                    for (toward, thickness, here) in [
                        ([0.0, 0.0, 1.0], plate, flange),
                        ([0.0, 0.0, -1.0], plate, flange),
                        ([side, 0.0, 0.0], flange, plate),
                        ([-side, 0.0, 0.0], flange, plate),
                    ] {
                        // The largest face of the plate, or a face of the leg.
                        let base = facing(&shape, toward);
                        let error = Unfolded::of(&shape, Some(&base), K).unwrap_err();
                        let here = Some(here);
                        let named = Refused::Thickness { thickness, here };
                        let case = format!("{plate} {flange} {up} {bottom} {flat} {toward:?}");
                        assert_eq!((error.why, error.at.len()), (named, 1), "{case}");
                    }
                }
            }
        }
    }
}

#[test]
fn bends_along_a_curve_and_cones_are_refused_by_name() {
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    // The section of a bracket turned around an axis beside it.
    let section = {
        let bracket = round(
            &profile(&L, 0.0, 30.0),
            &[([0.0, 0.0], 4.0), ([2.0, 2.0], 2.0)],
        );
        let side = facing(&bracket, [0.0, -1.0, 0.0]);
        let away = occara::geom::Transformation::translation(&Vector::new(-100.0, 0.0, 0.0));
        let moved = Shape::from_face(&side).moved_op(&away).shape().unwrap();
        moved.faces().next().unwrap()
    };
    let curved = section.revolve_op(&axis, FRAC_PI_2).shape().unwrap();
    assert_eq!(refused(&curved).why, Refused::Curved);

    // A quarter of a cone with a flat part along each of its ends.
    let slanted = [[10.0, 0.0], [12.5, 0.0], [32.5, 20.0], [30.0, 20.0]];
    let at = |turned: f64| {
        let (sin, cos) = turned.sin_cos();
        face(&slanted, |[r, z]| [r * cos, r * sin, z])
    };
    let cone = at(0.0).revolve_op(&axis, FRAC_PI_2).shape().unwrap();
    let flats = [
        at(0.0).extrude(&Vector::new(0.0, -80.0, 0.0)).unwrap(),
        at(FRAC_PI_2)
            .extrude(&Vector::new(-80.0, 0.0, 0.0))
            .unwrap(),
    ];
    let cone = cone.fuse(&flats[0]).unwrap().fuse(&flats[1]).unwrap();
    assert_eq!(refused(&cone).why, Refused::Cone);
}

#[test]
fn a_solid_that_is_no_sheet_is_refused_or_doubted() {
    let ball = |radius: f64| {
        let half = face(&[[0.0, -radius], [radius, 0.0], [0.0, radius]], |[x, z]| {
            [x, 0.0, z]
        });
        let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
        half.revolve_op(&axis, TAU).shape().unwrap()
    };
    assert_eq!(refused(&ball(5.0)).why, Refused::NoFlatFace);

    let wedge = profile(&[[0.0, 0.0], [40.0, 0.0], [40.0, 10.0]], 0.0, 30.0);
    assert_eq!(refused(&wedge).why, Refused::NoBack);

    let shape = bracket();
    let bend = shape.faces().find(|face| face.cylinder_radius().is_some());
    let error = Unfolded::of(&shape, bend.as_ref(), K).unwrap_err();
    assert_eq!(error.why, Refused::CurvedBase);

    // A groove all along the middle of the rim, which neither side shows.
    let plate = block([0.0; 3], [30.0, 30.0, 10.0]);
    let groove = profile(&[[25.0, 5.0], [31.0, 1.0], [31.0, 9.0]], -1.0, 32.0);
    let flat = unfold(&cut(&plate, &groove));
    let [DoubtKind::Volume {
        left_out: missing, ..
    }] = doubts(&flat)[..]
    else {
        panic!("{:?}", flat.doubts);
    };
    assert!(missing < -0.04, "{missing}");
}

#[test]
fn only_the_piece_with_the_base_is_laid_flat() {
    let far = block([200.0, 0.0, 0.0], [210.0, 10.0, 1.0]);
    let two = bracket().fuse(&far).unwrap();
    let flat = unfold(&two);
    assert_eq!(doubts(&flat), [DoubtKind::OtherPieces(1)]);
    near(size(&flat)[0], 96.5239, 1e-4);
}

#[test]
fn a_file_has_its_bends_on_layers_of_their_own_when_wanted() {
    let flat = unfold(&z_shape());
    let file = flat.dxf(true).unwrap();
    let count = |text: &str, file: &str| file.lines().filter(|line| *line == text).count();
    // Once in the table of layers and once with the line.
    assert_eq!((count("BEND_UP", &file), count("BEND_DOWN", &file)), (2, 2));
    let bare = flat.dxf(false).unwrap();
    assert_eq!((count("BEND_UP", &bare), count("BEND_DOWN", &bare)), (0, 0));
    assert_eq!(count("LINE", &file), count("LINE", &bare) + 2);
}

#[test]
fn a_flat_plate_is_its_own_pattern() {
    let plate = block([0.0; 3], [120.0, 80.0, 4.0]);
    let flat = unfold(&cut(
        &plate,
        &rod([30.0, 30.0, -1.0], [0.0, 0.0, 1.0], 5.0, 9.0),
    ));
    plain(&flat);
    assert_eq!((size(&flat), flat.bends.len()), ([120.0, 80.0], 0));
    near(area(&flat), 25.0f64.mul_add(-PI, 9600.0), 1e-6);
}

#[test]
fn faces_split_along_a_curve_or_across_a_bend_make_one_sheet() {
    let up = [0.0, 0.0, 1.0];
    let tool = rod([10.0, 15.0, -5.0], up, 7.0, 10.0);
    let whole = bracket();
    // The piece cut out and put back leaves its rim on the flat part and on the bend.
    let split = cut(&whole, &tool)
        .fuse(&whole.common(&tool).unwrap())
        .unwrap();
    assert!(
        split.faces().count() > whole.faces().count(),
        "nothing was split"
    );
    let flat = unfold(&split);
    plain(&flat);
    near(size(&flat)[0], 96.5239, 1e-4);
    assert_eq!((flat.bends.len(), flat.bends[0].lines.len()), (1, 1));
    near(area(&flat), area(&unfold(&whole)), 1e-3);
}

/// The middle of the bracket's bend, towards its outside.
const OUTWARDS: [f64; 3] = [-1.0, 0.0, -1.0];

#[test]
fn a_hole_wholly_inside_a_bend_is_in_the_file_at_its_larger_size() {
    let shape = cut(&bracket(), &rod([4.0, 15.0, 4.0], OUTWARDS, 1.0, 10.0));
    for up in [1.0, -1.0] {
        let base = facing(&shape, [0.0, 0.0, up]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        // 30 degrees to both sides on the inside, asin(1/4) on the outside.
        let [inside, outside] = [0.5f64, 0.25].map(|sin| 2.88 * sin.asin());
        let [DoubtKind::Wider(by)] = doubts(&flat)[..] else {
            panic!("{:?}", flat.doubts);
        };
        near(by, inside - outside, 0.05);
        let [low, high] = bounds([&flat.flat.cut[1]]).unwrap();
        near(high[0] - low[0], 2.0 * inside, 0.02);
        near(high[1] - low[1], 2.0, 0.02);
        let [x, y, _] = middles(&flat)[0];
        near(x, 2.88f64.mul_add(-FRAC_PI_4, 4.0), 0.01);
        near(y, 15.0, 0.01);
    }
}

#[test]
fn a_pocket_wholly_inside_a_bend_is_told_of_from_either_side() {
    let axis = [4.0, 15.0, 4.0];
    let from = 4.0 - 3.0 * FRAC_1_SQRT_2;
    let within = cut(&bracket(), &rod(axis, OUTWARDS, 1.0, 3.0));
    let without = cut(&bracket(), &rod([from, 15.0, from], OUTWARDS, 1.0, 10.0));
    for (shape, near) in [(within, 1.0), (without, -1.0)] {
        for up in [1.0, -1.0] {
            let base = facing(&shape, [0.0, 0.0, up]);
            let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
            let (note, pockets) = if (up - near).abs() < 0.5 {
                (FlatNote::Pockets(1), 1)
            } else {
                (FlatNote::OtherPockets(1), 0)
            };
            assert_eq!(flat.flat.notes, [note]);
            assert_eq!((flat.flat.pockets.len(), doubts(&flat)), (pockets, vec![]));
        }
    }
}

/// The bracket with pockets of `inside` from above and of `outside` from below, each from one
/// corner to the other, that meet in the middle of the sheet.
fn pocketed(inside: &[[[f64; 2]; 2]], outside: &[[[f64; 2]; 2]]) -> Unfolded {
    let pocket = |corners: &[[f64; 2]; 2], low: f64, high: f64| {
        let [[x, y], [to_x, to_y]] = *corners;
        block([x, y, low], [to_x, to_y, high])
    };
    let inside = inside.iter().map(|corners| pocket(corners, 0.8, 5.0));
    let outside = outside.iter().map(|corners| pocket(corners, -1.0, 1.2));
    let shape = inside
        .chain(outside)
        .fold(bracket(), |shape, tool| cut(&shape, &tool));
    let base = facing(&shape, [0.0, 0.0, 1.0]);
    Unfolded::of(&shape, Some(&base), K).unwrap()
}

#[test]
fn an_opening_two_pockets_lead_to_is_cut_once() {
    let bent = [[3.0, 2.0], [12.0, 10.0]];
    let shared = [[5.0, 8.0], [9.0, 16.0]];
    let beyond = [[5.0, 3.0], [9.0, 5.0]];
    // Both run into the bend.
    let second = [[3.0, 14.0], [12.0, 22.0]];
    let flat = pocketed(
        &[bent, second],
        &[beyond, shared, [[5.0, 19.0], [9.0, 21.0]]],
    );
    assert_eq!((flat.flat.cut.len(), flat.flat.pockets.len()), (4, 2));
    assert!(doubts(&flat).contains(&DoubtKind::Shared));

    // The other one lies in the flat part, before or after the first in the solid.
    let shared = [[10.0, 6.0], [26.0, 11.0]];
    let second = [[18.0, 7.0], [24.0, 10.5]];
    for inside in [[bent, second], [second, bent]] {
        let flat = pocketed(&inside, &[beyond, shared]);
        assert_eq!((flat.flat.cut.len(), flat.flat.pockets.len()), (3, 1));
        assert!(doubts(&flat).contains(&DoubtKind::Shared));
    }
}

#[test]
fn a_hole_across_a_bend_says_how_much_narrower_it_is_inside() {
    // A bend around (22, 22) with a radius of 20 mm inside and a hole through its middle.
    let corners = [
        [0.0, 0.0],
        [60.0, 0.0],
        [60.0, 2.0],
        [2.0, 2.0],
        [2.0, 60.0],
        [0.0, 60.0],
    ];
    let bend = round(
        &profile(&corners, 0.0, 30.0),
        &[([0.0, 0.0], 22.0), ([2.0, 2.0], 20.0)],
    );
    let hole = |far: f64, turn: f64| {
        let way = -FRAC_1_SQRT_2;
        let along = Direction::new(way * turn, 0.0, way * turn).unwrap();
        Point::new(far.mul_add(way, 22.0), 15.0, far.mul_add(way, 22.0)).plane_axis_with(&along)
    };
    let chamfer = |far, turn| Shape::cone(&hole(far, turn), 2.0, 3.0, 1.0).unwrap();
    let through = Shape::cylinder(&hole(10.0, 1.0), 2.0, 20.0).unwrap();
    let plain = cut(&bend, &through);
    let shape = cut(&cut(&plain, &chamfer(21.5, 1.0)), &chamfer(20.5, -1.0));
    let wider = |shape: &Shape| {
        let flat = unfold(shape);
        assert_eq!(flat.flat.cut.len(), 2);
        let by = doubts(&flat).into_iter().find_map(|kind| match kind {
            DoubtKind::Wider(by) => Some(by),
            _ => None,
        });
        by.unwrap_or_else(|| panic!("{:?}", flat.doubts))
    };
    // The bend alone pulls both sides apart by a fifth of a millimeter, the chamfers have 0.5.
    let (before, by) = (wider(&plain), wider(&shape));
    assert!(before < 0.25 && by > 0.49, "{before} {by}");
}

#[test]
fn a_hole_across_a_bend_and_a_collar_behind_it_is_told_of() {
    // A sleeve on the outside of the flat part, with a hole that reaches over the bend.
    let sleeve = rod([8.5, 15.0, 0.0], [0.0, 0.0, -1.0], 4.4, 4.0);
    // On the inside it is wider, and runs into the bend there.
    let hole = |x: f64, radius: f64| {
        let wide = rod([x, 15.0, 1.0], [0.0, 0.0, 1.0], 2.6, 9.0);
        wide.fuse(&rod([x, 15.0, -9.0], [0.0, 0.0, 1.0], radius, 20.0))
            .unwrap()
    };
    let shape = cut(&bracket().fuse(&sleeve).unwrap(), &hole(6.0, 1.7));
    let from = |z: f64| Unfolded::of(&shape, Some(&facing(&shape, [0.0, 0.0, z])), K).unwrap();
    let inside = from(1.0);
    assert_eq!(inside.flat.cut.len(), 1);
    assert!(inside.flat.pockets.is_empty());
    let notes = [FlatNote::RaisedHoles(1), FlatNote::Raised(1)];
    assert_eq!(inside.flat.notes, notes);
    // Seen on the sleeve it is a hole like any other.
    let outside = from(-1.0);
    assert_eq!(outside.flat.notes, [FlatNote::Raised(1)]);
    near(outside.flat.cut[1].area().abs(), 1.7 * 1.7 * PI, 0.05);
}

#[test]
fn a_hole_of_the_other_side_that_ends_at_the_rim_is_told_of() {
    // From the lower face at a slant out of the rim at x = 60.
    let bore = rod([54.0, 15.0, -2.0], [2.0, 0.0, 1.0], 0.5, 12.0);
    let shape = cut(&bracket(), &bore);
    let base = facing(&shape, [0.0, 0.0, 1.0]);
    let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
    assert_eq!(flat.flat.cut.len(), 1);
    assert_eq!(doubts(&flat), [DoubtKind::AtRim]);
    assert!(!flat.doubts[0].at.is_empty());
}

/// A 40 mm square of 2 mm with tabs 15 mm wide and 10 mm long at its edge at X = 40, bent up with
/// a radius of 2 mm inside, each by an angle and from a Y on.
fn tabs(tabs: [(f64, f64); 2]) -> Shape {
    let tab = |(angle, y): (f64, f64)| {
        let corners = [[0.0, y], [0.0, y + 15.0], [2.0, y + 15.0], [2.0, y]];
        let section = face(&corners, |[z, y]| [40.0, y, z]);
        let along = Direction::new(0.0, -1.0, 0.0).unwrap();
        let axis = Axis::new(&Point::new(40.0, 0.0, 4.0), &along);
        let bend = section.revolve_op(&axis, angle).shape().unwrap();
        let (sin, cos) = angle.sin_cos();
        let at = |radius: f64, on: f64| {
            [
                radius.mul_add(sin, on.mul_add(cos, 40.0)),
                radius.mul_add(-cos, on.mul_add(sin, 4.0)),
            ]
        };
        let leg = [at(4.0, 0.0), at(4.0, 10.0), at(2.0, 10.0), at(2.0, 0.0)];
        bend.fuse(&profile(&leg, y, 15.0)).unwrap()
    };
    let base = block([0.0; 3], [40.0, 40.0, 2.0]);
    let one = base.fuse(&tab(tabs[0])).unwrap();
    one.fuse(&tab(tabs[1])).unwrap()
}

#[test]
fn tabs_of_one_edge_bent_by_different_angles_are_two_bends() {
    let shape = tabs([(FRAC_PI_2, 0.0), (FRAC_PI_4, 25.0)]);
    for up in [1.0, -1.0] {
        let base = facing(&shape, [0.0, 0.0, up]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        plain(&flat);
        assert_eq!(flat.bends.len(), 2);
        for (angle, y) in [(FRAC_PI_2, 7.5), (FRAC_PI_4, 32.5)] {
            let bend = flat
                .bends
                .iter()
                .find(|bend| (bend.angle - angle).abs() < 1e-6);
            let bend = bend.unwrap_or_else(|| panic!("no bend by {angle}: {:?}", flat.bends));
            assert_eq!(
                (bend.up, bend.faces.len(), bend.lines.len()),
                (up > 0.0, 2, 1)
            );
            let [a, b] = bend.lines[0].map(|p| placed(&flat, p));
            near(f64::midpoint(a[1], b[1]), y, 1e-6);
            near(a[0], (2.88 * angle).mul_add(0.5, 40.0), 1e-6);
            near(b[0], a[0], 1e-9);
        }
    }
}

#[test]
fn touching_tabs_of_one_edge_bent_by_different_angles_are_refused_from_every_face() {
    for angles in [[FRAC_PI_2, PI / 6.0], [PI / 3.0, FRAC_PI_2]] {
        let two = tabs([(angles[0], 0.0), (angles[1], 15.0)]);
        // Each side of the bend is two faces that share an arc, then one like an L.
        let one = two.unify_same_domain().shape().unwrap();
        for (shape, count) in [(&two, 2), (&one, 1)] {
            let turned = |angle: f64| [-angle.sin(), 0.0, angle.cos()];
            for normal in [turned(0.0), turned(angles[0]), turned(angles[1])] {
                for side in [1.0, -1.0] {
                    let base = facing(shape, normal.map(|n| n * side));
                    let error = Unfolded::of(shape, Some(&base), K).unwrap_err();
                    assert_eq!((error.why, error.at.len()), (Refused::TwoAngles, count));
                }
            }
        }
    }

    // By one angle they are one tab.
    let same = tabs([(FRAC_PI_2, 0.0), (FRAC_PI_2, 15.0)]);
    let flat = unfold(&same);
    plain(&flat);
    let [bend] = flat.bends.as_slice() else {
        panic!("not one bend: {:?}", flat.bends);
    };
    assert_eq!((bend.lines.len(), bend.faces.len()), (1, 4));
}

#[test]
fn a_countersink_over_split_faces_is_cut_at_its_through_size() {
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let sink = |deep: f64| {
        let axis = Point::new(20.0, 15.0, deep).plane_axis_with(&up);
        Shape::cone(&axis, 2.75, 5.5, 4.0 - deep).unwrap()
    };
    let bore = rod([20.0, 15.0, 1.5], [0.0, 0.0, 1.0], 5.5, 5.0);
    let through = rod([20.0, 15.0, -1.0], [0.0, 0.0, 1.0], 2.75, 9.0);
    let whole = block([0.0; 3], [40.0, 30.0, 4.0]);
    let halves = block([0.0; 3], [20.0, 30.0, 4.0])
        .fuse(&block([20.0, 0.0, 0.0], [40.0, 30.0, 4.0]))
        .unwrap();
    // A piece cut out of the top and put back leaves the bottom in one piece.
    let piece = block([-1.0, -1.0, 2.0], [20.0, 31.0, 5.0]);
    let top = cut(&whole, &piece)
        .fuse(&whole.common(&piece).unwrap())
        .unwrap();
    for larger in [sink(1.25), bore] {
        for plate in [&whole, &halves, &top] {
            let shape = cut(&cut(plate, &through), &larger);
            for up in [1.0, -1.0] {
                let base = facing(&shape, [0.0, 0.0, up]);
                let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
                assert_eq!(flat.flat.notes, [FlatNote::Narrowed(1)]);
                assert_eq!(flat.flat.cut.len(), 2);
                let hole = 2.75 * 2.75 * PI;
                near(flat.flat.cut[1].area().abs(), hole, 1e-6);
                let sheet = 4.0 * (1200.0 - hole);
                assert_eq!(told(&flat, 1.0 - sheet / shape.volume()), []);
            }
        }
    }
}

/// The largest flat face that looks about straight up or down.
fn facing_about(shape: &Shape, up: f64) -> Face {
    let faces = shape.faces().filter(|face| {
        let own = FaceNormal::Outward.of(face);
        own.is_some_and(|own| own.z * up > 0.99999)
    });
    faces
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("a face looks that way")
}

/// Faces of a file from elsewhere that are a little off the plane they should share.
#[test]
fn a_hole_through_inexact_faces_is_cut_at_its_through_size() {
    let along = |up: f64| Direction::new(0.0, 0.0, up).unwrap();
    let cone = |z: f64, up: f64, [from, to]: [f64; 2], high: f64| {
        let axis = Point::new(20.0, 15.0, z).plane_axis_with(&along(up));
        Shape::cone(&axis, from, to, high).unwrap()
    };
    let through = rod([20.0, 15.0, -1.0], [0.0, 0.0, 1.0], 2.75, 9.0);
    // Deeper than the plate, so nothing is left of a face that lies a little higher.
    let chamfer = |z: f64, up: f64| cone(z, up, [2.75, 3.75], 1.0);
    let chamfers = chamfer(3.5, 1.0).fuse(&chamfer(0.5, -1.0)).unwrap();
    let sink = cone(1.25, 1.0, [2.75, 6.0], 3.25);
    let degrees = 0.05f64.to_radians().tan();
    // How far the lower and the upper side rise, behind the split at x = 20 or all the way.
    for (split, low, high) in [
        (true, 1e-5 / 20.0, 1e-5 / 20.0),
        (true, degrees, degrees),
        (true, 0.0, -degrees / 5.0),
        (false, degrees, 0.0),
        (false, 0.0, degrees),
    ] {
        let corners = if split {
            let far = [low, high].map(|rise| 20.0 * rise);
            vec![
                [0.0, 0.0],
                [20.0, 0.0],
                [40.0, far[0]],
                [40.0, 4.0 + far[1]],
                [20.0, 4.0],
                [0.0, 4.0],
            ]
        } else {
            let far = [low, high].map(|rise| 40.0 * rise);
            vec![[0.0, 0.0], [40.0, far[0]], [40.0, 4.0 + far[1]], [0.0, 4.0]]
        };
        let plate = profile(&corners, 0.0, 30.0);
        // A window with chamfers along both of its rims, each as high as the plate is there.
        let window = cut(&plate, &block([4.0, 5.0, -1.0], [36.0, 25.0, 6.0]));
        let mut chamfer = window.chamfer().unwrap();
        for edge in window.edges() {
            let points = edge.sample(3).unwrap();
            let within = |p: &Point| (3.0..37.0).contains(&p.x()) && (4.0..26.0).contains(&p.y());
            let upright = (points[0].z() - points[2].z()).abs() > 1.0;
            if points.iter().all(within) && !upright {
                chamfer.add(0.5, &edge).unwrap();
            }
        }
        let window = chamfer.build().unwrap();
        for up in [1.0, -1.0] {
            let flat = Unfolded::of(&window, Some(&facing_about(&window, up)), K).unwrap();
            assert_eq!(
                flat.flat.notes,
                [FlatNote::Narrowed(1)],
                "{split} {low} {high} {up}"
            );
            near(flat.flat.cut[1].area().abs(), 32.0 * 20.0, 0.1);
        }
        for wider in [&chamfers, &sink] {
            let shape = cut(&cut(&plate, &through), wider);
            for up in [1.0, -1.0] {
                let faces = shape.faces().filter(|face| {
                    let own = FaceNormal::Outward.of(face);
                    own.is_some_and(|own| own.z * up > 0.99999)
                });
                for base in faces {
                    let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
                    let case = format!("{split} {low} {high} {up}: {:?}", flat.flat.notes);
                    assert_eq!(flat.flat.notes, [FlatNote::Narrowed(1)], "{case}");
                    assert_eq!(flat.flat.cut.len(), 2, "{case}");
                    let area = flat.flat.cut[1].area().abs();
                    // Lines take the place of the circle the kernel has no name for.
                    assert!((area - 2.75 * 2.75 * PI).abs() < 0.05, "{area} {case}");
                }
            }
        }
    }
}

#[test]
fn an_open_notch_that_ends_in_a_bend_keeps_its_larger_size() {
    // Straight up through the base, 1 mm of it past the end of the flat part at x = 4.
    let shape = cut(&bracket(), &block([3.0, -1.0, -5.0], [10.0, 5.0, 10.0]));
    let [outside, inside] = [0.25f64, 0.5].map(|sin| 2.88 * sin.asin());
    for (up, z) in [(1.0, 2.0), (-1.0, 0.0)] {
        let base = facing(&shape, [0.0, 0.0, up]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        let [DoubtKind::Wider(by)] = doubts(&flat)[..] else {
            panic!("{:?} {:?}", flat.doubts, flat.flat.notes);
        };
        near(by, inside - outside, 1e-3);
        assert!(!flat.doubts[0].at.is_empty());
        assert_eq!(flat.flat.notes, []);
        let end = 2.88f64.mul_add(-FRAC_PI_2, 4.0 - 36.0);
        same_places(
            &corners(&flat),
            &[
                [end, 0.0, z],
                [end, 30.0, z],
                [60.0, 30.0, z],
                [60.0, 0.0, z],
                [10.0, 0.0, z],
                [10.0, 5.0, z],
                [4.0 - inside, 5.0, z],
                [4.0 - inside, 0.0, z],
            ],
        );
    }
}

#[test]
fn a_sheet_that_ends_in_a_bend_is_doubted_and_a_rounded_side_over_one_is_not() {
    // Nothing but a piece of the bend is left of the flange.
    let short = cut(&bracket(), &block([-1.0, -1.0, -1.0], [3.0, 31.0, 50.0]));
    let [outside, inside] = [0.25f64, 0.5].map(f64::asin);
    for (up, end) in [(1.0, inside), (-1.0, outside)] {
        let base = facing(&short, [0.0, 0.0, up]);
        let flat = Unfolded::of(&short, Some(&base), K).unwrap();
        // The bend holds what its middle is long, 3 mm from its axis.
        let sheet = 60.0 * end.mul_add(3.0, 56.0);
        let left_out = 1.0 - sheet / short.volume();
        // Up to 0.5 % nothing is said.
        let doubts = if left_out.abs() > 0.005 {
            told(&flat, left_out)
        } else {
            doubts(&flat)
        };
        assert_eq!(doubts, [DoubtKind::SlantedRim]);
        near(size(&flat)[0], end.mul_add(2.88, 56.0), 1e-6);
    }

    let shape = bracket();
    // The side at Y = 0 rounded along the inside or the outside, over the flat parts and the bend.
    for (radius, level) in [(2.0, 2.0), (4.0, 0.0)] {
        let mut fillet = shape.fillet().unwrap();
        for edge in shape.edges() {
            let along = |p: &Point| {
                let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
                let bent = near((p.x() - 4.0).hypot(p.z() - 4.0), radius);
                let on = |v: f64, w: f64| near(v, level) && w > 4.0 - 1e-6;
                let bent = bent && p.x() < 4.0 + 1e-6 && p.z() < 4.0 + 1e-6;
                near(p.y(), 0.0) && (bent || on(p.x(), p.z()) || on(p.z(), p.x()))
            };
            if edge.sample(3).unwrap().iter().all(along) {
                fillet.add(0.5, &edge).unwrap();
            }
        }
        let rounded = fillet.build().unwrap();
        assert!(rounded.volume() < shape.volume() - 1.0);
        for up in [1.0, -1.0] {
            let base = facing(&rounded, [0.0, 0.0, up]);
            let flat = Unfolded::of(&rounded, Some(&base), K).unwrap();
            assert_eq!(doubts(&flat), []);
            let [long, wide] = size(&flat);
            near(long, 96.5239, 1e-4);
            near(wide, 30.0, 1e-6);
        }
    }
}

#[test]
fn material_past_the_edge_is_told_of_wherever_it_is() {
    let plate = block([0.0; 3], [60.0, 100.0, 2.0]);
    let tab = |y: f64| block([59.0, y, 0.5], [80.0, y + 20.0, 1.5]);
    let along = [1.0, 0.0, 0.0];
    // In the middle of the bend's side, halfway between its inside and its outside.
    let bend = 4.0 - 3.0 * FRAC_1_SQRT_2;
    for (shape, long, wide) in [
        // 400 mm3 on a plate of 12,000. A pin is too small a share of its bracket.
        (plate.fuse(&tab(10.0)).unwrap(), 100.0, 60.0),
        (plate.fuse(&tab(40.0)).unwrap(), 100.0, 60.0),
        (
            bracket()
                .fuse(&rod([59.0, 8.0, 1.0], along, 0.75, 11.0))
                .unwrap(),
            96.5239,
            30.0,
        ),
        (
            bracket()
                .fuse(&rod([bend, 1.0, bend], [0.0, -1.0, 0.0], 0.4, 8.0))
                .unwrap(),
            96.5239,
            30.0,
        ),
    ] {
        for up in [1.0, -1.0] {
            let base = facing(&shape, [0.0, 0.0, up]);
            let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
            let doubts = if wide > 30.0 {
                told(&flat, 400.0 / 12_400.0)
            } else {
                doubts(&flat)
            };
            assert_eq!(doubts, [DoubtKind::PastRim]);
            assert!(!flat.doubts[0].at.is_empty());
            near(size(&flat)[0], long, 1e-4);
            near(size(&flat)[1], wide, 1e-6);
        }
    }
}

/// 30 mm square and 10 mm thick with a groove along the middle of a rim, which takes 500 mm3 off
/// it and shows on neither side.
fn grooved() -> Shape {
    let plate = block([0.0; 3], [30.0, 30.0, 10.0]);
    let groove = profile(&[[25.0, 5.0], [31.0, 1.0], [31.0, 9.0]], -1.0, 32.0);
    cut(&plate, &groove)
}

#[test]
fn a_note_explains_only_its_own_share_of_material() {
    let up = [0.0, 0.0, 1.0];
    let at = |z: f64| [10.0, 12.0, z];
    let direction = Direction::new(0.0, 0.0, 1.0).unwrap();
    let through = rod(at(-1.0), up, 2.0, 30.0);
    let sink = Shape::cone(
        &Point::new(10.0, 12.0, 6.0).plane_axis_with(&direction),
        2.0,
        6.0,
        4.0,
    );
    let sunk = |plate: &Shape| cut(&cut(plate, &through), sink.as_ref().unwrap());
    let pocket = |plate: &Shape| cut(plate, &rod(at(7.0), up, 4.0, 9.0));
    let below = |plate: &Shape| cut(plate, &rod(at(-1.0), up, 4.0, 5.0));
    let boss = |plate: &Shape| plate.fuse(&rod(at(9.0), up, 4.0, 15.0)).unwrap();
    let bored = |plate: &Shape| cut(&boss(plate), &through);
    let ball = |plate: &Shape| {
        let half = face(&[[0.0, -5.0], [5.0, 0.0], [0.0, 5.0]], |[x, z]| [x, 0.0, z]);
        let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
        let tip = half.revolve_op(&axis, TAU).shape().unwrap();
        let to = occara::geom::Transformation::translation(&Vector::new(10.0, 12.0, 10.0));
        cut(plate, &tip.moved_op(&to).shape().unwrap())
    };
    let hole = 4.0 * PI * 10.0;
    type Feature<'a> = &'a dyn Fn(&Shape) -> Shape;
    let features: [(Feature<'_>, f64); 6] = [
        (&sunk, hole),
        (&pocket, 0.0),
        (&below, 0.0),
        (&boss, 0.0),
        (&bored, hole),
        (&ball, 0.0),
    ];
    let whole = block([0.0; 3], [30.0, 30.0, 10.0]);
    for (n, (feature, cut_out)) in features.into_iter().enumerate() {
        let base = |shape: &Shape| {
            let faces = shape.faces().filter(|face| {
                let own = FaceNormal::Outward.of(face).filter(|own| own.z > 0.99);
                own.is_some() && (face.centroid().unwrap().z() - 10.0).abs() < 1e-6
            });
            faces.max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        };
        let fine = feature(&whole);
        let flat = Unfolded::of(&fine, base(&fine).as_ref(), K).unwrap();
        let more = fine.volume() - (9000.0 - cut_out);
        assert_eq!((n, told(&flat, more / fine.volume())), (n, vec![]));
        assert!(!flat.flat.notes.is_empty());

        let shape = feature(&grooved());
        let flat = Unfolded::of(&shape, base(&shape).as_ref(), K).unwrap();
        assert!(!flat.flat.notes.is_empty());
        let [DoubtKind::Volume { left_out, told }] = doubts(&flat)[..] else {
            panic!("{n}: {:?} {:?}", flat.doubts, flat.flat.notes);
        };
        let more = shape.volume() - (9000.0 - cut_out);
        near(left_out, more / shape.volume(), 1e-6);
        assert!(!told, "{n}: the groove is no part of the note");
    }
}

#[test]
fn a_dome_larger_than_its_thin_sheet_is_accounted_for() {
    let post = rod([3.0, 3.0, 0.5], [0.0, 0.0, 1.0], 2.5, 5.5);
    let mut fillet = post.fillet().unwrap();
    let top = post.edges().find(|edge| {
        let points = edge.sample(5).unwrap();
        points.iter().all(|p| (p.z() - 6.0).abs() < 1e-6)
    });
    fillet.add(2.4, &top.unwrap()).unwrap();
    // Far from the origin, as parts of an assembly often are.
    let part = block([0.0; 3], [12.0, 12.0, 1.0])
        .fuse(&fillet.build().unwrap())
        .unwrap();
    let away = occara::geom::Transformation::translation(&Vector::new(9e3, -7e3, 5e3));
    for shape in [&part, &part.moved_op(&away).shape().unwrap()] {
        let base = facing(shape, [0.0, 0.0, -1.0]);
        let flat = Unfolded::of(shape, Some(&base), K).unwrap();
        assert_eq!(flat.flat.notes, [FlatNote::Raised(1)]);
        assert_eq!(told(&flat, 1.0 - 144.0 / shape.volume()), []);
    }
}

#[test]
fn a_clear_hole_through_what_stands_on_the_sheet_is_cut_at_its_through_size() {
    let up = [0.0, 0.0, 1.0];
    let post = |low: f64, high: f64| {
        let post = rod([30.0, 12.0, low], up, 5.0, high - low);
        bracket().fuse(&post).unwrap()
    };
    let raised = |sides: usize| FlatNote::Raised(sides);
    let clear = |z: f64, radius: f64| rod([30.0, 12.0, z], up, radius, 30.0);
    let bushing = cut(&post(-6.0, 8.0), &clear(-10.0, 2.0));
    let sunk = cut(&bushing, &clear(5.0, 3.0));
    let nut = cut(&post(1.0, 8.0), &clear(-10.0, 2.0));
    let slanted = rod([28.0, 12.0, -10.0], [0.1, 0.0, 1.0], 2.0, 30.0);
    let slanted = cut(&post(-6.0, 8.0), &slanted);
    let narrowed = FlatNote::Narrowed(1);
    let missing = FlatNote::RaisedHoles(1);
    for (n, (shape, notes, cuts)) in [
        (post(-6.0, 8.0), vec![raised(2)], 1),
        (bushing, vec![raised(2)], 2),
        (sunk, vec![raised(2), narrowed], 2),
        (nut, vec![raised(1)], 2),
        (slanted, vec![missing, raised(2)], 1),
    ]
    .into_iter()
    .enumerate()
    {
        for up in [1.0, -1.0] {
            let base = facing(&shape, [0.0, 0.0, up]);
            let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
            assert_eq!((n, &flat.flat.notes), (n, &notes));
            assert_eq!(flat.flat.cut.len(), cuts, "{n}");
            if cuts == 2 {
                let [Curve2::Arc { radius, .. }] = flat.flat.cut[1].curves[..] else {
                    panic!("not a circle: {:?}", flat.flat.cut[1]);
                };
                near(radius, 2.0, 1e-9);
                let at = [30.0, 12.0, 1.0 + up];
                same_places(&middles(&flat), &[at]);
            }
            let left_out = 1.0 - area(&flat) * 2.0 / shape.volume();
            // The bend is laid out a little longer than its middle.
            let [DoubtKind::Volume { left_out: by, told }] = doubts(&flat)[..] else {
                panic!("{n}: {:?}", flat.doubts);
            };
            near(by, left_out, 5e-3);
            assert!(told, "{n}");
        }
    }
}

#[test]
fn a_part_that_is_mostly_no_sheet_is_refused_as_one() {
    let up = [0.0, 0.0, 1.0];
    let post = |high: f64| {
        let post = rod([10.0, 12.0, 1.0], up, 4.0, high);
        block([0.0; 3], [30.0, 30.0, 2.0]).fuse(&post).unwrap()
    };
    // The post has 16 pi mm3 more for each mm over the plate of 1800.
    let below = |shape: &Shape| Unfolded::of(shape, Some(&facing(shape, [0.0, 0.0, -1.0])), K);
    let flat = below(&post(36.0)).unwrap();
    let more = 16.0 * PI * 35.0;
    assert_eq!(told(&flat, more / (1800.0 + more)), []);
    let error = below(&post(38.0)).unwrap_err();
    let more = 16.0 * PI * 37.0;
    let Refused::NoSheet { left_out } = error.why else {
        panic!("{error:?}");
    };
    near(left_out, more / (1800.0 + more), 1e-6);
    assert_eq!(
        error.to_string(),
        "This part is not one bent sheet: its flat pattern would leave out 51 % of it. Pick \
         another base face, or export a flat face of it as DXF."
    );
    assert!(!error.at.is_empty());
}

/// A shape that is the same from no side: a corner of the flange is cut off, and one hole lies near
/// an end of the flange and another one in the base.
#[test]
fn holes_and_corners_lie_where_they_belong_from_every_side() {
    let shape = [
        block([-1.0, 20.0, 31.0], [3.0, 31.0, 41.0]),
        rod([-5.0, 5.0, 30.0], [1.0, 0.0, 0.0], 1.5, 10.0),
        rod([45.0, 22.0, -5.0], [0.0, 0.0, 1.0], 2.5, 10.0),
    ]
    .iter()
    .fold(bracket(), |shape, tool| cut(&shape, tool));
    let bent = 2.88 * FRAC_PI_2;
    // How far a point of the other leg lies from the corner of the flat parts at 4, laid flat.
    let onward = |far: f64| 4.0 - bent - (far - 4.0);
    for (up, z) in [(1.0, 2.0), (-1.0, 0.0)] {
        let base = facing(&shape, [0.0, 0.0, up]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        plain(&flat);
        assert_eq!(flat.bends[0].up, up > 0.0);
        same_places(
            &corners(&flat),
            &[
                [60.0, 0.0, z],
                [60.0, 30.0, z],
                [onward(31.0), 30.0, z],
                [onward(31.0), 20.0, z],
                [onward(40.0), 20.0, z],
                [onward(40.0), 0.0, z],
            ],
        );
        same_places(&middles(&flat), &[[onward(30.0), 5.0, z], [45.0, 22.0, z]]);
    }
    for (up, x) in [(1.0, 2.0), (-1.0, 0.0)] {
        let base = facing(&shape, [up, 0.0, 0.0]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        plain(&flat);
        assert_eq!(flat.bends[0].up, up > 0.0);
        same_places(
            &corners(&flat),
            &[
                [x, 0.0, onward(60.0)],
                [x, 30.0, onward(60.0)],
                [x, 30.0, 31.0],
                [x, 20.0, 31.0],
                [x, 20.0, 40.0],
                [x, 0.0, 40.0],
            ],
        );
        same_places(&middles(&flat), &[[x, 5.0, 30.0], [x, 22.0, onward(45.0)]]);
    }
}

#[test]
fn a_sheet_bent_up_and_down_keeps_its_holes_on_their_side() {
    // One hole in each flat part, none in the middle of its width.
    let shape = [
        rod([10.0, 4.0, -5.0], [0.0, 0.0, 1.0], 1.0, 10.0),
        rod([25.0, 19.0, 11.0], [1.0, 0.0, 0.0], 1.5, 10.0),
        rod([50.0, 7.0, 15.0], [0.0, 0.0, 1.0], 2.0, 10.0),
    ]
    .iter()
    .fold(z_shape(), |shape, tool| cut(&shape, tool));
    let bent = 1.88 * FRAC_PI_2;
    // The base ends at x = 29, the upright goes from 3 to 19 and the top starts at x = 33.
    let upright = |z: f64| 29.0 + bent + (z - 3.0);
    let top = |x: f64| upright(19.0) + bent + (x - 33.0);
    for (up, z) in [(1.0, 2.0), (-1.0, 0.0)] {
        let low = |face: &Face| {
            let own = FaceNormal::Outward.of(face);
            own.is_some_and(|own| own.z * up > 0.99)
                && (face.centroid().unwrap().z() - z).abs() < 1e-6
        };
        let base = shape.faces().find(low).unwrap();
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        plain(&flat);
        assert_eq!(
            flat.bends.iter().map(|b| b.up).collect::<Vec<_>>(),
            [up > 0.0, up < 0.0]
        );
        same_places(
            &middles(&flat),
            &[
                [10.0, 4.0, z],
                [upright(11.0), 19.0, z],
                [top(50.0), 7.0, z],
            ],
        );
        same_places(
            &corners(&flat),
            &[
                [0.0, 0.0, z],
                [0.0, 25.0, z],
                [top(60.0), 25.0, z],
                [top(60.0), 0.0, z],
            ],
        );
    }
}

#[test]
fn holes_across_a_bend_joined_by_a_cross_hole_are_cut_once_each() {
    let hole = |y: f64| rod([5.0, y, -5.0], [0.0, 0.0, 1.0], 2.0, 10.0);
    let cross = rod([5.0, 9.0, 1.0], [0.0, 1.0, 0.0], 0.4, 12.0);
    let shape = [hole(9.0), hole(21.0), cross]
        .iter()
        .fold(bracket(), |shape, tool| cut(&shape, tool));
    for up in [1.0, -1.0] {
        let base = facing(&shape, [0.0, 0.0, up]);
        let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
        assert_eq!((flat.flat.cut.len(), flat.flat.pockets.len()), (3, 0));
        let kinds = doubts(&flat);
        let [DoubtKind::Wider(_), DoubtKind::Wider(_)] = kinds[..] else {
            panic!("{kinds:?}");
        };
    }
}

#[test]
fn a_bore_from_the_side_neither_doubles_a_hole_nor_makes_it_slanted() {
    // Through the flat part, and through the bend.
    for (x, wider) in [(30.0, false), (4.5, true)] {
        let hole = |y: f64| rod([x, y, -5.0], [0.0, 0.0, 1.0], 0.6, 14.0);
        let shape = cut(&cut(&bracket(), &hole(8.0)), &hole(22.0));
        // Narrower and wider than the holes, from the rim and from the first one to the second.
        for (radius, from, length) in [(0.4, -1.0, 23.0), (0.8, -1.0, 23.0), (0.8, 8.0, 14.0)] {
            let bore = rod([x, from, 1.0], [0.0, 1.0, 0.0], radius, length);
            let shape = cut(&shape, &bore);
            for up in [1.0, -1.0] {
                let base = facing(&shape, [0.0, 0.0, up]);
                let flat = Unfolded::of(&shape, Some(&base), K).unwrap();
                assert_eq!((flat.flat.cut.len(), flat.flat.pockets.len()), (3, 0));
                let mut kinds = doubts(&flat);
                // The bore itself, 0.7 % of the part.
                kinds.retain(|kind| !matches!(kind, DoubtKind::Volume { left_out, .. } if (-0.008..0.0).contains(left_out)));
                let wide = |kind: &DoubtKind| matches!(kind, DoubtKind::Wider(_));
                assert!(kinds.iter().all(wide), "{kinds:?}");
                assert_eq!(kinds.len(), if wider { 2 } else { 0 });
                assert_eq!(flat.flat.notes, []);
            }
        }
    }
}

/// One wider than the bore cuts its walls in two, which leads from it to the outside of the hub.
#[test]
fn a_set_screw_through_a_hub_opens_only_its_bore() {
    let up = [0.0, 0.0, 1.0];
    let hub = bracket().fuse(&rod([35.0, 15.0, 1.0], up, 5.0, 11.0));
    let hub = cut(&hub.unwrap(), &rod([35.0, 15.0, -5.0], up, 2.0, 30.0));
    let screw = |radius: f64, way: f64| rod([35.0, 15.0, 7.0], [0.3 * way, way, 0.0], radius, 8.0);
    for radius in [1.0, 2.5] {
        let once = cut(&hub, &screw(radius, 1.0));
        let through = cut(&once, &screw(radius, -1.0));
        for (shape, up) in [
            (&once, 1.0),
            (&once, -1.0),
            (&through, 1.0),
            (&through, -1.0),
        ] {
            let base = facing(shape, [0.0, 0.0, up]);
            let flat = Unfolded::of(shape, Some(&base), K).unwrap().flat;
            assert_eq!(
                (flat.cut.len(), flat.pockets.len()),
                (2, 0),
                "{radius} {up}"
            );
            near(flat.cut[1].area().abs(), 4.0 * PI, 1e-6);
        }
    }
}

#[test]
fn what_cannot_be_laid_flat_is_refused_for_the_right_reason() {
    let shape = bracket();
    for k_factor in [-0.1, 1.1, 44.0, f64::NAN, f64::INFINITY] {
        let error = Unfolded::of(&shape, None, k_factor).unwrap_err();
        assert_eq!(error.why, Refused::KFactor);
    }
    let stranger = facing(&z_shape(), [0.0, 0.0, 1.0]);
    let error = Unfolded::of(&shape, Some(&stranger), K).unwrap_err();
    assert_eq!(error.why, Refused::OtherBase);

    // A curl by 318 degrees around the origin, whose sheet comes from a bend the other way.
    let section = face(
        &[[3.0, 0.0], [5.0, 0.0], [5.0, 10.0], [3.0, 10.0]],
        |[x, y]| [x, y, 0.0],
    );
    let turned = |x: f64, y: f64, degrees: f64| {
        let along = Direction::new(0.0, y, 0.0).unwrap();
        let axis = Axis::new(&Point::new(x, 0.0, 0.0), &along);
        let turned = section.revolve_op(&axis, degrees.to_radians());
        turned.shape().unwrap()
    };
    let curl = turned(0.0, -1.0, 318.0).fuse(&turned(6.0, -1.0, 90.0));
    let curl = curl.unwrap();
    let curl = curl.fuse(&block([6.0, 0.0, -3.0], [30.0, 10.0, -1.0]));
    assert_eq!(refused(&curl.unwrap()).why, Refused::Rolled);

    // The largest face of the two is the one of the ball.
    let half = face(&[[0.0, -50.0], [50.0, 0.0], [0.0, 50.0]], |[x, z]| {
        [x, 0.0, z]
    });
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    let top = half.revolve_op(&axis, TAU).shape().unwrap();
    let away = occara::geom::Transformation::translation(&Vector::new(300.0, 0.0, 0.0));
    let two = shape.fuse(&top.moved_op(&away).shape().unwrap()).unwrap();
    assert_eq!(doubts(&unfold(&two)), [DoubtKind::OtherPieces(1)]);
}

/// A cover of 400 by 300 mm with 12 by 10 holes and a flange along two sides.
#[test]
fn a_cover_full_of_holes_keeps_every_one() {
    let corners = [
        [0.0, 0.0],
        [400.0, 0.0],
        [400.0, 30.0],
        [398.0, 30.0],
        [398.0, 2.0],
        [2.0, 2.0],
        [2.0, 30.0],
        [0.0, 30.0],
    ];
    let rounded = [
        ([0.0, 0.0], 4.0),
        ([400.0, 0.0], 4.0),
        ([398.0, 2.0], 2.0),
        ([2.0, 2.0], 2.0),
    ];
    let cover = round(&profile(&corners, 0.0, 300.0), &rounded);
    let holes = (0..12).flat_map(|x| (0..10).map(move |y| [x, y].map(f64::from)));
    let shape = holes.fold(cover, |cover, [x, y]| {
        let at = [30.0f64.mul_add(x, 30.0), 28.0f64.mul_add(y, 20.0), -1.0];
        cut(&cover, &rod(at, [0.0, 0.0, 1.0], 5.0, 5.0))
    });
    let flat = unfold(&shape);
    plain(&flat);
    assert_eq!((flat.flat.cut.len(), flat.bends.len()), (121, 2));
}

#[test]
fn an_unfolded_sheet_can_cross_threads() {
    const fn crosses<T: Send + Sync>() {}
    crosses::<Unfolded>();
    crosses::<UnfoldError>();
}

#[test]
fn crossing_tongues_are_refused_even_where_their_edge_samples_meet() {
    // At 90 degrees the bends take L in the flat. The tongues then occupy
    // x=50..55, y=-40..0 and x=40..80, y=-15..-10. No corner lies inside.
    let length = FRAC_PI_2 * 2.88;
    let base = block([0.; 3], [40., 40., 2.]);
    let section = [[0., 0.], [0., 40.], [2., 40.], [2., 0.]];
    let bend = |face: Face, at: Point, along: Direction| {
        face.revolve_op(&Axis::new(&at, &along), FRAC_PI_2)
            .shape()
            .unwrap()
    };
    let up = bend(
        face(&section, |[z, y]| [40., y, z]),
        Point::new(40., 0., 4.),
        Direction::new(0., -1., 0.).unwrap(),
    );
    let down = bend(
        face(&section, |[z, x]| [x, 0., z]),
        Point::new(0., 0., -2.),
        Direction::x(),
    );
    let shape = base
        .fuse(&up)
        .unwrap()
        .fuse(&down)
        .unwrap()
        .fuse(&block([42., 0., 4.], [44., 40., 20.]))
        .unwrap()
        .fuse(&block([0., -4., -20.], [40., -2., -2.]))
        .unwrap()
        .fuse(&block([42., -40., 14. - length], [44., 0., 19. - length]))
        .unwrap();
    let top = |shape: &Shape| Unfolded::of(shape, Some(&facing(shape, [0., 0., 1.])), K);
    assert!(top(&shape).is_ok());
    let crossed = shape
        .fuse(&block([40., -4., length - 17.], [80., -2., length - 12.]))
        .unwrap();
    let error = top(&crossed).unwrap_err();
    assert_eq!(error.why, Refused::Overlap);
}
