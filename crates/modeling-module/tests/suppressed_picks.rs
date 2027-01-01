use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, PlaneFrame, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ListPick, LostPick};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, assert_names_in_messages_follow, rect_sketch};

const BOX_SKETCH: u128 = 1;
const BOX: u128 = 2;
const SLAB_SKETCH: u128 = 3;
const SLAB: u128 = 4;
const FEATURE: u128 = 5;

fn fillet(edge: TopoRef) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet::new(2.0, FilletTarget::Edges(vec![edge])))
}

fn chamfer(edge: TopoRef) -> ModelingOperation {
    ModelingOperation::Chamfer(Chamfer::new(2.0, ChamferTarget::Edges(vec![edge])))
}

fn shell(face: TopoRef) -> ModelingOperation {
    ModelingOperation::Shell(Shell {
        thickness: -1.0,
        faces: vec![face],
    })
}

fn face_sketch(face: TopoRef) -> ModelingOperation {
    let plane = SketchPlane::Face {
        reference: Box::new(face),
        frame_hint: PlaneFrame::new([40.0, 25.0, 32.0], [1.0, 0.0, 0.0]),
    };
    ModelingOperation::Sketch(rect_sketch(plane, 500, (-5.0, -5.0), (5.0, 5.0)))
}

fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// The 80 long edge along X at `y` and `z`.
fn long_edge(built: &BuiltModel, y: f64, z: f64) -> TopoRef {
    built
        .shape
        .edges()
        .filter(|e| {
            e.centroid_and_length().is_some_and(|(c, length)| {
                (c[1] - y).abs() < 1e-6 && (c[2] - z).abs() < 1e-6 && (length - 80.0).abs() < 1e-6
            })
        })
        .map(|e| {
            built
                .names
                .reference(&Shape::from_edge(&e), &built.shape)
                .expect("the edge is named")
        })
        .next()
        .expect("the body has the edge")
}

/// The slab's front top edge.
fn slab_edge(built: &BuiltModel) -> TopoRef {
    long_edge(built, 0.0, 47.0)
}

/// An 80 x 50 x 30 box with a 47 tall slab on its XZ side, `feature` on the slab's front top edge.
fn l_body(feature: fn(TopoRef) -> ModelingOperation) -> PersistentData {
    let mut pd = l_shape();
    let edge = slab_edge(&pd.build());
    assert_eq!(edge.name.step, Uuid::from_u128(SLAB));
    add(&mut pd, FEATURE, feature(edge));
    pd
}

/// An 80 x 50 x 30 box with a 47 tall slab on its XZ side.
fn l_shape() -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        BOX_SKETCH,
        ModelingOperation::Sketch(rect_sketch(xy, 100, (0.0, 0.0), (80.0, 50.0))),
    );
    add(&mut pd, BOX, extrude(BOX_SKETCH, 30.0));
    let xz = SketchPlane::World(Plane::XZ);
    add(
        &mut pd,
        SLAB_SKETCH,
        ModelingOperation::Sketch(rect_sketch(xz, 300, (0.0, 0.0), (80.0, 47.0))),
    );
    add(&mut pd, SLAB, extrude(SLAB_SKETCH, 20.0));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    pd
}

/// An 80 x 50 x 30 box raised to 32 by a second extrude, `feature` on the top face it made.
fn raised_box(feature: fn(TopoRef) -> ModelingOperation) -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        BOX_SKETCH,
        ModelingOperation::Sketch(rect_sketch(xy.clone(), 100, (0.0, 0.0), (80.0, 50.0))),
    );
    add(&mut pd, BOX, extrude(BOX_SKETCH, 30.0));
    add(
        &mut pd,
        SLAB_SKETCH,
        ModelingOperation::Sketch(rect_sketch(xy, 300, (0.0, 0.0), (80.0, 50.0))),
    );
    add(&mut pd, SLAB, extrude(SLAB_SKETCH, 32.0));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let top: TopoRef = built
        .shape
        .faces()
        .filter(|f| {
            f.centroid_and_area()
                .is_some_and(|(c, _)| (c[2] - 32.0).abs() < 1e-6)
        })
        .map(|f| {
            built
                .names
                .reference(&Shape::from_face(&f), &built.shape)
                .expect("the face is named")
        })
        .next()
        .expect("the raised box has a top face");
    assert_eq!(top.name.step, Uuid::from_u128(SLAB));
    add(&mut pd, FEATURE, feature(top));
    pd
}

fn box_volume() -> f64 {
    80.0 * 50.0 * 30.0
}

#[test]
fn a_pick_on_a_suppressed_step_fails_naming_it_instead_of_moving() {
    for pd in [
        l_body(fillet),
        l_body(chamfer),
        raised_box(shell),
        raised_box(face_sketch),
    ] {
        a_suppressed_step_fails(pd);
    }
}

fn a_suppressed_step_fails(mut pd: PersistentData) {
    let intact = pd.build();
    assert!(intact.errors.is_empty(), "{:?}", intact.errors);
    assert!(intact.warnings.is_empty(), "{:?}", intact.warnings);

    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(SLAB),
        suppressed: true,
    });
    let suppressed = pd.build();
    let feature = Uuid::from_u128(FEATURE);
    assert!(
        suppressed.warnings.iter().all(|w| w.step != feature),
        "the pick is not repaired onto the box: {:?}",
        suppressed.warnings
    );
    assert_eq!(
        suppressed
            .errors
            .iter()
            .map(|e| (e.step, e.to_string()))
            .collect::<Vec<_>>(),
        vec![(feature, "Step 4 is suppressed.".to_owned())]
    );
    assert_names_in_messages_follow(&pd);
    assert!(
        (suppressed.shape.volume() - box_volume()).abs() < 1e-6 * box_volume(),
        "the box is left as it is"
    );

    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(SLAB),
        suppressed: false,
    });
    let restored = pd.build();
    assert!(restored.errors.is_empty(), "{:?}", restored.errors);
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
}

#[test]
fn a_pick_on_a_deleted_step_is_not_moved_onto_another_step() {
    let mut pd = l_body(fillet);
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(SLAB),
        name: "Step 4".into(),
    }));
    let deleted = pd.build();
    let feature = Uuid::from_u128(FEATURE);
    assert!(
        deleted.warnings.iter().all(|w| w.step != feature),
        "the pick is not repaired onto the box: {:?}",
        deleted.warnings
    );
    assert_eq!(
        deleted
            .errors
            .iter()
            .map(|e| (e.step, e.to_string()))
            .collect::<Vec<_>>(),
        vec![(
            feature,
            "The picked edges are no longer in the model. Pick the edges again.".to_owned()
        )]
    );
    assert!(
        (deleted.shape.volume() - box_volume()).abs() < 1e-6 * box_volume(),
        "the box is left as it is"
    );
}

#[test]
fn a_fillet_with_one_edge_on_a_suppressed_step_names_it_and_rounds_the_rest() {
    let mut pd = l_shape();
    let built = pd.build();
    let edges = vec![
        slab_edge(&built),
        long_edge(&built, 50.0, 30.0),
        long_edge(&built, 50.0, 0.0),
    ];
    let on_slab = edges[0].clone();
    assert_eq!(edges[1].name.step, Uuid::from_u128(BOX));
    add(
        &mut pd,
        FEATURE,
        ModelingOperation::Fillet(Fillet::new(2.0, FilletTarget::Edges(edges))),
    );
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(SLAB),
        suppressed: true,
    });
    let suppressed = pd.build();
    assert!(suppressed.errors.is_empty(), "{:?}", suppressed.errors);
    assert_eq!(
        suppressed
            .warnings
            .iter()
            .map(|w| (w.step, w.message.as_str()))
            .collect::<Vec<_>>(),
        [(
            Uuid::from_u128(FEATURE),
            "1 of 3 picked edges is on Step 4, which is suppressed."
        )]
    );
    assert_names_in_messages_follow(&pd);
    let lost = |pick: &TopoRef, suppressed| LostPick {
        step: Uuid::from_u128(FEATURE),
        pick: ListPick::Subshape(Box::new(pick.clone())),
        suppressed,
    };
    assert_eq!(suppressed.lost_picks, [lost(&on_slab, true)]);
    assert!(
        suppressed.shape.volume() < box_volume() - 1.0,
        "the two edges of the box are rounded"
    );

    let mut deleted = on_slab.clone();
    deleted.name.step = Uuid::from_u128(99);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(FEATURE),
        change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::Edges(vec![
            deleted.clone(),
            long_edge(&built, 50.0, 30.0),
            on_slab.clone(),
        ]))),
    });
    let both = pd.build();
    let messages: Vec<_> = both.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        ["2 of 3 picked edges were lost, 1 of them on Step 4, which is suppressed."]
    );
    assert_names_in_messages_follow(&pd);
    assert_eq!(
        both.lost_picks,
        [lost(&deleted, false), lost(&on_slab, true)]
    );
}
