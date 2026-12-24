use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BLOCK_SKETCH: u128 = 1;
const BLOCK: u128 = 2;
const CEILING_SKETCH: u128 = 3;
const CEILING: u128 = 4;
const POCKET_SKETCH: u128 = 5;
const POCKET: u128 = 6;
const PULL: u128 = 7;

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A 40 x 20 x 20 block 480 mm from the origin along X, and a 10 x 10 x 10 ceiling at z 50
/// over the origin.
fn far_block_under_a_ceiling() -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        BLOCK_SKETCH,
        ModelingOperation::Sketch(rect_sketch(xy.clone(), 100, (480.0, 0.0), (520.0, 20.0))),
    );
    add(
        &mut pd,
        BLOCK,
        extrude(
            BLOCK_SKETCH,
            ExtrudeExtent::Blind { depth: 20.0 },
            ExtrudeMode::Add,
        ),
    );
    add(
        &mut pd,
        CEILING_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            xy.with_offset(50.0),
            300,
            (0.0, 0.0),
            (10.0, 10.0),
        )),
    );
    add(
        &mut pd,
        CEILING,
        extrude(
            CEILING_SKETCH,
            ExtrudeExtent::Blind { depth: 10.0 },
            ExtrudeMode::NewBody,
        ),
    );
    pd
}

const BLOCK_VOLUME: f64 = 40.0 * 20.0 * 20.0;
const CEILING_VOLUME: f64 = 1000.0;

/// The face of `built` whose centroid lies at `at`, as a reference.
fn face_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a face there");
    built
        .names
        .reference(&face, &built.shape)
        .expect("every face is named")
}

#[test]
fn a_pocket_from_an_offset_sketch_far_from_its_origin_cuts_down_to_a_parallel_face() {
    let mut pd = far_block_under_a_ceiling();
    let bottom = face_at(&pd.build(), [500.0, 10.0, 0.0]);
    add(
        &mut pd,
        POCKET_SKETCH,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(20.0),
            500,
            (495.0, 5.0),
            (505.0, 15.0),
        )),
    );
    add(
        &mut pd,
        POCKET,
        extrude(
            POCKET_SKETCH,
            ExtrudeExtent::UpToFace(Box::new(bottom)),
            ExtrudeMode::Subtract,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let removed = BLOCK_VOLUME + CEILING_VOLUME - built.shape.volume();
    assert!((removed - 10.0 * 10.0 * 20.0).abs() < 1e-6, "{removed}");
    assert_eq!(
        built.shape.faces().count(),
        6 + 4 + 6,
        "the pocket runs through"
    );
}

#[test]
fn a_face_far_from_the_origin_pulls_up_to_a_parallel_face() {
    let mut pd = far_block_under_a_ceiling();
    let built = pd.build();
    let top = face_at(&built, [500.0, 10.0, 20.0]);
    let ceiling = face_at(&built, [5.0, 5.0, 50.0]);
    add(
        &mut pd,
        PULL,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::UpToFace(Box::new(ceiling)),
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: vec![top],
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let added = built.shape.volume() - BLOCK_VOLUME - CEILING_VOLUME;
    assert!((added - 40.0 * 20.0 * 30.0).abs() < 1e-6, "{added}");
}
