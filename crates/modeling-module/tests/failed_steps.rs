//! A step the kernel can't build leaves the part as it was.

use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, WalkCache,
};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;

const STEP: u128 = 900;

/// A stem of 4 standing on a bar of 20, 12 thick.
fn tee() -> PersistentData {
    let corners = [
        (-10.0, 0.0),
        (10.0, 0.0),
        (10.0, 5.0),
        (2.0, 5.0),
        (2.0, 20.0),
        (-2.0, 20.0),
        (-2.0, 5.0),
        (-10.0, 5.0),
    ];
    let point = |i: usize| Uuid::from_u128(100 + (i % corners.len()) as u128);
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: corners
                .iter()
                .enumerate()
                .map(|(i, (x, y))| {
                    let pos = Point2D::new(*x, *y);
                    (point(i), SketchPoint { pos, fixed: false })
                })
                .collect(),
            entities: (0..corners.len())
                .map(|i| {
                    let line = SketchEntity::Line {
                        start: point(i),
                        end: point(i + 1),
                    };
                    (Uuid::from_u128(200 + i as u128), line)
                })
                .collect(),
            ..Sketch::default()
        }),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 12.0 },
            picked_mode: Some(ExtrudeMode::Add),
            ..Extrude::default()
        }),
    );
    pd
}

/// The edge where the stem's top corner stands on the bar.
fn inner_edge(built: &BuiltModel) -> TopoRef {
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.centroid().is_some_and(|c| {
                (c.x() - 6.0).abs() + (c.y() - 5.0).abs() + (c.z() - 12.0).abs() < 1e-6
            })
        })
        .expect("the bar has that edge");
    built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("the edge is named")
}

fn fillet(edge: TopoRef, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet {
        radius,
        target: FilletTarget::Edges(vec![edge]),
        end: None,
        more_sets: Vec::new(),
    })
}

fn assert_left_untouched(pd: &PersistentData, before: &BuiltModel, operation: ModelingOperation) {
    let mut pd = pd.clone();
    add(&mut pd, STEP, operation);
    let failed = pd.build();
    assert_eq!(failed.errors.len(), 1);
    assert!(failed.shape.write_binary().unwrap() == before.shape.write_binary().unwrap());
}

#[test]
fn a_fillet_that_fails_leaves_the_part_as_it_was() {
    let pd = tee();
    let before = pd.build();
    assert_left_untouched(&pd, &before, fillet(inner_edge(&before), 8.0));
}

#[test]
fn a_chamfer_that_fails_leaves_the_part_as_it_was() {
    let pd = tee();
    let before = pd.build();
    assert_left_untouched(
        &pd,
        &before,
        ModelingOperation::Chamfer(Chamfer {
            distance: 8.0,
            target: ChamferTarget::Edges(vec![inner_edge(&before)]),
            uneven: None,
        }),
    );
}

#[test]
fn a_shell_that_fails_leaves_the_part_as_it_was() {
    let pd = tee();
    let before = pd.build();
    let top = before
        .shape
        .faces()
        .find(|f| f.centroid().is_some_and(|c| (c.y() - 20.0).abs() < 1e-6))
        .expect("the stem has a top");
    let top = before
        .names
        .reference(&Shape::from_face(&top), &before.shape)
        .expect("the top is named");
    assert_left_untouched(
        &pd,
        &before,
        ModelingOperation::Shell(Shell {
            faces: vec![top],
            thickness: -3.0,
        }),
    );
}

#[test]
fn a_radius_entered_after_one_that_failed_builds_as_if_none_had_failed() {
    let pd = tee();
    let edge = inner_edge(&pd.build());

    let cache = WalkCache::default();
    let mut added = pd.clone();
    let _ = added.build_cached(&NoProject, &cache.walk());
    add(&mut added, STEP, fillet(edge.clone(), 2.0));
    let added = added.build_cached(&NoProject, &cache.walk());
    assert_eq!(added.errors, []);

    let cache = WalkCache::default();
    let mut edited = pd;
    add(&mut edited, STEP, fillet(edge, 8.0));
    let failed = edited.build_cached(&NoProject, &cache.walk());
    assert_eq!(failed.errors.len(), 1);
    edited.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(STEP),
        change: ModelingChange::Fillet(FilletChange::SetRadius(2.0)),
    });
    let edited = edited.build_cached(&NoProject, &cache.walk());
    assert!(edited.shape.write_binary().unwrap() == added.shape.write_binary().unwrap());
}
