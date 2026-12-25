#![allow(clippy::disallowed_methods)]

use occara::geom::{Direction, PlaneAxis, Point, Transformation, Vector};
use occara::pipe_shell::{Orientation, PipeShell};
use occara::shape::{Edge, Face, FaceVolumes, Line, Loft, Measures, PointState, Shape, Wire};
use occara::step::{Content, Product};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

/// A box from the origin to `(x, y, z)`.
fn cuboid(x: f64, y: f64, z: f64) -> Shape {
    let corners = [
        Point::new(0.0, 0.0, 0.0),
        Point::new(x, 0.0, 0.0),
        Point::new(x, y, 0.0),
        Point::new(0.0, y, 0.0),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, z))
        .unwrap()
}

fn polygon(corners: &[[f64; 3]]) -> Face {
    let corners: Vec<Point> = corners
        .iter()
        .map(|[x, y, z]| Point::new(*x, *y, *z))
        .collect();
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % corners.len()]).unwrap())
        .collect();
    let edges: Vec<_> = edges.iter().map(|e| e as _).collect();
    Face::from_wires(&Wire::new(&edges).unwrap(), &[]).unwrap()
}

/// A disc of `radius` around `(x, y, z)` across `normal`.
fn disc([x, y, z]: [f64; 3], normal: &Direction, radius: f64) -> Face {
    let rim = Edge::circle(&Point::new(x, y, z), normal, radius).unwrap();
    Face::from_wires(&Wire::new(&[&rim]).unwrap(), &[]).unwrap()
}

fn z_axis() -> occara::geom::Axis {
    Point::origin().axis_with(&Direction::z())
}

/// The part of `solid` below `height`.
fn below(solid: &Shape, height: f64) -> Shape {
    let plane = Shape::from_face(&disc([0.0, 0.0, height], &Direction::z(), 200.0));
    solid
        .split_op(&[plane])
        .shape()
        .unwrap()
        .solids()
        .into_iter()
        .min_by(|a, b| lowest(a).total_cmp(&lowest(b)))
        .unwrap()
}

fn lowest(shape: &Shape) -> f64 {
    shape.bounding_box().unwrap().0[2]
}

/// `shape` after a STEP export and import.
fn imported(shape: &Shape) -> Shape {
    let file = occara::step::write(&Product {
        name: "Part".into(),
        content: Content::Part(shape.clone(), None),
    })
    .unwrap();
    occara::step::read(&file).unwrap().solids[0].shape.clone()
}

/// The mean of `f` over `count` even steps from 0 to 1.
fn mean(count: u32, f: impl Fn(f64) -> f64) -> f64 {
    let count = f64::from(count);
    let mut sum = 0.0;
    let mut at = 0.5;
    while at < count {
        sum += f(at / count);
        at += 1.0;
    }
    sum / count
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

/// Checks that `shape` measures as `expected`, off by at most `digits` of it.
fn assert_measures(shape: &Shape, expected: Measures, digits: f64) {
    let measured = shape.measures().unwrap();
    let size = expected.area.sqrt();
    let off = [
        (measured.area - expected.area) / expected.area,
        (measured.volume - expected.volume) / expected.volume,
        (measured.center[0] - expected.center[0]) / size,
        (measured.center[1] - expected.center[1]) / size,
        (measured.center[2] - expected.center[2]) / size,
    ];
    assert!(
        off.iter().all(|off| off.abs() <= digits),
        "{measured:?} is off from {expected:?} by {off:?}"
    );
    if !shape.solids().is_empty() {
        let by_faces = FaceVolumes::default().volume(shape);
        assert!(
            (by_faces - expected.volume).abs() <= digits * expected.volume,
            "the faces add up to {by_faces}, not {}",
            expected.volume
        );
    }
}

/// Measure shows six digits.
const SIX_DIGITS: f64 = 1e-6;

fn assert_properties(shape: &Shape, volume: f64, area: f64, center: [f64; 3]) {
    let expected = Measures {
        area,
        volume,
        center,
    };
    assert_measures(shape, expected, 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn hole_takes_its_volume_and_adds_its_wall() {
    wasm_libc::init();
    let (r, depth) = (1.0, 4.0);
    let axis = Point::new(7.0, 2.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = cuboid(10.0, 4.0, depth)
        .subtract(&Shape::cylinder(&axis, r, depth + 2.0).unwrap())
        .unwrap();
    let (whole, hole) = (40.0 * depth, PI * r * r * depth);
    let volume = whole - hole;
    assert_properties(
        &drilled,
        volume,
        2.0 * (40.0 + 10.0 * depth + 4.0 * depth) - 2.0 * PI * r * r + 2.0 * PI * r * depth,
        [(whole * 5.0 - hole * 7.0) / volume, 2.0, depth / 2.0],
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn measures_hold_where_two_cylinders_cross() {
    wasm_libc::init();
    let along = |start: Point, direction: Direction| {
        Shape::cylinder(&start.plane_axis_with(&direction), 1.0, 4.0).unwrap()
    };
    let shared = along(Point::new(0.0, 0.0, -2.0), Direction::z())
        .intersect(&along(Point::new(-2.0, 0.0, 0.0), Direction::x()))
        .unwrap();
    let volume = shared.measures().unwrap().volume;
    assert!((volume - 16.0 / 3.0).abs() < 1e-5, "{volume}");
}

#[wasm_bindgen_test(unsupported = test)]
fn separate_solids_add_up() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    assert_eq!(both.solids().len(), 2);
    assert!(both.is_closed_solid());
    assert_properties(&both, 3.0, 6.0 + 10.0, [(0.5 + 2.0 * 11.0) / 3.0, 0.5, 0.5]);
}

#[wasm_bindgen_test(unsupported = test)]
fn only_closed_solids_enclose_a_volume() {
    wasm_libc::init();
    let solid = cuboid(1.0, 1.0, 1.0);
    let face = Shape::from_face(&solid.faces().next().unwrap());
    assert!(solid.is_closed_solid());
    assert!(!face.is_closed_solid());
}

#[wasm_bindgen_test(unsupported = test)]
fn points_are_classified_against_every_solid() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    let points = [
        [0.5, 0.5, 0.5],
        [11.5, 0.5, 0.5],
        [1.0, 0.5, 0.5],
        [5.0, 0.5, 0.5],
    ];
    assert_eq!(
        both.classify_points(&points, 1e-7),
        Some(vec![
            PointState::Inside,
            PointState::Inside,
            PointState::On,
            PointState::Outside
        ])
    );
    let inner = cuboid(1.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(1.0, 1.0, 1.0)))
        .shape()
        .unwrap();
    let hollow = cuboid(3.0, 3.0, 3.0).subtract(&inner).unwrap();
    assert_eq!(
        hollow.classify_points(&[[1.5, 1.5, 1.5], [0.5, 1.5, 1.5]], 1e-7),
        Some(vec![PointState::Outside, PointState::Inside])
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_measures_its_area_and_no_volume() {
    wasm_libc::init();
    let face = Shape::from_face(&disc([3.0, 4.0, 5.0], &Direction::y(), 2.0));
    let measured = face.measures().unwrap();
    assert!((measured.area - 4.0 * PI).abs() < 1e-9, "{measured:?}");
    assert_eq!((measured.volume, measured.center), (0.0, [0.0; 3]));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_step_solid_of_bare_triangles_measures_what_they_enclose() {
    wasm_libc::init();
    let read = occara::step::read(include_bytes!("data/triangles-only.step")).unwrap();
    assert_eq!(read.solids.len(), 1);
    let shape = &read.solids[0].shape;
    assert_properties(shape, 80.0, 136.0, [6.0, 4.0, 4.0]);
    let tilt = Transformation::rotation(&z_axis(), PI / 2.0);
    let turned = shape.moved_op(&tilt).shape().unwrap();
    assert_properties(&turned, 80.0, 136.0, [-4.0, 6.0, 4.0]);
    let faces: f64 = shape
        .faces()
        .map(|face| Shape::from_face(&face).measures().unwrap().area)
        .sum();
    assert!((faces - 136.0).abs() < 1e-9, "{faces}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_gap_in_the_outline_of_a_face_takes_nothing_off_its_area() {
    wasm_libc::init();
    // A side of a baseline project's wheel, 1.3 mm wide with one round corner, whose edges don't
    // quite meet.
    let wall = Shape::read_binary(include_bytes!("data/outline-gap.bin")).unwrap();
    let area = 24.948_684_2 * 1.3 - (1.0 - PI / 4.0) * 0.5 * 0.5;
    let measured = wall.measures().unwrap().area;
    assert!((measured - area).abs() < 1e-3, "{measured}, not {area}");
}

/// A sliver beside a coil that touches a rod from inside, left by the cut. Its area is only rounding, so the
/// measurement never settles and has to know when to stop.
#[wasm_bindgen_test(unsupported = test)]
fn a_face_without_width_measures_nothing() {
    wasm_libc::init();
    let sliver = Shape::read_binary(include_bytes!("data/sliver-of-a-coil.bin")).unwrap();
    assert!(sliver.measures().unwrap().area < 1e-15);
    assert!(FaceVolumes::default().volume(&sliver).abs() < 1e-15);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ring_measures_whole_and_cut_flat() {
    wasm_libc::init();
    let (r, w) = (20.0, 2.0);
    let ring = disc([r, 0.0, 0.0], &Direction::y(), w)
        .revolve_op(&z_axis(), 2.0 * PI)
        .shape()
        .unwrap();
    assert_properties(
        &ring,
        2.0 * PI * PI * r * w * w,
        4.0 * PI * PI * r * w,
        [0.0; 3],
    );
    // The section below the cut is a segment of the wire's circle.
    let height: f64 = -0.7;
    let half = (-height / w).acos();
    let segment = w * w * half.sin().mul_add(-half.cos(), half);
    assert_properties(
        &below(&ring, height),
        2.0 * PI * r * segment,
        2.0 * PI * r * 2.0 * w * (half + half.sin()),
        [0.0, 0.0, -2.0 / 3.0 * (w * half.sin()).powi(3) / segment],
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ball_with_a_hole_beside_its_center_measures_what_is_left() {
    wasm_libc::init();
    let (r, hole, aside) = (10.0, 3.0, 4.0);
    let (bottom, top) = (Point::new(0.0, 0.0, -r), Point::new(0.0, 0.0, r));
    let arc = Edge::arc_of_circle(&top, &Point::new(r, 0.0, 0.0), &bottom).unwrap();
    let ball = Wire::new(&[&arc, &Edge::line(&bottom, &top).unwrap()])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&z_axis(), 2.0 * PI)
        .shape()
        .unwrap();
    let axis = Point::new(0.0, aside, -2.0 * r).plane_axis_with(&Direction::z());
    let drilled = ball
        .subtract(&Shape::cylinder(&axis, hole, 4.0 * r).unwrap())
        .unwrap();
    // Half the height of the ball `along` the hole's radius and `around` it, and how far aside that is.
    let half = |along: f64, around: f64| {
        let (sin, cos) = (2.0 * PI * around).sin_cos();
        let y = hole.mul_add(along * cos, aside);
        let x = hole * along * sin;
        (r.mul_add(r, -x.mul_add(x, y * y)).sqrt(), y)
    };
    let over_hole = |f: &dyn Fn(f64, f64) -> f64| {
        mean(1000, |square| {
            mean(64, |around| {
                let (height, y) = half(square.sqrt(), around);
                f(height, y)
            })
        }) * PI
            * hole
            * hole
    };
    let ball_volume = 4.0 / 3.0 * PI * r.powi(3);
    let removed = over_hole(&|height, _| 2.0 * height);
    let volume = ball_volume - removed;
    let caps = over_hole(&|height, _| 2.0 * r / height);
    let wall = 2.0 * PI * hole * mean(256, |around| 2.0 * half(1.0, around).0);
    let expected = Measures {
        area: (4.0 * PI).mul_add(r * r, wall - caps),
        volume,
        center: [0.0, -over_hole(&|height, y| 2.0 * height * y) / volume, 0.0],
    };
    assert_measures(&drilled, expected, SIX_DIGITS);
    assert_measures(&imported(&drilled), expected, SIX_DIGITS);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_tube_along_an_arc_measures_its_length() {
    wasm_libc::init();
    let (r, w) = (20.0, 2.0);
    let middle = r * (PI / 4.0).cos();
    let arc = Edge::arc_of_circle(
        &Point::new(r, 0.0, 0.0),
        &Point::new(middle, middle, 0.0),
        &Point::new(0.0, r, 0.0),
    )
    .unwrap();
    let section = disc([r, 0.0, 0.0], &Direction::y(), w);
    let spine = Wire::new(&[&arc]).unwrap();
    let tube = PipeShell::sweep(&section, &spine, Orientation::Perpendicular, 0.0, 0.0)
        .shape()
        .unwrap();
    // The second moment of the section around the axis, w^4 / 4 more than its area times r².
    let center = r.mul_add(r, w * w / 4.0) / (r * PI / 2.0);
    let expected = Measures {
        area: PI * PI * w * r + 2.0 * PI * w * w,
        volume: PI * PI / 2.0 * w * w * r,
        center: [center, center, 0.0],
    };
    assert_measures(&tube, expected, SIX_DIGITS);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_twisted_bar_measures_its_warped_sides() {
    wasm_libc::init();
    let (half, length) = (3.0, 30.0);
    let line = Edge::line(&Point::origin(), &Point::new(0.0, 0.0, length)).unwrap();
    let section = polygon(&[
        [-half, -half, 0.0],
        [half, -half, 0.0],
        [half, half, 0.0],
        [-half, half, 0.0],
    ]);
    let bar = PipeShell::sweep(
        &section,
        &Wire::new(&[&line]).unwrap(),
        Orientation::Perpendicular,
        2.0 * PI,
        0.0,
    )
    .shape()
    .unwrap();
    let turn = 2.0 * PI / length;
    let side = 2.0
        * half
        * length
        * mean(4096, |across| {
            (half * turn * across.mul_add(2.0, -1.0)).hypot(1.0)
        });
    let ends = 2.0 * 4.0 * half * half;
    let expected = Measures {
        area: 4.0f64.mul_add(side, ends),
        volume: 4.0 * half * half * length,
        center: [0.0, 0.0, length / 2.0],
    };
    assert_measures(&bar, expected, 3.0 * SIX_DIGITS);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_and_its_shell_measure_their_bulge() {
    wasm_libc::init();
    let (end, bulge, height, wall) = (10.0, 10.0, 5.0, 0.8);
    let section = |radius: f64, z: f64| {
        let rim = Edge::circle(&Point::new(0.0, 0.0, z), &Direction::z(), radius).unwrap();
        Wire::new(&[&rim]).unwrap()
    };
    let loft = Loft::new_solid()
        .add_wires(&[
            &section(end, 0.0),
            &section(end + bulge, height / 2.0),
            &section(end, height),
        ])
        .build()
        .unwrap();
    // The side of the loft turns the parabola through its three radii around Z.
    let radius = |t: f64| (4.0 * bulge * t).mul_add(1.0 - t, end);
    let slope = |t: f64| 4.0 * bulge * t.mul_add(-2.0, 1.0);
    let steep = |t: f64| slope(t).hypot(height);
    let volume = PI * height * mean(4096, |t| radius(t).powi(2));
    let side = 2.0 * PI * mean(4096, |t| radius(t) * steep(t));
    let center = [0.0, 0.0, height / 2.0];
    let expected = Measures {
        area: (2.0 * PI * end).mul_add(end, side),
        volume,
        center,
    };
    assert_measures(&loft, expected, SIX_DIGITS);

    let ends: Vec<Face> = loft
        .faces()
        .filter(|face| face.surface().as_plane().is_some())
        .collect();
    let shell = loft
        .shell()
        .faces_to_remove(&ends.iter().collect::<Vec<_>>())
        .offset(wall)
        .tolerance(1e-4)
        .build()
        .unwrap();
    // The outer side runs `wall` beside the parabola from one plane of the ends to the other.
    let outer = |t: f64| radius(t) + wall * height / steep(t);
    let level = |t: f64| height.mul_add(t, -(wall * slope(t) / steep(t)));
    let stretch = |t: f64| 8.0f64.mul_add(wall * bulge * height / steep(t).powi(3), 1.0);
    let (mut below, mut above) = (0.0, 0.5);
    for _ in 0..60 {
        let middle = f64::midpoint(below, above);
        if level(middle) < 0.0 {
            below = middle;
        } else {
            above = middle;
        }
    }
    let share = 2.0f64.mul_add(-below, 1.0);
    let along = |f: &dyn Fn(f64) -> f64| share * mean(4096, |t| f(share.mul_add(t, below)));
    let expected = Measures {
        area: 2.0 * PI * along(&|t| outer(t) * steep(t) * stretch(t))
            + side
            + 2.0 * PI * end.mul_add(-end, outer(below).powi(2)),
        volume: PI * height * along(&|t| outer(t).powi(2) * stretch(t)) - volume,
        center,
    };
    assert_measures(&shell, expected, SIX_DIGITS);
    assert_measures(&imported(&shell), expected, SIX_DIGITS);
}

/// A spring of round wire `w` thick around Z, and what the part of it below `height` measures.
fn spring_below(r: f64, w: f64, pitch: f64, height: f64) -> (Shape, Measures) {
    let section = disc([r, 0.0, 0.0], &Direction::y(), w);
    let spring = PipeShell::coil(&section, &z_axis(), &Direction::x(), r, pitch, 3.0)
        .shape()
        .unwrap();
    let rise = pitch / (2.0 * PI);
    // A point of the section turns up to the cut around the axis.
    let over_section = |f: &dyn Fn(f64, f64, f64) -> f64| {
        mean(2000, |square| {
            mean(64, |around| {
                let (z, x) = (2.0 * PI * around).sin_cos();
                let (z, x) = (w * square.sqrt() * z, (w * square.sqrt()).mul_add(x, r));
                f(x, z, (height - z) / rise)
            })
        }) * PI
            * w
            * w
    };
    let volume = over_section(&|x, _, turn| x * turn);
    let skin = 2.0
        * PI
        * mean(4096, |around| {
            let (sin, cos) = (2.0 * PI * around).sin_cos();
            let turn = w.mul_add(-sin, height) / rise;
            (w * w.mul_add(cos, r)).hypot(rise * w * sin) * turn
        });
    let expected = Measures {
        area: (PI * w * w).mul_add(1.0 + r / rise, skin),
        volume,
        center: [
            over_section(&|x, _, turn| x * x * turn.sin()) / volume,
            over_section(&|x, _, turn| x * x * (1.0 - turn.cos())) / volume,
            over_section(&|x, z, turn| x * turn * rise.mul_add(turn / 2.0, z)) / volume,
        ],
    };
    (below(&spring, height), expected)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_spring_cut_across_its_wire_measures_what_is_left() {
    wasm_libc::init();
    for (r, w, pitch, height) in [
        (10.0, 1.0, 5.0, 2.5),
        (5.0, 1.5, 4.0, 2.7),
        (50.0, 0.5, 6.0, 2.3),
    ] {
        let (piece, expected) = spring_below(r, w, pitch, height);
        assert_measures(&piece, expected, 3.0 * SIX_DIGITS);
        assert_measures(&imported(&piece), expected, 3.0 * SIX_DIGITS);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_threaded_rod_measures_its_groove() {
    wasm_libc::init();
    let (pitch, length, r, depth, half) = (2.5, 20.0, 5.0, 1.0, 0.6);
    // The groove reaches past the rod, where it is wider.
    let tool = polygon(&[
        [r - depth, 0.0, 0.0],
        [r + 0.5, 0.0, -0.9],
        [r + 0.5, 0.0, 0.9],
    ]);
    let tool = PipeShell::coil(&tool, &z_axis(), &Direction::x(), r, pitch, 12.0)
        .shape()
        .unwrap()
        .moved_op(&Transformation::translation(&Vector::new(0.0, 0.0, -5.0)))
        .shape()
        .unwrap();
    let rod = Point::origin().plane_axis_with(&Direction::z());
    let rod = Shape::cylinder(&rod, r, length).unwrap();
    let threaded = rod.subtract(&tool).unwrap();
    let rise = pitch / (2.0 * PI);
    let turns = length / rise;
    // The groove's section times the distance of its centroid from the axis.
    let groove = half * depth * depth.mul_add(-1.0 / 3.0, r);
    let flank = mean(4096, |across| {
        let x = depth.mul_add(across - 1.0, r);
        (x * half.hypot(depth)).hypot(rise * depth)
    });
    let expected = Measures {
        area: 2.0 * PI * r * length - r * 2.0 * half * turns
            + 2.0 * flank * turns
            + 2.0 * (PI * r).mul_add(r, -(groove / rise)),
        volume: (PI * r * r).mul_add(length, -(turns * groove)),
        center: [0.0, 0.0, length / 2.0],
    };
    assert_measures(&threaded, expected, 3.0 * SIX_DIGITS);
    assert_measures(&imported(&threaded), expected, 3.0 * SIX_DIGITS);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_line_crosses_every_solid_in_order() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    let line = |point, direction| Line { point, direction };
    let lines = [
        line([5.0, 0.5, 0.5], [1.0, 0.0, 0.0]),
        line([5.0, 0.5, 0.5], [0.0, 0.0, 1.0]),
        // Along an edge line of the faces, where a crossing counts twice.
        line(
            [0.0, 0.0, 0.0],
            [
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
            ],
        ),
    ];
    let spans = both.spans_along(&lines, 1e-7).unwrap();
    assert_eq!(spans[0].len(), 2, "{spans:?}");
    for (at, expected) in spans[0].iter().flatten().zip([-5.0, -4.0, 5.0, 7.0]) {
        assert_close(*at, expected);
    }
    assert!(spans[1].is_empty() && spans[2].is_empty(), "{spans:?}");
    // Straight through the seam of a cylinder.
    let axis = PlaneAxis::new(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
    );
    let round = Shape::cylinder(&axis, 2.0, 4.0).unwrap();
    let across = [
        line([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        line([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ];
    for spans in round.spans_along(&across, 1e-7).unwrap() {
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_close(spans[0][0], -2.0);
        assert_close(spans[0][1], 2.0);
    }
}
