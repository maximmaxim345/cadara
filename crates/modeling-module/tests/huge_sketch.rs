//! Sketches larger or further out than the kernel builds.

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    ComputeRegionsError, Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::profile::build_profile;
use modeling_module::step_error::{SketchError, WalkError};
use uuid::Uuid;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn rectangle(min: (f64, f64), max: (f64, f64)) -> Sketch {
    rect_sketch(SketchPlane::World(Plane::XY), 100, min, max)
}

fn circle(radius: f64) -> Sketch {
    let mut sketch = rectangle((0.0, 0.0), (1.0, 1.0));
    sketch.entities = vec![(
        id(50),
        SketchEntity::Circle {
            center: id(100),
            radius,
        },
    )];
    sketch
}

/// `sketch` as step 1, extruded by 1 mm as step 2.
fn extruded(sketch: Sketch) -> BuiltModel {
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: vec![],
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    pd.build()
}

fn sketch_error(built: &BuiltModel) -> Option<&WalkError> {
    let error = built.errors.iter().find(|e| e.step == id(1))?;
    Some(&error.error)
}

#[test]
fn a_sketch_too_large_to_build_says_so() {
    let too_far = WalkError::Sketch(SketchError::Regions(ComputeRegionsError::TooFar));
    for size in [1e101, 1e155, 1e200, 1e308] {
        for (what, sketch) in [
            ("wide", rectangle((0.0, 0.0), (size, 10.0))),
            ("wide to the left", rectangle((-size, 0.0), (0.0, 10.0))),
            ("wide and high", rectangle((0.0, 0.0), (size, size))),
            ("far out", rectangle((size, 0.0), (size * 1.1, 10.0))),
            ("circle", circle(size)),
        ] {
            assert_eq!(
                sketch_error(&extruded(sketch)),
                Some(&too_far),
                "{what} {size:e}"
            );
        }
    }
    assert_eq!(sketch_error(&extruded(circle(1e9))), Some(&too_far));
}

#[test]
fn a_large_sketch_that_builds_still_builds() {
    // From 9.2e11 mm on, a coordinate has no cell of its own to look for coincident curves in.
    for size in [1e6, 1e11, 1e12, 1e13, 1e20] {
        for sketch in [
            rectangle((0.0, 0.0), (size, 10.0)),
            rectangle((-size, -10.0), (0.0, 0.0)),
        ] {
            let built = extruded(sketch);
            assert!(built.errors.is_empty(), "{size:e}: {:?}", built.errors);
            assert_eq!(built.shape.solids().len(), 1);
            let volume = built.shape.volume() / (size * 10.0);
            assert!((volume - 1.0).abs() < 1e-6, "{size:e}: {volume}");
        }
    }
    assert!(extruded(circle(1e8)).errors.is_empty());
}

#[test]
fn a_huge_open_line_leaves_the_regions_beside_it() {
    let mut sketch = rectangle((0.0, 0.0), (10.0, 10.0));
    for (n, x) in [(900, 0.0), (901, 1e308)] {
        let pos = Point2D::new(x, 50.0);
        sketch
            .points
            .push((id(n), SketchPoint { pos, fixed: false }));
    }
    let line = SketchEntity::Line {
        start: id(900),
        end: id(901),
    };
    sketch.entities.push((id(902), line));

    let built = extruded(sketch);

    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.solids().len(), 1);
}

#[test]
fn coincident_curves_far_out_are_still_one() {
    for x in [1e13, -1e13, 1e100, -1e100] {
        let mut sketch = rectangle((x, 0.0), (0.0, 10.0));
        let SketchEntity::Line { start, end } = sketch.entities[0].1 else {
            panic!("a rectangle has lines");
        };
        let again = SketchEntity::Line {
            start: end,
            end: start,
        };
        sketch.entities.push((id(902), again));

        assert_eq!(
            build_profile(id(1), &sketch).fragments.len(),
            4,
            "{x:e} keeps no second curve on the first"
        );
    }
}
