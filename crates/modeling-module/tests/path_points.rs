//! 3D paths measured from picked points: what moves them, what they lose and what they hold on to.

use modeling_module::operation::datum::DatumKind;
use modeling_module::operation::datum_point::DatumPoint;
use modeling_module::operation::path::{Path3d, PathBase, PathPoint};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{PointError, WalkError};
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;

mod common;
use common::add;
use common::datums::{
    circle, corner, datum, delete, extrude, id, messages, reference_at, wedge, Kind, BODY, DATUM,
    LEFT_TOP, PIN_SKETCH, PROFILE, RIGHT_TOP, SECOND,
};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::sketch::{Plane, SketchPlane};

const PATH: u128 = 50;

fn point(n: u128, from: PathBase, offset: [f64; 3]) -> PathPoint {
    PathPoint {
        id: id(n),
        from,
        offset,
        radius: None,
    }
}

fn path(points: Vec<PathPoint>) -> ModelingOperation {
    ModelingOperation::Path(Path3d {
        points,
        ..Path3d::default()
    })
}

/// A path from the origin over a spot 5 above `base` and on by 30 along X.
fn over(base: PointRef) -> ModelingOperation {
    path(vec![
        point(1, PathBase::Previous, [0.0; 3]),
        point(2, PathBase::Point(base), [0.0, 0.0, 5.0]),
        point(3, PathBase::Previous, [30.0, 0.0, 0.0]),
    ])
}

fn positions(built: &BuiltModel) -> Vec<[f64; 3]> {
    let (_, path) = &built.paths[0];
    path.points.iter().map(|(_, at)| *at).collect()
}

#[track_caller]
fn assert_positions(built: &BuiltModel, expected: &[[f64; 3]]) {
    let at = positions(built);
    let close = |a: &[f64; 3], b: &[f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
    assert!(
        at.len() == expected.len() && at.iter().zip(expected).all(|(a, b)| close(a, b)),
        "{at:?} is not {expected:?}"
    );
}

fn raised([x, y, z]: [f64; 3], by: f64) -> [f64; 3] {
    [x, y, z + by]
}

#[test]
fn a_point_on_a_corner_follows_it_and_takes_the_ones_after_along() {
    let mut pd = wedge(8.0, 8.0);
    let base = corner(&pd.build(), RIGHT_TOP);
    add(&mut pd, PATH, over(base));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let on = raised(RIGHT_TOP, 5.0);
    assert_positions(&built, &[[0.0; 3], on, [50.0, on[1], on[2]]]);
    assert_eq!(built.paths[0].1.curves.len(), 3);

    let mut taller = wedge(8.0, 11.0);
    let base = corner(&wedge(8.0, 8.0).build(), RIGHT_TOP);
    add(&mut taller, PATH, over(base));
    let on = raised(on, 3.0);
    assert_positions(&taller.build(), &[[0.0; 3], on, [50.0, on[1], on[2]]]);
}

#[test]
fn a_path_reads_sketch_points_circle_centers_and_datum_points() {
    let mut pd = wedge(8.0, 8.0);
    let sketch = circle(SketchPlane::World(Plane::XY), (40.0, 7.0), 3.0, 300);
    add(&mut pd, PIN_SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, 4, extrude(PIN_SKETCH, 20.0, ExtrudeMode::NewBody));
    let left_top = corner(&pd.build(), LEFT_TOP);
    let at = DatumPoint::At {
        point: Some(left_top),
    };
    add(&mut pd, DATUM, datum(DatumKind::Point(at)));
    let rim = reference_at(&pd.build(), Kind::Edge, [40.0, 7.0, 20.0]);
    let points = [
        PointRef::SketchPoint {
            sketch: id(PIN_SKETCH),
            point: id(300),
        },
        PointRef::CircleCenter(rim),
        PointRef::Datum(id(DATUM)),
    ];
    let points = (1..).zip(points);
    let points = points.map(|(n, base)| point(n, PathBase::Point(base), [0.0; 3]));
    add(&mut pd, PATH, path(points.collect()));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_positions(&built, &[[40.0, 7.0, 0.0], [40.0, 7.0, 20.0], LEFT_TOP]);

    let step = &pd.steps().last().unwrap().operation;
    assert_eq!(step.read_sketches(), [id(PIN_SKETCH)]);
    assert!(
        step.consumed_sketches().is_empty(),
        "a sketch a path only reads stays shown"
    );
    let mut before = step.referenced_steps();
    before.sort();
    assert_eq!(before, [id(PIN_SKETCH), id(4), id(DATUM)]);
}

#[test]
fn a_lost_point_is_named_and_the_path_still_shows_where_it_ran() {
    let mut pd = wedge(8.0, 8.0);
    let base = corner(&pd.build(), RIGHT_TOP);
    add(&mut pd, PATH, over(base));
    assert!(pd.order_blocker(2, 1).is_some(), "a path stays below it");
    delete(&mut pd, BODY);
    let built = pd.build();
    let error = PointError::MissingVertex;
    assert_eq!(
        built.errors.last().map(|e| &e.error),
        Some(&WalkError::PathPoint { point: 2, error })
    );
    assert_eq!(
        messages(&built, PATH),
        ["Point 2: A picked corner is no longer in the model. Pick another point."]
    );
    assert!(built.paths[0].1.curves.is_empty());
    assert_positions(&built, &[[0.0; 3], [0.0, 0.0, 5.0], [30.0, 0.0, 5.0]]);
}

#[test]
fn a_path_on_a_failed_sketch_names_the_sketch() {
    let mut pd = wedge(8.0, 8.0);
    let top = reference_at(&pd.build(), Kind::Face, [10.0, -5.0, 8.0]);
    let plane = SketchPlane::Face {
        reference: top,
        frame_hint: modeling_module::operation::sketch::PlaneFrame::new(
            [0.0, 0.0, 8.0],
            [1.0, 0.0, 0.0],
        ),
    };
    let sketch = circle(plane, (4.0, 4.0), 2.0, 300);
    add(&mut pd, SECOND, ModelingOperation::Sketch(sketch));
    let base = PointRef::SketchPoint {
        sketch: id(SECOND),
        point: id(300),
    };
    add(&mut pd, PATH, over(base));
    assert!(pd.build().errors.is_empty(), "{:?}", pd.build().errors);
    delete(&mut pd, BODY);
    let messages = messages(&pd.build(), PATH);
    assert_eq!(messages, ["Step 8 failed, so Step 50 can't build."]);
}

#[test]
fn a_viewer_learns_where_the_picked_points_lay_when_the_path_was_built() {
    let mut pd = wedge(8.0, 8.0);
    let base = corner(&pd.build(), RIGHT_TOP);
    add(&mut pd, PATH, over(base.clone()));
    let built = std::sync::Arc::new(pd.build());
    let picked = &built.paths[0].1.picked;
    assert_eq!(picked.len(), 1);
    assert!(picked[0].0.is_same(&base));
    assert!((picked[0].1[2] - RIGHT_TOP[2]).abs() < 1e-9);

    let mut writer = Writer::new();
    let index = writer.model(&built);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    assert_eq!(reader.model(index).unwrap().paths, built.paths);
}

#[test]
fn a_deleted_sketch_or_datum_point_says_what_to_pick() {
    let mut pd = PersistentData::default();
    let sketch = circle(SketchPlane::World(Plane::XY), (40.0, 7.0), 3.0, 300);
    add(&mut pd, PROFILE, ModelingOperation::Sketch(sketch));
    let base = PointRef::SketchPoint {
        sketch: id(PROFILE),
        point: id(300),
    };
    add(&mut pd, PATH, over(base));
    delete(&mut pd, PROFILE);
    assert_eq!(
        messages(&pd.build(), PATH),
        ["Point 2: The sketch holding a picked point is gone. Pick another point."]
    );
}

#[test]
fn accepting_a_renamed_corner_writes_it_into_the_path() {
    let mut pd = wedge(8.0, 8.0);
    let base = corner(&pd.build(), RIGHT_TOP);
    add(&mut pd, PATH, over(base.clone()));
    let step = pd.steps().last().unwrap().clone();
    let from = base.topology().unwrap();
    let again = step.operation.pick_again(from);
    let error = PointError::MissingVertex;
    assert_eq!(again, Some(WalkError::PathPoint { point: 2, error }));

    let left = corner(&pd.build(), LEFT_TOP);
    pd.apply(ModelingTransaction::ReplaceReferences {
        step_id: id(PATH),
        replacements: vec![(from.clone(), left.topology().unwrap().clone())],
    });
    assert_positions(
        &pd.build(),
        &[
            [0.0; 3],
            raised(LEFT_TOP, 5.0),
            [30.0, LEFT_TOP[1], LEFT_TOP[2] + 5.0],
        ],
    );
}
