use occara::{
    geom::{Axis, Direction, PlaneAxis, Point, Transformation, Vector},
    shape::{Edge, Face, Shape, ShapeHistory, ShapeType, Wire},
};
use wasm_bindgen_test::*;

/// Square face parallel to XY with corner at (x0, y0, z0) and the given side length.
fn square_face(x0: f64, y0: f64, z0: f64, side: f64) -> Face {
    let p1 = Point::new(x0, y0, z0);
    let p2 = Point::new(x0 + side, y0, z0);
    let p3 = Point::new(x0 + side, y0 + side, z0);
    let p4 = Point::new(x0, y0 + side, z0);
    Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
}

fn unit_box_at(x0: f64, y0: f64, z0: f64) -> Shape {
    square_face(x0, y0, z0, 1.0)
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn extrude_history_names_caps_and_sides() {
    wasm_libc::init();
    let face = square_face(0.0, 0.0, 0.0, 1.0);
    let op = face.extrude_op(&Vector::new(0.0, 0.0, 1.0));

    assert_eq!(op.shape().unwrap().faces().count(), 6);

    let first = op.first_shape().unwrap();
    let last = op.last_shape().unwrap();
    assert_eq!(first.shape_type(), ShapeType::Face);
    assert_eq!(last.shape_type(), ShapeType::Face);
    assert!(first.as_face().unwrap().centroid().unwrap().z().abs() < 1e-9);
    assert!((last.as_face().unwrap().centroid().unwrap().z() - 1.0).abs() < 1e-9);

    for edge in face.edges() {
        let generated = op.generated(&Shape::from_edge(&edge));
        assert_eq!(generated.len(), 1);
        assert_eq!(generated[0].shape_type(), ShapeType::Face);
    }
    for vertex in Shape::from_face(&face).vertices() {
        let generated = op.generated(&Shape::from_vertex(&vertex));
        assert_eq!(generated.len(), 1);
        assert_eq!(generated[0].shape_type(), ShapeType::Edge);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn fuse_history_reports_modified_faces() {
    wasm_libc::init();
    let a = unit_box_at(0.0, 0.0, 0.0);
    // Diagonal offset: the +X cap of A is only partially covered by B, so the
    // boolean splits it instead of deleting it outright.
    let b = unit_box_at(0.5, 0.5, 0.5);
    let x_cap = a
        .faces()
        .find(|f| {
            let c = f.centroid().unwrap();
            (c.x() - 1.0).abs() < 1e-9 && (c.y() - 0.5).abs() < 1e-9 && (c.z() - 0.5).abs() < 1e-9
        })
        .expect("unit box has a +X cap face");

    let op = a.fuse_op(&b);
    let result = op.shape().unwrap();
    let modified = op.modified(&Shape::from_face(&x_cap));
    assert!(!modified.is_empty());
    for shape in &modified {
        assert_eq!(shape.shape_type(), ShapeType::Face);
        assert!(
            result.faces().any(|f| Shape::from_face(&f).is_same(shape)),
            "modified face not present in the fuse result"
        );
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn revolve_history_names_caps_and_sides() {
    wasm_libc::init();
    // Unit square at x in [1, 2], revolved a half turn around the y axis.
    let p1 = Point::new(1.0, 0.0, 0.0);
    let p2 = Point::new(2.0, 0.0, 0.0);
    let p3 = Point::new(2.0, 1.0, 0.0);
    let p4 = Point::new(1.0, 1.0, 0.0);
    let face = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap();
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::y());
    let op = face.revolve_op(&axis, std::f64::consts::PI);

    let solid = op.shape().unwrap();
    let expected = std::f64::consts::PI * (4.0 - 1.0) / 2.0;
    assert!(
        (solid.volume() - expected).abs() < 1e-6,
        "{}",
        solid.volume()
    );

    let first = op.first_shape().unwrap();
    let last = op.last_shape().unwrap();
    assert_eq!(first.shape_type(), ShapeType::Face);
    assert_eq!(last.shape_type(), ShapeType::Face);

    for edge in face.edges() {
        let generated = op.generated(&Shape::from_edge(&edge));
        assert_eq!(generated.len(), 1);
        assert_eq!(generated[0].shape_type(), ShapeType::Face);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn fillet_history_is_empty_before_build() {
    wasm_libc::init();
    let body = unit_box_at(0.0, 0.0, 0.0);
    let mut builder = body.fillet().unwrap();
    builder
        .add(0.1, &body.edges().next().expect("unit box has edges"))
        .unwrap();
    assert!(body
        .faces()
        .all(|face| !builder.is_deleted(&Shape::from_face(&face))));
}

#[wasm_bindgen_test(unsupported = test)]
fn shell_history_reports_offset_and_rim_faces() {
    wasm_libc::init();
    let body = unit_box_at(0.0, 0.0, 0.0);
    let top = body
        .faces()
        .find(|f| (f.centroid().unwrap().z() - 1.0).abs() < 1e-9)
        .expect("unit box has a top face");
    let mut builder = body.shell();
    builder.faces_to_remove(&[&top]).offset(-0.1);
    let result = builder.build().unwrap();
    assert_eq!(result.faces().count(), 11);
    // Kept faces generate their inner offset counterpart.
    for face in body.faces() {
        let sub = Shape::from_face(&face);
        if sub.is_same(&Shape::from_face(&top)) {
            continue;
        }
        let generated = builder.generated(&sub);
        assert_eq!(generated.len(), 1);
        assert_eq!(generated[0].shape_type(), ShapeType::Face);
    }
    // The removed face is modified into the opening rim ring.
    let modified = builder.modified(&Shape::from_face(&top));
    assert_eq!(modified.len(), 1);
    assert_eq!(modified[0].shape_type(), ShapeType::Face);
}

#[wasm_bindgen_test(unsupported = test)]
fn loft_reports_caps_and_builds_fallibly() {
    wasm_libc::init();
    let bottom = square_face(0.0, 0.0, 0.0, 1.0);
    let top = square_face(0.25, 0.25, 1.0, 0.5);
    let wire_of = |face: &Face| {
        let edges: Vec<Edge> = face.edges().collect();
        let refs: Vec<&dyn occara::shape::AddableToWire> = edges
            .iter()
            .map(|e| e as &dyn occara::shape::AddableToWire)
            .collect();
        Wire::new(&refs).unwrap()
    };
    let bottom_wire = wire_of(&bottom);
    let top_wire = wire_of(&top);
    let mut loft = occara::shape::Loft::new_solid();
    loft.add_wires(&[&bottom_wire, &top_wire])
        .ensure_wire_compatibility(true);
    let solid = loft.build().unwrap();
    assert!(solid.volume() > 0.0);
    let first = loft.first_shape().expect("closed loft has a start cap");
    let last = loft.last_shape().expect("closed loft has an end cap");
    assert_eq!(first.shape_type(), ShapeType::Face);
    assert_eq!(last.shape_type(), ShapeType::Face);
    assert!(first.as_face().unwrap().centroid().unwrap().z().abs() < 1e-9);
    assert!((last.as_face().unwrap().centroid().unwrap().z() - 1.0).abs() < 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn cut_reports_deleted_subshapes() {
    wasm_libc::init();
    let a = unit_box_at(0.0, 0.0, 0.0);
    // Cutter strictly containing the +X half of box A, swallowing its +X cap.
    let p1 = Point::new(0.5, -1.0, -1.0);
    let p2 = Point::new(3.5, -1.0, -1.0);
    let p3 = Point::new(3.5, 2.0, -1.0);
    let p4 = Point::new(0.5, 2.0, -1.0);
    let cutter = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude(&Vector::new(0.0, 0.0, 3.0))
    .unwrap();

    let op = a.subtract_op(&cutter);
    assert!(op.shape().is_ok());
    let deleted = a
        .faces()
        .filter(|f| op.is_deleted(&Shape::from_face(f)))
        .count();
    assert!(deleted >= 1, "expected at least one deleted input face");
}

#[wasm_bindgen_test(unsupported = test)]
fn transform_history_is_empty_for_a_subshape_it_never_saw() {
    wasm_libc::init();
    let moved = unit_box_at(0.0, 0.0, 0.0);
    let other = unit_box_at(3.0, 0.0, 0.0);
    let op = moved.transform_op(&Transformation::translation(&Vector::new(0.0, 0.0, 2.0)));
    assert!(op.shape().is_ok());
    let own = moved.faces().next().expect("a box has faces");
    assert_eq!(op.modified(&Shape::from_face(&own)).len(), 1);
    let foreign = Shape::from_face(&other.faces().next().expect("a box has faces"));
    assert!(op.modified(&foreign).is_empty());
    assert!(op.generated(&foreign).is_empty());
    assert!(!op.is_deleted(&foreign));
}

#[wasm_bindgen_test(unsupported = test)]
fn unify_merges_coplanar_faces_with_history() {
    wasm_libc::init();
    let a = unit_box_at(0.0, 0.0, 0.0);
    let b = unit_box_at(1.0, 0.0, 0.0);
    let fused = a.fuse_op(&b).shape().unwrap();
    assert_eq!(fused.faces().count(), 10);

    let union = fused.unify_same_domain();
    let unified = union.shape().unwrap();
    assert_eq!(unified.faces().count(), 6);
    let tops: Vec<Shape> = fused
        .faces()
        .map(|f| Shape::from_face(&f))
        .filter(|f| (f.as_face().unwrap().centroid().unwrap().z() - 1.0).abs() < 1e-9)
        .collect();
    assert_eq!(tops.len(), 2);
    let merged: Vec<Vec<Shape>> = tops.iter().map(|t| union.modified(t)).collect();
    assert_eq!(merged[0].len(), 1);
    assert!(
        merged[0][0].is_same(&merged[1][0]),
        "both tops merge into one face"
    );
    let seam = fused
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = e.as_edge().unwrap().centroid().unwrap();
            (c.x() - 1.0).abs() < 1e-9 && (c.z() - 1.0).abs() < 1e-9
        })
        .unwrap();
    assert!(union.is_deleted(&seam));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_copy_maps_each_face_onto_its_own_copy_oriented_alike() {
    wasm_libc::init();
    let original = unit_box_at(0.0, 0.0, 0.0)
        .fuse(&unit_box_at(0.5, 0.5, 0.5))
        .unwrap();
    let copy = original.copy_op();
    let copied = copy.shape().unwrap();
    for face in original.faces() {
        let sub = Shape::from_face(&face);
        let image = copy.image(&sub).unwrap();
        assert!(!image.is_same(&sub));
        assert!(copied.faces().any(|f| Shape::from_face(&f).is_same(&image)));
        assert_eq!(image.as_face().unwrap().is_reversed(), face.is_reversed());
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn only_an_intact_fuse_leaves_its_arguments_as_they_are() {
    wasm_libc::init();
    let pin = |x: f64, z: f64| {
        let axis = PlaneAxis::new(&Point::new(x, 0.0, z), &Direction::z());
        Shape::cylinder(&axis, 1.0, 2.0).unwrap()
    };
    // The enclosing box grows with the tolerances of the shape.
    let boxes = |pins: &[Shape]| -> Vec<_> { pins.iter().map(Shape::enclosing_box).collect() };
    let pins = [pin(0.0, 0.0), pin(2.0, 0.0), pin(0.0, 1.0)];
    let before = boxes(&pins);

    let intact = pins[0].fuse_all_intact_op(&pins[1..], 0.0);
    let joined = intact.shape().unwrap();
    assert_eq!(boxes(&pins), before);
    assert_eq!(joined.solids().len(), 2);
    let kept = pins[1].faces().next().unwrap();
    let kept = Shape::from_face(&kept);
    assert!(!intact.is_deleted(&kept));
    assert!(intact.modified(&kept).iter().all(|made| joined
        .faces()
        .any(|face| Shape::from_face(&face).is_same(made))));

    // Nearly on each other, so a plain fuse has to widen the tolerances of its arguments to join them.
    let pins = [pin(0.0, 0.0), pin(1e-7, 0.0), pin(0.0, 1.0)];
    let before = boxes(&pins);
    assert!(pins[0].fuse_all_intact_op(&pins[1..], 0.0).shape().is_ok());
    assert_eq!(boxes(&pins), before);
    // On the web a plain fuse left pins that only touch as they are, these are not tried there.
    #[cfg(not(target_arch = "wasm32"))]
    {
        assert!(pins[0].fuse_all_op(&pins[1..]).shape().is_ok());
        let grown = before.iter().zip(boxes(&pins)).any(|(before, after)| {
            let (low, _) = before.expect("a pin has a box");
            let (wider, _) = after.expect("a pin has a box");
            low.iter().zip(wider).any(|(low, wider)| low - wider > 1e-8)
        });
        assert!(grown, "a plain fuse widens its arguments");
    }
}
