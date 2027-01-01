//! Which bodies of a part stay together because no straight pull takes them apart.

mod common;

use common::{ball, block, cylinder, init, prism};
use model_io::interlock::{held, held_in_slices, Held, Snap, WORK};
use model_io::print::Printable;
use model_io::slices::at_once;
use nalgebra::Matrix3;
use occara::geom::{Axis, Direction, Point, Transformation, Vector};
use occara::pipe_shell::PipeShell;
use occara::shape::{Edge, Face, Shape, Wire};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

fn read(bodies: &[Shape]) -> Vec<Printable> {
    let read = bodies.iter().map(|body| Printable::of(body).unwrap());
    read.collect()
}

fn found(bodies: &[Shape], work: usize) -> Held {
    held(&read(bodies).iter().collect::<Vec<_>>(), &[], work)
}

/// The bodies that stay together, after a look that came to its end.
fn pieces(bodies: &[Shape]) -> Vec<Vec<usize>> {
    let found = found(bodies, WORK);
    assert!(!found.unchecked);
    found.pieces
}

const APART: [Vec<usize>; 0] = [];

fn turned(shape: &Shape, around: &Direction, degrees: f64) -> Shape {
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), around);
    let turn = Transformation::rotation(&axis, degrees.to_radians());
    shape.transform_op(&turn).shape().unwrap()
}

/// `body` in a direction that is none of the axes.
fn slanted(body: &Shape) -> Shape {
    turned(&turned(body, &Direction::x(), 25.0), &Direction::z(), 35.0)
}

/// Two leaves whose three knuckles turn around a pin with 0.2 mm of play, along Z. `held` gives
/// the pin a head at both ends.
fn hinge(x: f64, held: bool) -> Vec<Shape> {
    let knuckle = |from: f64, to: f64, leaf: f64| {
        let round = cylinder([x, 0.0, from], 5.0, to - from);
        let flat = block([x + leaf.min(0.0), -5.0, from], [20.0, 4.0, to - from]);
        round.fuse(&flat).unwrap()
    };
    let bore = cylinder([x, 0.0, -1.0], 2.2, 32.0);
    let ends = knuckle(0.0, 9.8, 20.0).fuse(&knuckle(20.2, 30.0, 20.0));
    let web = block([x + 7.0, -5.0, 0.0], [13.0, 4.0, 30.0]);
    let outer = ends.unwrap().fuse(&web).unwrap().subtract(&bore).unwrap();
    let inner = knuckle(10.0, 20.0, -20.0).subtract(&bore).unwrap();
    let mut pin = cylinder([x, 0.0, -1.0], 2.0, 32.0);
    if held {
        for end in [-3.0, 30.2] {
            pin = pin.fuse(&cylinder([x, 0.0, end], 4.0, 2.8)).unwrap();
        }
    }
    vec![outer, inner, pin]
}

/// A block around a ball with 0.2 mm of play, open where the ball rises over its top at `top`.
fn socket(top: f64) -> [Shape; 2] {
    let around = block([-12.0, -12.0, -12.0], [24.0, 24.0, 12.0 + top]);
    [around.subtract(&ball(8.2)).unwrap(), ball(8.0)]
}

/// A box without a top and the lid whose rim reaches into it with 0.1 mm of play.
fn lidded_box() -> Vec<Shape> {
    let hollow = block([2.0, 2.0, 2.0], [36.0, 26.0, 20.0]);
    let body = block([0.0, 0.0, 0.0], [40.0, 30.0, 20.0]);
    let rim = block([2.1, 2.1, 16.0], [35.8, 25.8, 4.0]);
    let lid = block([0.0, 0.0, 20.0], [40.0, 30.0, 2.0]);
    vec![body.subtract(&hollow).unwrap(), lid.fuse(&rim).unwrap()]
}

/// A plate with a bore and the bolt through it, both along Z.
fn bolted() -> Vec<Shape> {
    let plate = block([-10.0, -10.0, 0.0], [20.0, 20.0, 5.0]);
    let bolt = cylinder([0.0, 0.0, -10.0], 3.0, 15.0);
    let head = cylinder([0.0, 0.0, 5.0], 5.5, 3.0);
    vec![
        plate
            .subtract(&cylinder([0.0, 0.0, -1.0], 3.0, 7.0))
            .unwrap(),
        bolt.fuse(&head).unwrap(),
    ]
}

#[test]
fn a_hinge_stays_together_unless_its_pin_slides_out() {
    init();
    assert_eq!(pieces(&hinge(0.0, true)), [[0, 1, 2]]);
    assert_eq!(pieces(&hinge(0.0, false)), APART);
}

#[test]
fn each_hinge_of_a_part_is_a_piece_of_its_own() {
    init();
    // Its rim has the box around the plate reach into both.
    let plate = block([-30.0, -6.0, -10.0], [120.0, 1.0, 50.0]);
    let rim = block([-30.0, -6.0, -10.0], [5.0, 16.0, 50.0]);
    let plate = plate.fuse(&rim).unwrap();
    let bodies = [hinge(0.0, true), vec![plate], hinge(50.0, true)].concat();
    assert_eq!(pieces(&bodies), [[0, 1, 2], [4, 5, 6]]);
}

/// Four legs and four rails whose ends lie in closed mortises of the legs.
fn frame() -> Vec<Shape> {
    let rails = [
        block([5.0, 3.0, 40.0], [100.0, 4.0, 10.0]),
        block([5.0, 83.0, 40.0], [100.0, 4.0, 10.0]),
        block([3.0, 5.0, 20.0], [4.0, 80.0, 10.0]),
        block([103.0, 5.0, 20.0], [4.0, 80.0, 10.0]),
    ];
    let legs = [[0.0, 0.0], [100.0, 0.0], [0.0, 80.0], [100.0, 80.0]].map(|[x, y]| {
        let leg = block([x, y, 0.0], [10.0, 10.0, 60.0]);
        rails
            .iter()
            .fold(leg, |leg, rail| leg.subtract(rail).unwrap())
    });
    [legs, rails].concat()
}

/// A case with a drawer in its front and one in its back, a block lying in each.
fn drawers() -> Vec<Shape> {
    let mut case = block([0.0, 0.0, 0.0], [60.0, 100.0, 40.0]);
    let mut filled = Vec::new();
    for (y, from) in [(0.0, 0.0), (56.0, 55.0)] {
        let room = block([5.0, from, 5.0], [50.0, 45.0, 30.0]);
        case = case.subtract(&room).unwrap();
        let drawer = block([5.2, y, 5.2], [49.6, 44.0, 29.6]);
        let hollow = block([8.0, y + 3.0, 8.0], [44.0, 38.0, 40.0]);
        filled.push(drawer.subtract(&hollow).unwrap());
        filled.push(block([20.0, y + 15.0, 8.0], [10.0, 10.0, 10.0]));
    }
    filled.push(case);
    filled
}

#[test]
fn what_comes_apart_only_in_groups_comes_apart() {
    init();
    assert_eq!(pieces(&frame()), APART);
    let slanted: Vec<_> = frame().iter().map(slanted).collect();
    assert_eq!(pieces(&slanted), APART);
    assert_eq!(pieces(&drawers()), APART);
}

/// Rings of round wire along X, each through the ones beside it.
fn chain(links: u32) -> Vec<Shape> {
    let lying = {
        let wire = Edge::circle(&Point::new(10.0, 0.0, 0.0), &Direction::y(), 2.0).unwrap();
        let wire = Face::from_wires(&Wire::new(&[&wire]).unwrap(), &[]).unwrap();
        let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
        let ring = wire.revolve_op(&axis, std::f64::consts::TAU);
        ring.shape().unwrap()
    };
    let standing = turned(&lying, &Direction::x(), 90.0);
    (0..links)
        .map(|link| {
            let ring = if link % 2 == 0 { &lying } else { &standing };
            let along = Vector::new(14.0 * f64::from(link), 0.0, 0.0);
            let moved = ring.transform_op(&Transformation::translation(&along));
            moved.shape().unwrap()
        })
        .collect()
}

#[test]
fn a_chain_stays_together() {
    init();
    assert_eq!(pieces(&chain(12)), [(0..12).collect::<Vec<_>>()]);
}

/// A chain along an arc whose links are twisted, so each has an axis of its own.
fn curved_chain(links: u32) -> Vec<Shape> {
    let mut at = [0.0, 0.0];
    (0..links)
        .map(|link| {
            let turn = f64::from(link) * 6.0;
            let ring = turned(&chain(1)[0], &Direction::x(), f64::from(link) * 97.0);
            let along = Transformation::translation(&Vector::new(at[0], at[1], 0.0));
            let (sin, cos) = turn.to_radians().sin_cos();
            at = [at[0] + 14.0 * cos, at[1] + 14.0 * sin];
            let ring = turned(&ring, &Direction::z(), turn).transform_op(&along);
            slanted(&ring.shape().unwrap())
        })
        .collect()
}

#[test]
fn a_chain_with_more_axes_than_are_tried_at_once_stays_together() {
    init();
    assert_eq!(pieces(&curved_chain(16)), [(0..16).collect::<Vec<_>>()]);
}

#[test]
fn what_is_found_before_the_look_gets_too_long_stays_together() {
    init();
    let bodies = [chain(4), hinge(100.0, true)].concat();
    let whole = found(&bodies, WORK);
    assert_eq!(whole.pieces, [vec![0, 1, 2, 3], vec![4, 5, 6]]);
    let shorter: Vec<_> = (8..26).map(|step| found(&bodies, 1 << step)).collect();
    assert_eq!(shorter[0].pieces, APART);
    assert!(shorter[0].unchecked);
    let of_one = |found: &&Held| found.pieces.len() == 1;
    let one = shorter.iter().find(of_one).expect("one is found first");
    assert!(one.unchecked, "the other one is not checked");
    assert!(whole.pieces.contains(&one.pieces[0]));
    assert_eq!(shorter.last(), Some(&whole));
}

/// [`lidded_box`] with a ridge on two sides of the box that snaps into the lid.
fn snapping_box() -> Vec<Shape> {
    let mut parts = lidded_box();
    let ridge = block([0.0, 2.0, 17.0], [2.5, 26.0, 1.0]);
    let groove = block([1.0, 1.0, 16.9], [1.6, 28.0, 1.2]);
    let mirrored = |shape: &Shape| {
        let half = turned(shape, &Direction::z(), 180.0);
        let along = Transformation::translation(&Vector::new(40.0, 30.0, 0.0));
        half.transform_op(&along).shape().unwrap()
    };
    for ridge in [mirrored(&ridge), ridge] {
        parts[0] = parts[0].fuse(&ridge).unwrap();
    }
    for groove in [mirrored(&groove), groove] {
        parts[1] = parts[1].subtract(&groove).unwrap();
    }
    parts
}

/// The faces of the ridges and grooves of a [`snapping_box`], the lid given first.
fn snap(parts: &[Shape]) -> Snap {
    let locking = |part: &Shape, wall: f64| -> Vec<usize> {
        let faces = part.faces().enumerate();
        let locking = faces.filter(|(_, face)| {
            let center = face.centroid().unwrap();
            let side = center.x().min(40.0 - center.x());
            side > wall + 0.01 && side < wall + 0.51 && (16.8..18.2).contains(&center.z())
        });
        locking.map(|(at, _)| at).collect()
    };
    let faces = [locking(&parts[1], 2.1), locking(&parts[0], 2.0)];
    assert_eq!(faces.each_ref().map(Vec::len), [6, 6]);
    Snap {
        bodies: [1, 0],
        faces,
    }
}

#[test]
fn a_lid_that_snaps_in_counts_as_held_unless_it_is_known_to_snap() {
    init();
    let mut parts = snapping_box();
    assert_eq!(pieces(&parts), [[0, 1]]);
    parts.extend(hinge(100.0, true));
    let read = read(&parts);
    let found = held(&read.iter().collect::<Vec<_>>(), &[snap(&parts)], WORK);
    assert_eq!(found.pieces, [[2, 3, 4]], "the others are still looked at");
}

#[test]
fn a_snap_lid_that_a_joint_printed_in_place_holds_too_stays_on_its_box() {
    init();
    let mut parts = snapping_box();
    // The box carries a socket beside it, and an arm of the lid ends in the ball inside.
    let along = Transformation::translation(&Vector::new(52.0, 15.0, 10.0));
    let [socket, ball] = socket(5.0).map(|body| body.transform_op(&along).shape().unwrap());
    let neck = cylinder([52.0, 15.0, 10.0], 3.0, 12.0);
    let arm = block([35.0, 12.0, 20.0], [20.0, 6.0, 2.0]);
    parts[0] = parts[0].fuse(&socket).unwrap();
    for part in [arm, neck, ball] {
        parts[1] = parts[1].fuse(&part).unwrap();
    }
    let read = read(&parts);
    let found = held(&read.iter().collect::<Vec<_>>(), &[snap(&parts)], WORK);
    assert_eq!(found.pieces, [[0, 1]]);
    assert!(!found.unchecked);
}

#[test]
fn a_button_put_in_from_inside_counts_as_held() {
    init();
    let bore = block([-1.0, 10.0, 5.0], [4.0, 6.0, 6.0]);
    let case = lidded_box()[0].subtract(&bore).unwrap();
    let button = block([-1.0, 10.2, 5.2], [3.2, 5.6, 5.6]);
    let flange = block([2.2, 8.0, 3.0], [1.0, 10.0, 10.0]);
    assert_eq!(pieces(&[case, button.fuse(&flange).unwrap()]), [[0, 1]]);
}

#[test]
fn a_ball_stays_in_a_socket_that_closes_over_its_middle() {
    init();
    assert_eq!(pieces(&socket(5.0)), [[0, 1]]);
    assert_eq!(pieces(&socket(5.0).map(|body| slanted(&body))), [[0, 1]]);
    assert_eq!(pieces(&socket(0.0)), APART);
}

#[test]
fn a_box_and_its_lid_come_apart_however_they_are_modeled() {
    init();
    let bodies = lidded_box();
    assert_eq!(pieces(&bodies), APART);
    let slanted: Vec<_> = bodies.iter().map(slanted).collect();
    assert_eq!(pieces(&slanted), APART);
}

#[test]
fn a_bolt_comes_out_of_a_through_hole_of_its_own_size() {
    init();
    let bodies = bolted();
    assert_eq!(pieces(&bodies), APART);
    let slanted: Vec<_> = bodies.iter().map(slanted).collect();
    assert_eq!(pieces(&slanted), APART);
}

/// A thread around Z with a square section of `side`, 3 turns of 5 mm.
fn thread(side: f64) -> Shape {
    let half = side / 2.0;
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)]
        .map(|(x, z)| Point::new(10.0 + x, 0.0, z));
    let edges: Vec<_> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let section = Wire::new(&[&edges[0], &edges[1], &edges[2], &edges[3]]).unwrap();
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    let section = Face::from_wires(&section, &[]).unwrap();
    PipeShell::coil(&section, &axis, &Direction::x(), 10.0, 5.0, 3.0)
        .shape()
        .unwrap()
}

#[test]
fn a_screw_turns_out_of_its_nut_so_the_two_come_apart() {
    init();
    let nut = cylinder([0.0, 0.0, 3.0], 14.0, 8.0);
    let nut = nut.subtract(&cylinder([0.0, 0.0, 0.0], 10.0, 20.0));
    let nut = nut.unwrap().subtract(&thread(2.4)).unwrap();
    assert_eq!(pieces(&[thread(2.0), nut]), APART);
}

#[test]
fn a_screw_beside_a_hinge_leaves_the_hinge_together() {
    init();
    let mut bodies = hinge(-33.0, true);
    let nut = cylinder([0.0, 0.0, 3.0], 14.0, 8.0);
    let nut = bodies[0].fuse(&nut).unwrap();
    let nut = nut.subtract(&cylinder([0.0, 0.0, 0.0], 10.0, 20.0));
    bodies[0] = nut.unwrap().subtract(&thread(2.4)).unwrap();
    bodies.push(thread(2.0));
    assert_eq!(pieces(&bodies), [[0, 1, 2]]);
}

#[test]
fn bodies_with_too_many_ways_to_try_come_apart() {
    init();
    let [mut socket, ball] = socket(5.0);
    for bore in 1..14 {
        let hole = cylinder([0.0, 0.0, -30.0], 0.5, 60.0);
        let hole = turned(&hole, &Direction::x(), f64::from(bore) * 180.0 / 14.0);
        socket = socket.subtract(&hole).unwrap();
    }
    let found = found(&[socket, ball], WORK);
    assert_eq!(found.pieces, APART);
    assert!(found.unchecked, "a way out may lie where nothing was tried");
}

#[test]
fn bodies_that_lie_as_one_stand_on_a_side_of_the_whole() {
    init();
    let bodies = hinge(0.0, true);
    let read = read(&bodies);
    let whole = Printable::joined(&read.iter().collect::<Vec<_>>());
    let side = whole.best_side(&Matrix3::identity()).unwrap();
    let laid = whole.laid(&Matrix3::identity(), Some(side));
    let [length, width, height] = laid.size;
    // The leaves lie on their backs, 40 mm from edge to edge.
    assert!((height - 10.0).abs() < 0.1, "{height}");
    assert!((length.max(width) - 40.0).abs() < 0.1, "{length} {width}");
    let faces: usize = read.iter().map(Printable::face_count).sum();
    assert_eq!(whole.face_count(), faces);
}

#[test]
fn a_look_that_pauses_often_finds_the_same() {
    init();
    for work in [WORK, WORK / 200] {
        let bodies = read(&hinge(0.0, true));
        let bodies: Vec<&Printable> = bodies.iter().collect();
        let mut pauses = 0;
        let found = at_once(held_in_slices(&bodies, &[], work, async || pauses += 1));
        assert_eq!(found, held(&bodies, &[], work));
        assert!(pauses > 20, "{pauses} pauses");
    }
}

#[test]
fn many_faces_are_compared_with_pauses() {
    init();
    let corners: Vec<(f64, f64)> = (0..1500)
        .map(|i| f64::from(i) * std::f64::consts::TAU / 1500.0)
        .map(|turn| (20.0 * turn.cos(), 20.0 * turn.sin()))
        .collect();
    let rod = Printable::of(&prism(&corners, 10.0)).unwrap();
    // Enough to compare the faces of the two and nothing more.
    let work = rod.face_count() * rod.face_count() + 4;
    let mut pauses = 0;
    let found = at_once(held_in_slices(&[&rod, &rod], &[], work, async || {
        pauses += 1;
    }));
    assert!(found.unchecked);
    assert!(pauses > 10, "{pauses} pauses");
}
