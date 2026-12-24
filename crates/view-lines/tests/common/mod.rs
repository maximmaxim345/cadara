//! Shapes with one kind of geometry each, that no baseline project has alone.
#![allow(dead_code)]

pub mod baselines;
#[cfg(not(target_arch = "wasm32"))]
pub mod differences;

use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Face, Shape, Wire};
use std::f64::consts::TAU;

fn wire(points: &[[f64; 3]]) -> Wire {
    let at = |p: [f64; 3]| Point::new(p[0], p[1], p[2]);
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&at(points[i]), &at(points[(i + 1) % points.len()])).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges).unwrap()
}

fn turned(outline: &Face) -> Shape {
    outline
        .revolve_op(&Point::origin().axis_with(&Direction::z()), TAU)
        .shape()
        .unwrap()
}

pub fn block(low: [f64; 3], size: [f64; 3]) -> Shape {
    let [x, y, z] = low;
    let [w, d, h] = size;
    wire(&[[x, y, z], [x + w, y, z], [x + w, y + d, z], [x, y + d, z]])
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, h))
        .unwrap()
}

pub fn rod(at: [f64; 3], radius: f64, height: f64) -> Shape {
    let at = Point::new(at[0], at[1], at[2]);
    Shape::cylinder(&at.plane_axis_with(&Direction::z()), radius, height).unwrap()
}

/// 120 x 80 x 4 mm with four holes of 6 mm.
pub fn plate() -> Shape {
    let mut plate = block([0.0; 3], [120.0, 80.0, 4.0]);
    for [x, y] in [[10.0, 10.0], [110.0, 10.0], [110.0, 70.0], [10.0, 70.0]] {
        plate = plate.subtract(&rod([x, y, -1.0], 3.0, 6.0)).unwrap();
    }
    plate
}

pub fn ball(radius: f64) -> Shape {
    let (low, high) = (Point::new(0.0, 0.0, -radius), Point::new(0.0, 0.0, radius));
    let arc = Edge::arc_of_circle(&low, &Point::new(radius, 0.0, 0.0), &high).unwrap();
    let axis = Edge::line(&high, &low).unwrap();
    turned(&Wire::new(&[&arc, &axis]).unwrap().face().unwrap())
}

/// A disc of 10 mm radius and 4 mm height whose rounded upper rim of 2 mm radius meets the flat top at
/// a kink of `kink` radians.
pub fn rounded_disc(kink: f64) -> Shape {
    let center = [8.0 + 2.0 * libm::sin(kink), 4.0 - 2.0 * libm::cos(kink)];
    let on = |angle: f64| {
        Point::new(
            center[0] + 2.0 * libm::cos(angle),
            0.0,
            center[1] + 2.0 * libm::sin(angle),
        )
    };
    let [side, top] = [on(0.0), on(TAU / 4.0 + kink)];
    let foot = |x: f64| Point::new(x, 0.0, 0.0);
    let [axis, rim] = [foot(0.0), foot(center[0] + 2.0)];
    let middle = Point::new(0.0, 0.0, 4.0);
    let edges = [
        Edge::line(&axis, &rim).unwrap(),
        Edge::line(&rim, &side).unwrap(),
        Edge::arc_of_circle(&side, &on(TAU / 8.0), &top).unwrap(),
        Edge::line(&top, &middle).unwrap(),
        Edge::line(&middle, &axis).unwrap(),
    ];
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    turned(&Wire::new(&edges).unwrap().face().unwrap())
}

pub fn ring(major: f64, minor: f64) -> Shape {
    let circle = Edge::circle(&Point::new(major, 0.0, 0.0), &Direction::y(), minor).unwrap();
    turned(&Wire::new(&[&circle]).unwrap().face().unwrap())
}

/// A tube of 40 mm width and height, open at both ends.
pub fn tube(wall: f64) -> Shape {
    rod([0.0; 3], 20.0, 40.0)
        .subtract(&rod([0.0, 0.0, -1.0], 20.0 - wall, 42.0))
        .unwrap()
}

/// A rod of 200 mm with a thin bore along it, whose triangles are long and lean.
pub fn bored() -> Shape {
    rod([0.0; 3], 3.0, 200.0)
        .subtract(&rod([0.0, 0.0, -1.0], 1.0, 202.0))
        .unwrap()
}

/// A box of 40 x 30 x 20 mm, open at the top.
pub fn tray(wall: f64) -> Shape {
    block([0.0; 3], [40.0, 30.0, 20.0])
        .subtract(&block(
            [wall, wall, wall],
            [40.0 - 2.0 * wall, 30.0 - 2.0 * wall, 20.0],
        ))
        .unwrap()
}

pub fn rounded_block(radius: f64) -> Shape {
    let block = block([0.0; 3], [40.0, 30.0, 20.0]);
    let mut fillet = block.fillet().unwrap();
    for edge in block.edges() {
        fillet.add(radius, &edge).unwrap();
    }
    fillet.build().unwrap()
}

/// A cone standing at `at` along `up`, as wide as `foot` there and as `top` after `height`.
pub fn cone(at: [f64; 3], up: &Direction, [foot, top]: [f64; 2], height: f64) -> Shape {
    let at = Point::new(at[0], at[1], at[2]).plane_axis_with(up);
    Shape::cone(&at, foot, top, height).unwrap()
}

pub fn pointed_cone() -> Shape {
    cone([0.0; 3], &Direction::z(), [10.0, 0.0], 15.0)
}

/// How deep the tip of a 118 degree drill of 10 mm goes below its full width.
pub fn drill_tip() -> f64 {
    5.0 / libm::tan(59.0_f64.to_radians())
}

/// A block of 20 mm with a blind hole of 10 mm from the top, 10 mm deep to where the tip of the drill starts.
pub fn drilled() -> Shape {
    let down = Direction::new(0.0, 0.0, -1.0).unwrap();
    block([-10.0, -10.0, 0.0], [20.0, 20.0, 20.0])
        .subtract(&rod([0.0, 0.0, 10.0], 5.0, 11.0))
        .unwrap()
        .subtract(&cone([0.0, 0.0, 10.0], &down, [5.0, 0.0], drill_tip()))
        .unwrap()
}

/// A block whose top edge at x = 0 has a fillet and the bottom edge below it a chamfer, both of 5 mm.
pub fn fillet_over_chamfer() -> Shape {
    let block = block([0.0; 3], [40.0, 30.0, 20.0]);
    let at = |shape: &Shape, height: f64| {
        shape
            .edges()
            .find(|edge| {
                let center = edge.centroid().unwrap();
                center.x().abs() < 1e-6 && (center.z() - height).abs() < 1e-6
            })
            .unwrap()
    };
    let mut fillet = block.fillet().unwrap();
    fillet.add(5.0, &at(&block, 20.0)).unwrap();
    let rounded = fillet.build().unwrap();
    let mut chamfer = rounded.chamfer().unwrap();
    chamfer.add(5.0, &at(&rounded, 0.0)).unwrap();
    chamfer.build().unwrap()
}

/// A square of 10 mm without a body.
pub fn sheet() -> Shape {
    let corners = [
        [0.0; 3],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ];
    Shape::from_face(&wire(&corners).face().unwrap())
}

/// A rod of 10 mm radius and height, the circle of its foot made of two halves.
pub fn halved_rod() -> Shape {
    let at = |x: f64, y: f64| Point::new(x, y, 0.0);
    let (left, right) = (at(-10.0, 0.0), at(10.0, 0.0));
    let half = |y: f64, from, to| Edge::arc_of_circle(from, &at(0.0, y), to).unwrap();
    let (back, front) = (half(10.0, &right, &left), half(-10.0, &left, &right));
    let foot = Wire::new(&[&back, &front]).unwrap().face().unwrap();
    foot.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap()
}

/// A drop 10 mm high whose one side face runs from its sharp corner at x = 0, y = 0 around to it.
pub fn teardrop() -> Shape {
    let model = occara::step::read(include_bytes!("../data/teardrop.step")).unwrap();
    model.solids[0].shape.clone()
}

/// `solid` with its faces turned to look into it, as a file can hold it.
pub fn inside_out(solid: &Shape) -> Shape {
    let mut bytes = solid.write_binary_untriangulated().unwrap();
    // The kernel's format ends with the way round of the shape, its number and that of its place.
    let way = bytes.len() - 9;
    assert_eq!(bytes[way], 0);
    bytes[way] = 1;
    Shape::read_binary(&bytes).unwrap()
}

pub fn countersunk() -> Shape {
    let sink = cone([20.0, 15.0, 6.0], &Direction::z(), [4.0, 8.0], 4.0);
    block([0.0; 3], [40.0, 30.0, 10.0])
        .subtract(&rod([20.0, 15.0, -1.0], 4.0, 12.0))
        .unwrap()
        .subtract(&sink)
        .unwrap()
}

pub fn together(shapes: &[Shape]) -> Shape {
    let mut compound = Compound::builder();
    for shape in shapes {
        compound.add(shape);
    }
    compound.build()
}

/// Two boxes side by side with one face in common, the second lower.
pub fn touching() -> Shape {
    together(&[
        block([0.0; 3], [20.0, 20.0, 20.0]),
        block([20.0, 0.0, 0.0], [20.0, 20.0, 12.0]),
    ])
}

/// A pin of the hole's own width through a plate, standing out on both sides.
pub fn pinned() -> Shape {
    let hole = rod([20.0, 15.0, -1.0], 5.0, 12.0);
    together(&[
        block([0.0; 3], [40.0, 30.0, 10.0]).subtract(&hole).unwrap(),
        rod([20.0, 15.0, -8.0], 5.0, 30.0),
    ])
}

/// A ball in a socket of its own size.
pub fn socketed() -> Shape {
    let block = block([-20.0, -20.0, -20.0], [40.0, 40.0, 20.0]);
    together(&[block.subtract(&ball(15.0)).unwrap(), ball(15.0)])
}

/// A half round bowl of an even wall, open at the top.
pub fn bowl(wall: f64) -> Shape {
    ball(20.0)
        .subtract(&ball(20.0 - wall))
        .unwrap()
        .subtract(&block([-30.0, -30.0, 0.0], [60.0, 60.0, 30.0]))
        .unwrap()
}

/// A round wire wound into a spring.
pub fn spring(turns: f64) -> Shape {
    let circle = Edge::circle(&Point::new(20.0, 0.0, 0.0), &Direction::y(), 1.5).unwrap();
    let profile = Wire::new(&[&circle]).unwrap().face().unwrap();
    occara::pipe_shell::PipeShell::coil(
        &profile,
        &Point::origin().axis_with(&Direction::z()),
        &Direction::x(),
        20.0,
        4.0,
        turns,
    )
    .shape()
    .unwrap()
}

/// The kernel's bottle: a thread, a shell of an even wall and fillets.
pub fn bottle() -> Shape {
    occara::internal::make_bottle_rust(50.0, 70.0, 30.0)
}

pub fn all() -> Vec<(String, Shape)> {
    let mut all = vec![
        ("plate".to_owned(), plate()),
        ("rod".to_owned(), rod([0.0; 3], 10.0, 30.0)),
        ("bored".to_owned(), bored()),
        ("ball".to_owned(), ball(20.0)),
        ("ring".to_owned(), ring(20.0, 6.0)),
        ("rounded".to_owned(), rounded_block(5.0)),
        ("countersunk".to_owned(), countersunk()),
        ("touching".to_owned(), touching()),
        ("pinned".to_owned(), pinned()),
        ("socketed".to_owned(), socketed()),
        ("bowl".to_owned(), bowl(2.0)),
        ("bottle".to_owned(), bottle()),
        ("spring".to_owned(), spring(5.0)),
        ("cone".to_owned(), pointed_cone()),
        ("drilled".to_owned(), drilled()),
        ("fillet-over-chamfer".to_owned(), fillet_over_chamfer()),
        ("halved-rod".to_owned(), halved_rod()),
        ("teardrop".to_owned(), teardrop()),
    ];
    for wall in [1.0, 0.1] {
        all.push((format!("tube-{wall}"), tube(wall)));
        all.push((format!("tray-{wall}"), tray(wall)));
    }
    all
}

/// The walls of tubes and trays too thin for a comparison within 0.05 mm to tell their sides apart.
pub const THIN: [f64; 3] = [0.05, 0.03, 0.01];
