use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::section_view::SectionPlane;
use occara::geom::{Direction, Point};
use occara::shape::{Compound, Shape};

mod common;
use common::{bottle, cube};

#[test]
fn a_section_plane_centers_on_the_model_along_its_normal() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let model = pd.build();
    let offset = SectionPlane::World(Plane::XY)
        .center_offset(&model)
        .expect("the cube has bounds");
    assert!((offset - 0.5).abs() < 1e-3, "offset {offset}");
}

#[test]
fn a_face_section_starts_inside_the_part() {
    let model = bottle(1, 2).build();
    let bottom = model
        .shape
        .faces()
        .find(|f| {
            f.surface().as_plane().is_some() && f.centroid().is_some_and(|c| c.z().abs() < 1e-9)
        })
        .expect("the bottle has a flat bottom");
    let name = model
        .names
        .name_of(&Shape::from_face(&bottom))
        .expect("every face is named")
        .clone();
    let offset = SectionPlane::Face(name)
        .center_offset(&model)
        .expect("the bottle has bounds");
    assert!((offset - 40.0).abs() < 1e-3, "offset {offset}");
}

#[test]
fn a_section_starts_at_the_same_offset_whatever_triangles_the_model_holds() {
    let post = |x, radius| {
        let axis = Point::new(x, 0.0, 0.0).plane_axis_with(&Direction::z());
        Shape::cylinder(&axis, radius, 100.0).unwrap()
    };
    // The large post alone would pad the box alike on both sides.
    let model = BuiltModel {
        shape: Compound::builder()
            .add(&post(0.0, 1000.0))
            .add(&post(2000.0, 1.0))
            .build(),
        ..PersistentData::default().build()
    };
    let offset = |model| SectionPlane::World(Plane::YZ).center_offset(model);
    let before = offset(&model).unwrap();
    assert!((before - 500.5).abs() < 1e-3, "offset {before}");
    model.shape.triangulate(1.0).unwrap();
    // A clone measures its box anew.
    assert_eq!(offset(&model.clone()), Some(before));
}
