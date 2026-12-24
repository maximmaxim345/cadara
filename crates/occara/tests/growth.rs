use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Growth, Shape, ShapeHistory, Wire};
use wasm_bindgen_test::*;

/// A box from the origin to `size`.
fn cuboid(size: [f64; 3]) -> Shape {
    let corners = [
        Point::new(0.0, 0.0, 0.0),
        Point::new(size[0], 0.0, 0.0),
        Point::new(size[0], size[1], 0.0),
        Point::new(0.0, size[1], 0.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size[2]))
        .unwrap()
}

#[test]
#[wasm_bindgen_test]
fn a_grown_box_is_a_larger_box_with_a_full_history() {
    wasm_libc::init();
    let solid = cuboid([4.0, 6.0, 8.0]);
    let growth = solid.grow_op(0.5, Growth::default(), &|| false);
    let grown = growth.shape().unwrap();
    assert!((grown.volume() - 5.0 * 7.0 * 9.0).abs() < 1e-9);
    assert_eq!(grown.faces().count(), 6);
    let subshapes = solid
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(solid.edges().map(|e| Shape::from_edge(&e)))
        .chain(solid.vertices().map(|v| Shape::from_vertex(&v)));
    for sub in subshapes {
        assert_eq!(growth.modified(&sub).len(), 1);
        assert!(!growth.is_deleted(&sub));
    }
    assert!((solid.volume() - 192.0).abs() < 1e-9);
}

#[test]
#[wasm_bindgen_test]
fn a_grown_cylinder_keeps_its_rims_sharp() {
    wasm_libc::init();
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let grown = Shape::cylinder(&axis, 5.0, 20.0)
        .unwrap()
        .grow_op(0.2, Growth::default(), &|| false)
        .shape()
        .unwrap();
    let expected = std::f64::consts::PI * 5.2 * 5.2 * 20.4;
    assert!((grown.volume() - expected).abs() < 1e-6);
    assert_eq!(grown.faces().count(), 3);
}

/// A cylinder up from `at`.
fn upright(at: [f64; 3], radius: f64, height: f64) -> Shape {
    let axis = Point::new(at[0], at[1], at[2]).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, radius, height).unwrap()
}

/// How many faces and edges of `solid` became one of `grown`, two or more, and none.
fn images(solid: &Shape, growth: &impl ShapeHistory) -> [usize; 3] {
    let subshapes = solid
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(solid.edges().map(|e| Shape::from_edge(&e)));
    let mut counts = [0; 3];
    for sub in subshapes {
        match growth.modified(&sub).len() {
            0 => counts[2] += 1,
            1 => counts[0] += 1,
            _ => counts[1] += 1,
        }
    }
    counts
}

#[test]
#[wasm_bindgen_test]
fn a_solid_without_its_hollow_shares_the_outer_faces() {
    wasm_libc::init();
    let hollow = cuboid([4.0; 3])
        .transform_op(&Transformation::translation(&Vector::new(3.0, 3.0, 3.0)))
        .shape()
        .unwrap();
    let solid = cuboid([10.0; 3]).subtract(&hollow).unwrap();
    assert!((solid.volume() - 936.0).abs() < 1e-9);
    let filled = solid.without_hollows().unwrap();
    assert!((filled.volume() - 1000.0).abs() < 1e-9);
    assert_eq!(filled.faces().count(), 6);
    assert!(filled.faces().all(|face| solid
        .faces()
        .any(|f| Shape::from_face(&f).is_same(&Shape::from_face(&face)))));
    let open = cuboid([10.0; 3]);
    assert!(open.without_hollows().unwrap().is_same(&open));
}

#[test]
#[wasm_bindgen_test]
fn a_hole_that_closes_is_filled_and_a_wider_one_stays() {
    wasm_libc::init();
    let without_closing = Growth {
        without_closing: true,
        ..Growth::default()
    };
    // One through hole and one with a floor, both 0.6 wide, and one 4 wide.
    let drilled = cuboid([20.0, 10.0, 10.0])
        .subtract(&upright([3.0, 5.0, -1.0], 0.3, 12.0))
        .unwrap()
        .subtract(&upright([6.0, 5.0, 4.0], 0.3, 12.0))
        .unwrap()
        .subtract(&upright([14.0, 5.0, -1.0], 2.0, 12.0))
        .unwrap();
    assert_eq!(
        [0.2, 0.4].map(|gap| drilled.closes_by(gap)),
        [Some(false), Some(true)]
    );
    let growth = drilled.grow_op(0.4, without_closing, &|| false);
    let grown = growth.shape().unwrap();
    let expected = 20.8f64.mul_add(10.8 * 10.8, -std::f64::consts::PI * 1.6 * 1.6 * 10.8);
    assert!(
        (grown.volume() - expected).abs() < 1e-6,
        "{}",
        grown.volume()
    );
    // The walls, seams and rims of the two small holes and the floor are gone.
    assert_eq!(images(&drilled, &growth), [6 + 12 + 1 + 3, 0, 3 + 6]);
    // Nothing closes at a smaller gap.
    assert!(drilled
        .grow_op(0.2, without_closing, &|| false)
        .shape()
        .is_err());
}

#[test]
#[wasm_bindgen_test]
fn a_round_face_grown_in_halves_is_whole_after() {
    wasm_libc::init();
    let split_round = Growth {
        split_round: true,
        ..Growth::default()
    };
    let solid = upright([0.0; 3], 5.0, 20.0);
    let growth = solid.grow_op(0.2, split_round, &|| false);
    let grown = growth.shape().unwrap();
    let expected = std::f64::consts::PI * 5.2 * 5.2 * 20.4;
    assert!((grown.volume() - expected).abs() < 1e-6);
    assert_eq!([grown.faces().count(), grown.edges().count()], [3, 3]);
    assert_eq!(images(&solid, &growth), [6, 0, 0]);
}

#[test]
#[wasm_bindgen_test]
fn a_growth_told_to_stop_fails() {
    wasm_libc::init();
    let solid = cuboid([4.0, 6.0, 8.0]);
    let asked = std::cell::Cell::new(0);
    let stop = || {
        asked.set(asked.get() + 1);
        true
    };
    let growth = solid.grow_op(0.5, Growth::default(), &stop);
    assert!(growth.shape().is_err());
    assert!(asked.get() > 0);
}

/// A block with a hole drilled 0.25 mm deep and 0.8 mm wide into its top at 118 degrees, with the tip whole or cut
/// off at a radius of `flat`.
fn drilled(flat: f64) -> Shape {
    let slope = 59.0_f64.to_radians().tan();
    let tip = Point::new(5.0, 5.0, 9.75).plane_axis_with(&Direction::new(0.0, 0.0, -1.0).unwrap());
    cuboid([10.0; 3])
        .subtract(&upright([5.0, 5.0, 9.75], 0.4, 1.0))
        .unwrap()
        .subtract(&Shape::cone(&tip, 0.4, flat, (0.4 - flat) / slope).unwrap())
        .unwrap()
}

/// The kernel moves the face under a removed wall on past where the wall was, which opens a hole again.
#[test]
#[wasm_bindgen_test]
fn a_shallow_drilled_hole_closes_with_its_tip() {
    wasm_libc::init();
    let without_closing = Growth {
        without_closing: true,
        ..Growth::default()
    };
    let whole = drilled(0.0);
    let grown = whole
        .grow_op(0.4, without_closing, &|| false)
        .shape()
        .unwrap();
    assert!(
        (grown.volume() - 10.8_f64.powi(3)).abs() < 1e-6,
        "{}",
        grown.volume()
    );
    let room = grown.shell_distance(&whole).unwrap();
    assert!((room - 0.4).abs() < 1e-6, "{room}");
    // Without its point the tip is no floor of the wall, and what comes out has to be measured.
    let cut_off = drilled(0.1);
    if let Ok(grown) = cut_off.grow_op(0.4, without_closing, &|| false).shape() {
        let room = grown.shell_distance(&cut_off).unwrap();
        assert!(room < 0.3, "{room}");
    }
}

/// The kernel asks as often on every device, so a limit on it ends the same growths everywhere.
#[test]
#[wasm_bindgen_test]
fn the_kernel_asks_as_often_natively_as_on_the_web() {
    wasm_libc::init();
    let keyed = upright([0.0; 3], 5.0, 20.0)
        .subtract(
            &cuboid([3.0, 3.0, 22.0])
                .transform_op(&Transformation::translation(&Vector::new(3.0, -1.5, -1.0)))
                .shape()
                .unwrap(),
        )
        .unwrap();
    let asks = [(drilled(0.0), true, false), (keyed, false, true)].map(
        |(solid, without_closing, split_round)| {
            let how = Growth {
                without_closing,
                split_round,
                ..Growth::default()
            };
            let asked = std::cell::Cell::new(0);
            let stop = || {
                asked.set(asked.get() + 1);
                false
            };
            solid.grow_op(0.4, how, &stop).shape().unwrap();
            asked.get()
        },
    );
    assert_eq!(asks, [831, 244]);
}

/// The kernel crashed on the slivers these leave between them.
#[test]
fn two_crossed_rods_grown_in_halves_fail_without_a_crash() {
    let split_round = Growth {
        split_round: true,
        ..Growth::default()
    };
    let turned = Direction::new(0.866, 0.5, 0.0).unwrap();
    let axis = Point::new(-8.66, -5.0, 10.0).plane_axis_with(&turned);
    let across = Shape::cylinder(&axis, 3.0, 20.0).unwrap();
    let rods = upright([0.0; 3], 5.0, 20.0).fuse(&across).unwrap();
    assert!(rods.grow_op(1.0, split_round, &|| false).shape().is_err());
}

/// Splitting this one loses the curve of an edge on a face, on which the kernel crashed.
#[test]
fn a_hole_with_a_pyramid_for_a_floor_fails_without_a_crash() {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
    let split_round = Growth {
        split_round: true,
        ..Growth::default()
    };
    let origin = Point::new(0.0, 0.0, 0.0);
    let up = origin.axis_with(&Direction::z());
    let moved = |solid: &Shape, by: &Transformation| solid.transform_op(by).shape().unwrap();
    let to = |x, y, z| Transformation::translation(&Vector::new(x, y, z));
    // A round pin from 8.9 to 11, turned from its outline.
    let corners = [[0.0, 11.0], [0.3, 11.0], [0.3, 8.9], [0.0, 8.9]];
    let at = |i: usize| Point::new(corners[i % 4][0], 0.0, corners[i % 4][1]);
    let outline: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&at(i), &at(i + 1)).unwrap())
        .collect();
    let outline: Vec<&dyn AddableToWire> =
        outline.iter().map(|e| e as &dyn AddableToWire).collect();
    let mut pin = Wire::new(&outline)
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&up, TAU)
        .shape()
        .unwrap();
    // Four planes that rise at 45 degrees from the middle cut it to a point at its lower end.
    let under = moved(
        &moved(&cuboid([40.0, 40.0, 20.0]), &to(-20.0, -20.0, -20.0)),
        &Transformation::rotation(&origin.axis_with(&Direction::y()), -FRAC_PI_4),
    );
    for turn in 0..4 {
        let turned = Transformation::rotation(&up, f64::from(turn) * FRAC_PI_2);
        pin = pin
            .subtract(&moved(&moved(&under, &turned), &to(0.0, 0.0, 9.5)))
            .unwrap();
    }
    let block = moved(&cuboid([20.0, 20.0, 10.0]), &to(-10.0, -10.0, 0.0));
    let solid = block.subtract(&pin).unwrap();
    assert!(solid.grow_op(0.2, split_round, &|| false).shape().is_err());
}
