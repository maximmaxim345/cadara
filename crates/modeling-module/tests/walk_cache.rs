mod common;
use common::{add, cube, rect_sketch};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletChange, FilletTarget};
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, Step, WalkCache,
};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionData};
use module::DataSection;
use occara::shape::Shape;
use std::cell::Cell;
use std::sync::Arc;
use uuid::Uuid;

fn three_cubes() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    cube(&mut pd, 3.0, 3);
    cube(&mut pd, 6.0, 5);
    pd
}

fn set_depth(pd: &mut PersistentData, extrude: u128, text: &str) {
    pd.apply(ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(extrude),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    });
}

fn assert_alike(cached: &BuiltModel, fresh: &BuiltModel) {
    assert!((cached.shape.volume() - fresh.shape.volume()).abs() < 1e-9);
    assert_eq!(cached.bodies.len(), fresh.bodies.len());
    assert_eq!(cached.errors, fresh.errors);
}

#[test]
fn a_walk_reading_the_same_steps_reuses_their_shapes() {
    let pd = three_cubes();
    let cache = WalkCache::default();
    let first = pd.build_cached(&NoProject, &cache.walk());
    let again = pd.build_cached(&NoProject, &cache.walk());
    assert!(again.shape.is_same(&first.shape));
    assert!(!pd.build().shape.is_same(&first.shape));
}

#[test]
fn a_walk_resumed_before_its_last_step_shares_no_face_with_the_last_model() {
    let mut pd = three_cubes();
    let cache = WalkCache::default();
    let first = pd.build_cached(&NoProject, &cache.walk());
    set_depth(&mut pd, 6, "2");
    let edited = pd.build_cached(&NoProject, &cache.walk());
    for face in edited.shape.faces() {
        let face = Shape::from_face(&face);
        assert!(first
            .shape
            .faces()
            .all(|old| !Shape::from_face(&old).is_same(&face)));
    }
}

#[test]
fn a_walk_ending_inside_the_cached_steps_shares_no_edge_with_the_last_model() {
    let pd = three_cubes();
    let cache = WalkCache::default();
    let last = pd.build_cached(&NoProject, &cache.walk());
    let session = SessionData {
        rollback: Rollback::After(Uuid::from_u128(4)),
        ..SessionData::default()
    };
    let rolled_back = pd.build_shown_cached(session.shown(), &NoProject, &cache.walk());
    assert_eq!(rolled_back.bodies.len(), 2);
    for edge in rolled_back.shape.edges() {
        let edge = Shape::from_edge(&edge);
        assert!(last
            .shape
            .edges()
            .all(|old| !Shape::from_edge(&old).is_same(&edge)));
    }
}

#[test]
fn a_resumed_walk_resolves_the_edges_its_shared_steps_named() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let built = pd.build();
    let target = built
        .shape
        .edges()
        .find_map(|e| built.names.reference(&Shape::from_edge(&e), &built.shape))
        .expect("the cube names its edges");
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(vec![target]),
        }),
    );
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(3),
        change: ModelingChange::Fillet(FilletChange::SetRadius(0.2)),
    });
    let resumed = pd.build_cached(&NoProject, &cache.walk());
    assert!(resumed.errors.is_empty(), "{:?}", resumed.errors);
    assert_alike(&resumed, &pd.build());
    assert!(resumed.shape.volume() < 1.0 - 1e-6);
}

#[test]
fn editing_a_middle_step_builds_what_a_fresh_walk_builds() {
    let mut pd = three_cubes();
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    set_depth(&mut pd, 4, "2");
    let cached = pd.build_cached(&NoProject, &cache.walk());
    assert_alike(&cached, &pd.build());
    assert!((cached.shape.volume() - 4.0).abs() < 1e-9);
}

#[test]
fn a_changed_parameter_rebuilds_the_steps_reading_it() {
    let mut pd = three_cubes();
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "depth", "2",
    )));
    set_depth(&mut pd, 2, "depth");
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "depth", "5",
    )));
    let cached = pd.build_cached(&NoProject, &cache.walk());
    assert!((cached.shape.volume() - 7.0).abs() < 1e-9);
}

/// The STEP file of one attachment, held only while `held` is set.
struct Arriving {
    attachment: Arc<project::Attachment>,
    held: Cell<bool>,
}

impl ProjectInputs for Arriving {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        self.held.get().then(|| Arc::clone(&self.attachment))
    }
}

#[test]
fn an_import_walked_without_its_file_builds_again_once_the_file_arrives() {
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let id = cb.add_attachment(include_bytes!("../../occara/tests/data/bracket.step").to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let files = Arriving {
        attachment: Arc::clone(view.attachment(id).unwrap()),
        held: Cell::new(false),
    };
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment: id,
            file_name: "bracket.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        }),
    );
    cube(&mut pd, 100.0, 2);
    let cache = WalkCache::default();
    assert_eq!(pd.build_cached(&files, &cache.walk()).errors.len(), 1);
    files.held.set(true);
    let arrived = pd.build_cached(&files, &cache.walk());
    assert!(arrived.errors.is_empty());
    assert_alike(&arrived, &pd.build_with(&files));
}

#[test]
fn a_finished_draft_builds_without_its_preview() {
    let mut pd = three_cubes();
    let extrude = ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(5),
        extent: ExtrudeExtent::Blind { depth: 2.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    });
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(7),
                name: "Step 7".into(),
                operation: extrude.clone(),
                part_number: None,
                expressions: Vec::new(),
                suppressed: false,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        }),
        ..SessionData::default()
    };
    let cache = WalkCache::default();
    let previewed = pd.build_shown_cached(session.shown(), &NoProject, &cache.walk());
    assert!(previewed.preview.is_some());
    add(&mut pd, 7, extrude);
    let finished = pd.build_cached(&NoProject, &cache.walk());
    assert_alike(&finished, &pd.build());
    assert!(finished.preview.is_none());
}

fn blind(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
    })
}

/// Pins of radius 1 and height 2 at the origin, at `moved` and below the diagonal, then a slab of `mode` on all.
fn pins(moved: (f64, f64), mode: ExtrudeMode) -> PersistentData {
    let mut pd = PersistentData::default();
    for (base, (x, y)) in [(1, (0.0, 0.0)), (3, (1.556, -1.556)), (5, moved)] {
        let center = Uuid::from_u128(base * 100);
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(
                center,
                SketchPoint {
                    pos: Point2D::new(x, y),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(base * 100 + 1),
                SketchEntity::Circle {
                    center,
                    radius: 1.0,
                },
            )],
            ..Sketch::default()
        };
        add(&mut pd, base, ModelingOperation::Sketch(sketch));
        add(&mut pd, base + 1, blind(base, 2.0, ExtrudeMode::NewBody));
    }
    let slab = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 2.0,
    };
    add(
        &mut pd,
        7,
        ModelingOperation::Sketch(rect_sketch(slab, 700, (-1.5, -3.0), (3.0, 3.0))),
    );
    let depth = if mode == ExtrudeMode::Add { 0.5 } else { -0.5 };
    add(&mut pd, 8, blind(7, depth, mode));
    pd
}

#[test]
fn a_pin_moved_in_and_out_of_overlap_builds_what_a_fresh_walk_builds() {
    for mode in [ExtrudeMode::Add, ExtrudeMode::Subtract] {
        let cache = WalkCache::default();
        for moved in [(1.556, 1.556), (1.2, 1.2), (1.556, 1.556), (1.2, 1.2)] {
            let pd = pins(moved, mode);
            assert_alike(&pd.build_cached(&NoProject, &cache.walk()), &pd.build());
        }
    }
}

/// [`three_cubes`], whose later cubes each note that they touch no body, then an add inside the
/// first cube that adds nothing and a fourth cube after it.
fn cubes_with_notes_and_a_warning() -> PersistentData {
    let mut pd = three_cubes();
    add(
        &mut pd,
        7,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            700,
            (0.2, 0.2),
            (0.8, 0.8),
        )),
    );
    add(
        &mut pd,
        8,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(7),
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
        }),
    );
    cube(&mut pd, 9.0, 9);
    pd
}

#[test]
fn a_step_taken_from_the_cache_brings_its_note_back() {
    let mut pd = cubes_with_notes_and_a_warning();
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    set_depth(&mut pd, 10, "2");
    let cached = pd.build_cached(&NoProject, &cache.walk());
    assert!(cached.notes.iter().any(|n| n.step == Uuid::from_u128(4)));
    assert_eq!(cached.notes, pd.build().notes);
}

#[test]
fn a_step_taken_from_the_cache_brings_its_warning_back() {
    let mut pd = cubes_with_notes_and_a_warning();
    let cache = WalkCache::default();
    let _ = pd.build_cached(&NoProject, &cache.walk());
    set_depth(&mut pd, 10, "2");
    let cached = pd.build_cached(&NoProject, &cache.walk());
    assert!(cached.warnings.iter().any(|w| w.step == Uuid::from_u128(8)));
    assert_eq!(cached.warnings, pd.build().warnings);
}
