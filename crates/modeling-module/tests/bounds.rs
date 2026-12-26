//! The box around a model, kept with it.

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
    let model = |shape: Shape, from: &BuiltModel| BuiltModel {
        shape,
        ..from.clone()
    };
    let small = model(cylinder(1.0), &empty);
    assert_eq!(small.bounding_box(), small.shape.bounding_box());
    let large = model(cylinder(2.0), &small);
    assert_eq!(large.bounding_box(), large.shape.bounding_box());
    assert_ne!(large.bounding_box(), small.bounding_box());
}
