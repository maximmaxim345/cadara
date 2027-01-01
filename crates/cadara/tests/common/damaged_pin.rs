//! A STEP file whose reading leaves one of its parts out.

use occara::geom::{Direction, Point};
use occara::shape::Shape;
use occara::step::{Content, Product, IDENTITY};

const RODS: [(&str, f64, f64); 3] = [
    ("Slab", 9.125, 0.0),
    ("Pin", 2.375, 60.0),
    ("Lid", 4.625, 80.0),
];

/// A STEP file of three rods, whose Pin has a number no shape can have.
pub fn with_a_damaged_pin() -> String {
    let placed = RODS.map(|(name, radius, x)| {
        let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
        let rod = Shape::cylinder(&axis, radius, 20.0).unwrap();
        let mut place = IDENTITY;
        place[0][3] = x;
        let part = Product {
            name: name.into(),
            content: Content::Part(rod, None),
        };
        (place, part)
    });
    let rig = Product {
        name: "Rig".into(),
        content: Content::Assembly(placed.to_vec()),
    };
    let file = String::from_utf8(occara::step::write(&rig).unwrap()).unwrap();
    assert!(file.contains("(2.375,"));
    file.replace("(2.375,", "(2E11,")
}
