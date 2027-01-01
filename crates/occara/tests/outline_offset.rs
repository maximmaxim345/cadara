use occara::{
    geom::{Direction, Point, Vector},
    shape::{AddableToWire, CurveType, Edge, Face, Shape, ShapeHistory, Vertex, Wire},
};
use wasm_bindgen_test::*;

fn polygon(corners: &[[f64; 3]]) -> Face {
    let p = |i: usize| {
        let [x, y, z] = corners[i % corners.len()];
        Point::new(x, y, z)
    };
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&p(i), &p(i + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

fn rectangle(x: f64, y: f64) -> Face {
    polygon(&[[0.0, 0.0, 3.0], [x, 0.0, 3.0], [x, y, 3.0], [0.0, y, 3.0]])
}

/// The faces `face` leaves with its outline moved by `distance`.
fn moved(face: &Face, distance: f64) -> Vec<Face> {
    let shape = face.offset_outline_op(distance).shape().unwrap();
    shape.faces().collect()
}

/// The least and the largest distance of points along `outline` from the edges of `from`.
fn distances(outline: &Face, from: &Face) -> (f64, f64) {
    let wire = Shape::from_wire(&from.outer_wire().unwrap());
    let reach = outline
        .edges()
        .flat_map(|edge| edge.sample(24).unwrap())
        .map(|p| {
            let point = Shape::from_vertex(&Vertex::from_point(&p));
            point.distance(&wire).unwrap().value
        });
    reach.fold((f64::MAX, 0.0), |(least, most), d| {
        (least.min(d), most.max(d))
    })
}

/// The flat face a plane cuts from a ring, bounded by splines and narrower in its middle.
fn spline_face() -> Face {
    let y = Direction::new(0.0, 1.0, 0.0).unwrap();
    let circle = Edge::circle(&Point::new(20.0, 0.0, 0.0), &y, 8.0).unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    let ring = Wire::new(&[&circle])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&axis, 2.0 * std::f64::consts::PI)
        .shape()
        .unwrap();
    let block = polygon(&[
        [15.0, -40.0, -20.0],
        [15.0, 40.0, -20.0],
        [15.0, 40.0, 20.0],
        [15.0, -40.0, 20.0],
    ])
    .extrude(&Vector::new(-60.0, 0.0, 0.0))
    .unwrap();
    let cut = ring.subtract(&block).unwrap();
    let face = cut.faces().find(|f| f.surface().as_plane().is_some());
    let face = Shape::from_face(&face.unwrap()).deep_copy().unwrap();
    let face = face.as_face().unwrap();
    assert!(face
        .edges()
        .any(|e| matches!(e.curve_type(), None | Some(CurveType::Other))));
    face
}

#[wasm_bindgen_test(unsupported = test)]
fn a_rectangle_moves_in_and_out_with_sharp_corners() {
    wasm_libc::init();
    let face = rectangle(80.0, 50.0);
    for distance in [-0.2, -5.0, 3.0] {
        let faces = moved(&face, distance);
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].edges().count(), 4);
        let area = (80.0 + 2.0 * distance) * (50.0 + 2.0 * distance);
        assert!((faces[0].area().unwrap() - area).abs() < 1e-6);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn moved_faces_look_the_way_the_face_does() {
    wasm_libc::init();
    let up = rectangle(8.0, 5.0);
    let down = polygon(&[
        [0.0, 0.0, 3.0],
        [0.0, 5.0, 3.0],
        [8.0, 5.0, 3.0],
        [8.0, 0.0, 3.0],
    ]);
    let block = up.extrude(&Vector::new(0.0, 0.0, -4.0)).unwrap();
    for face in block.faces().chain([up, down]) {
        let normal = |face: &Face| {
            let normal = face.normal_at(&face.centroid().unwrap()).unwrap();
            let (x, y, z) = normal.get_components();
            [x, y, z].map(|c| c.round() as i32)
        };
        assert_eq!(normal(&moved(&face, -1.0)[0]), normal(&face));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn every_moved_edge_is_generated_from_its_edge() {
    wasm_libc::init();
    for face in [rectangle(80.0, 50.0), spline_face()] {
        let op = face.offset_outline_op(-0.4);
        let shape = op.shape().unwrap();
        let outline: Vec<Shape> = shape.edges().map(|e| Shape::from_edge(&e)).collect();
        let mut found = 0;
        for edge in face.edges() {
            for moved in op.generated(&Shape::from_edge(&edge)) {
                assert!(outline.iter().any(|e| e.is_same(&moved)));
                let middle = &moved.as_edge().unwrap().sample(3).unwrap()[1];
                let middle = Shape::from_vertex(&Vertex::from_point(middle));
                let away = middle.distance(&Shape::from_edge(&edge)).unwrap().value;
                assert!((away - 0.4).abs() < 1e-3, "{away}");
                found += 1;
            }
        }
        assert_eq!(found, outline.len());
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_spline_outline_moves_by_the_distance() {
    wasm_libc::init();
    let face = spline_face();
    for distance in [-0.2, -1.6] {
        let faces = moved(&face, distance);
        assert_eq!(faces.len(), 1);
        let (least, most) = distances(&faces[0], &face);
        assert!(
            least > -distance - 1e-3 && most < -distance + 1e-3,
            "{least} {most}"
        );
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_outline_too_narrow_leaves_nothing_the_distance_away() {
    wasm_libc::init();
    for (face, distance) in [
        (rectangle(80.0, 10.0), -5.5),
        (rectangle(80.0, 10.0), -9.0),
        (rectangle(10.0, 10.0), -7.0),
        (spline_face(), -9.0),
    ] {
        let op = face.offset_outline_op(distance);
        let Ok(shape) = op.shape() else {
            continue;
        };
        for left in shape.faces() {
            assert!(distances(&left, &face).0 < -distance - 0.1);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_curved_face_has_no_outline_to_move() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let can = Shape::cylinder(&axis, 5.0, 20.0).unwrap();
    let side = can.faces().find(|f| f.surface().as_plane().is_none());
    assert!(side.unwrap().offset_outline_op(-1.0).shape().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_close_around_a_solid_whichever_way_they_look() {
    wasm_libc::init();
    let up = rectangle(8.0, 5.0).extrude_op(&Vector::new(0.0, 0.0, 2.0));
    let base = up.first_shape().unwrap().as_face().unwrap();
    let down = base.extrude_op(&Vector::new(0.0, 0.0, -4.0));
    // The base lies between the two blocks, so without it their faces close around both.
    let shapes = [up.shape().unwrap(), down.shape().unwrap()];
    let faces: Vec<Shape> = shapes
        .iter()
        .flat_map(|s| s.faces().map(|f| Shape::from_face(&f)))
        .filter(|f| !f.is_same(&Shape::from_face(&base)))
        .collect();
    assert_eq!(faces.len(), 10);
    let solid = Shape::solid_of_faces(&faces).unwrap();
    assert!(solid.is_valid() && solid.is_closed_solid());
    assert!((solid.volume() - 8.0 * 5.0 * 6.0).abs() < 1e-6);
    assert!(Shape::solid_of_faces(&faces[1..]).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_solid_of_faces_takes_a_fillet_whichever_way_they_look() {
    wasm_libc::init();
    let (wide, deep, high) = (8.0, 5.0, 2.0);
    for up in [high, -high] {
        let block = rectangle(wide, deep).extrude_op(&Vector::new(0.0, 0.0, up));
        let block = block.shape().unwrap();
        let faces: Vec<Shape> = block.faces().map(|f| Shape::from_face(&f)).collect();
        // The shell takes its side from the first face, so each one leads once.
        for first in 0..faces.len() {
            let mut faces = faces.clone();
            faces.rotate_left(first);
            let solid = Shape::solid_of_faces(&faces).unwrap();
            let edge = solid
                .edges()
                .find(|edge| (edge.length().unwrap() - wide).abs() < 1e-9)
                .unwrap();
            let mut fillet = solid.fillet().unwrap();
            fillet.add(0.5, &edge).unwrap();
            let rounded = fillet.build().unwrap();
            assert!(
                rounded.is_valid() && rounded.is_closed_solid(),
                "{up} {first}"
            );
            let less = wide * 0.25 * (1.0 - std::f64::consts::FRAC_PI_4);
            let volume = wide.mul_add(deep * high, -less);
            assert!((rounded.volume() - volume).abs() < 1e-6, "{up} {first}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_edge_of_a_round_hole_moves_like_any_circle() {
    wasm_libc::init();
    let circle = |radius| {
        let edge = Edge::circle(&Point::origin(), &Direction::z(), radius).unwrap();
        Wire::new(&[&edge]).unwrap()
    };
    let washer = Face::from_wires(&circle(20.0), &[&circle(10.0)]).unwrap();
    let outer = Shape::from_wire(&washer.outer_wire().unwrap());
    let wires = Shape::from_face(&washer).children();
    let hole = wires.iter().find(|wire| !wire.is_same(&outer)).unwrap();
    for outline in [hole.as_wire().unwrap(), circle(10.0)] {
        let outline = outline.face().unwrap();
        for distance in [-9.0, -1.0, 1.0] {
            let [face] = &moved(&outline, distance)[..] else {
                panic!("one face");
            };
            let area = std::f64::consts::PI * (10.0_f64 + distance).powi(2);
            assert!((face.area().unwrap() - area).abs() < 1e-6, "{distance}");
        }
    }
}
