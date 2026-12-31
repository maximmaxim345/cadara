//! The boxes around a model, kept with it.

use modeling_module::persistent_data::{BuiltModel, PersistentData};
use occara::geom::{Direction, PlaneAxis, Point};
use occara::shape::Shape;

fn cylinder(radius: f64) -> Shape {
    let up = Direction::new(0.0, 0.0, 1.0).expect("Z has a length");
    let axis = PlaneAxis::new(&Point::new(0.0, 0.0, 0.0), &up);
    Shape::cylinder(&axis, radius, 3.0).expect("a cylinder is built")
}

#[test]
fn a_model_copied_to_change_its_shape_measures_the_box_anew() {
    let empty = PersistentData::default().build();
    assert_eq!(empty.bounding_box(), None);
    assert_eq!(empty.bounds(), None);
    let model = |shape: Shape, from: &BuiltModel| BuiltModel {
        shape,
        ..from.clone()
    };
    let small = model(cylinder(1.0), &empty);
    assert_eq!(small.bounding_box(), small.shape.bounding_box());
    assert_eq!(small.bounds(), small.shape.exact_box());
    let large = model(cylinder(2.0), &small);
    assert_eq!(large.bounding_box(), large.shape.bounding_box());
    assert_eq!(large.bounds(), large.shape.exact_box());
    assert_ne!(large.bounding_box(), small.bounding_box());
}

fn meshed_cylinder() -> BuiltModel {
    let shape = cylinder(10.);
    shape.triangulate(0.1).unwrap();
    BuiltModel {
        shape,
        ..PersistentData::default().build()
    }
}

#[test]
fn the_mesh_and_exact_boxes_are_independent_in_either_order() {
    let model = meshed_cylinder();
    let mesh = model.shape.bounding_box().unwrap();
    let exact = model.shape.exact_box().unwrap();
    assert_ne!(mesh, exact, "the curved face adds mesh padding");

    assert_eq!(model.bounding_box(), Some(mesh));
    assert_eq!(model.bounds(), Some(exact));

    let other = model.clone();
    assert_eq!(other.bounds(), Some(exact));
    assert_eq!(other.bounding_box(), Some(mesh));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_mesh_and_exact_boxes_can_be_read_concurrently() {
    let model = meshed_cylinder();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let exact = scope.spawn(|| {
            start.wait();
            model.bounds()
        });
        start.wait();
        let mesh = model.bounding_box();
        assert_eq!(exact.join().unwrap(), model.shape.exact_box());
        assert_eq!(mesh, model.shape.bounding_box());
    });
}
