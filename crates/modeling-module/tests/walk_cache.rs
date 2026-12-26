mod common;
use common::{add, cube, rect_sketch};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::{Halt, NoProject, ProjectInputs, WalkedStep};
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
use std::cell::{Cell, RefCell};
use std::sync::{mpsc, Arc};
use std::time::Duration;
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

fn assert_no_shared_edge(shape: &Shape, other: &Shape) {
    for edge in shape.edges() {
        let edge = Shape::from_edge(&edge);
        assert!(other
            .edges()
            .all(|old| !Shape::from_edge(&old).is_same(&edge)));
    }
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
    // The second walk takes all its steps from the first.
    for _ in 0..2 {
        let rolled_back = pd.build_shown_cached(session.shown(), &NoProject, &cache.walk());
        assert_eq!(rolled_back.bodies.len(), 2);
        assert_no_shared_edge(&rolled_back.shape, &last.shape);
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
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(vec![target]))),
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
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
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
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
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
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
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
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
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

/// Notes the steps a walk applies and those it names as walked, and calls `before` with each it applies.
struct Watched<F: Fn(u128)> {
    applied: RefCell<Vec<u128>>,
    named: RefCell<Vec<u128>>,
    before: F,
}

impl<F: Fn(u128)> Watched<F> {
    const fn new(before: F) -> Self {
        Self {
            applied: RefCell::new(Vec::new()),
            named: RefCell::new(Vec::new()),
            before,
        }
    }
}

impl<F: Fn(u128)> ProjectInputs for Watched<F> {
    fn walking(&self, step: WalkedStep) {
        self.named.borrow_mut().push(step.step.as_u128());
    }

    fn halted(&self, step: WalkedStep) -> Option<Halt> {
        self.applied.borrow_mut().push(step.step.as_u128());
        (self.before)(step.step.as_u128());
        None
    }
}

#[test]
fn a_walk_beside_a_running_one_takes_the_steps_of_the_last_walk_on_copies() {
    let pd = three_cubes();
    let mut edited = pd.clone();
    set_depth(&mut edited, 6, "2");
    let cache = WalkCache::default();
    let last = pd.build_cached(&NoProject, &cache.walk());
    let beside = RefCell::new(None);
    let running = Watched::new(|_| {
        let inputs = Watched::new(|_| ());
        let model = pd.build_cached(&inputs, &cache.join());
        *beside.borrow_mut() = Some((model, inputs.applied.into_inner()));
    });
    let kept = edited.build_cached(&running, &cache.join());

    assert_eq!(*running.applied.borrow(), [6]);
    let (beside, applied) = beside
        .into_inner()
        .expect("a walk ran beside the edited step");
    assert_eq!(applied, [0_u128; 0]);
    assert_alike(&beside, &last);
    assert_no_shared_edge(&beside.shape, &last.shape);
    assert_alike(&kept, &edited.build());
    let again = Watched::new(|_| ());
    let _ = edited.build_cached(&again, &cache.join());
    assert_eq!(*again.applied.borrow(), [0_u128; 0]);
}

/// A walk run beside another one, with the steps it applied and those it named as walked.
struct Beside {
    model: BuiltModel,
    applied: Vec<u128>,
    named: Vec<u128>,
}

/// Runs the walk of `pd` as `session` shows it on `cache`, and once it reached `step` that of `other` beside it on
/// another thread, giving that one time to ask for the steps it waits for before `then` runs in the first.
fn beside_from(
    [pd, other]: [&PersistentData; 2],
    session: &SessionData,
    cache: &WalkCache,
    step: u128,
    then: impl Fn(),
) -> (Option<BuiltModel>, Beside) {
    std::thread::scope(|scope| {
        let (reached, start) = mpsc::channel();
        let beside = scope.spawn(move || {
            start.recv().expect("the first walk reaches the step");
            let inputs = Watched::new(|_| ());
            let walking = cache.join();
            Beside {
                model: other.build_shown_cached(session.shown(), &inputs, &walking),
                applied: inputs.applied.into_inner(),
                named: inputs.named.into_inner(),
            }
        });
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let inputs = Watched::new(|at| {
                if at == step {
                    reached.send(()).expect("the other walk waits for it");
                    std::thread::sleep(Duration::from_millis(300));
                    then();
                }
            });
            pd.build_shown_cached(session.shown(), &inputs, &cache.join())
        }));
        (first.ok(), beside.join().expect("the walk beside it ends"))
    })
}

#[test]
fn a_walk_beside_one_ahead_on_the_same_steps_walks_only_the_steps_they_do_not_share() {
    let pd = three_cubes();
    let mut other = pd.clone();
    set_depth(&mut other, 6, "2");
    let cache = WalkCache::default();
    let session = SessionData::default();
    let (first, beside) = beside_from([&pd, &other], &session, &cache, 3, || ());
    let first = first.expect("the first walk ends");
    assert_eq!(beside.applied, [6]);
    assert_alike(&beside.model, &other.build());
    assert_no_shared_edge(&beside.model.shape, &first.shape);
    assert_alike(&first, &pd.build());
}

#[test]
fn a_walk_waiting_for_another_names_the_step_that_one_is_on() {
    let pd = three_cubes();
    let mut other = pd.clone();
    set_depth(&mut other, 6, "2");
    let cache = WalkCache::default();
    let session = SessionData::default();
    let (_, beside) = beside_from([&pd, &other], &session, &cache, 3, || ());
    assert_eq!(beside.named, [3, 4, 5, 6]);
}

#[test]
fn a_walk_that_panics_leaves_the_cache_and_the_walk_waiting_for_it_whole() {
    let pd = three_cubes();
    let mut other = pd.clone();
    set_depth(&mut other, 6, "2");
    let cache = WalkCache::default();
    let session = SessionData::default();
    let (first, beside) = beside_from([&pd, &other], &session, &cache, 3, || {
        panic!("the test asks for it")
    });
    assert!(first.is_none());
    assert_alike(&beside.model, &other.build());

    let _ = pd.build_cached(&NoProject, &cache.join());
    let again = Watched::new(|_| ());
    assert_alike(&pd.build_cached(&again, &cache.join()), &pd.build());
    assert_eq!(*again.applied.borrow(), [0_u128; 0]);
}

/// A cube and a sketch overlapping it, with a draft open that adds the sketch extruded.
fn adding() -> (PersistentData, SessionData) {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 300, (0.5, 0.2), (2.0, 0.8));
    add(&mut pd, 3, ModelingOperation::Sketch(sketch));
    let item = Step {
        id: Uuid::from_u128(4),
        name: "Step 4".to_owned(),
        operation: blind(3, 0.5, ExtrudeMode::Add),
        part_number: None,
        expressions: Vec::new(),
        suppressed: false,
        merged: false,
        piece_marks: vec![],
        joins_touching: true,
    };
    let session = SessionData {
        draft: Some(Draft {
            item,
            origin: DraftOrigin::New(None),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        }),
        ..SessionData::default()
    };
    (pd, session)
}

fn assert_no_shared_body(model: &BuiltModel, other: &BuiltModel) {
    assert_eq!(model.bodies.len(), other.bodies.len());
    for body in &model.bodies {
        for other in &other.bodies {
            assert_no_shared_edge(&body.shape, &other.shape);
        }
    }
}

#[test]
fn the_bodies_a_draft_lists_are_copied_from_the_last_walk() {
    let (pd, session) = adding();
    let cache = WalkCache::default();
    let last = pd.build_shown_cached(session.shown(), &NoProject, &cache.walk());
    let _keeps = cache.walk();
    let beside = pd.build_shown_cached(session.shown(), &NoProject, &cache.join());
    assert_no_shared_body(&beside, &last);
}

#[test]
fn the_bodies_a_draft_lists_are_copied_from_the_running_walk() {
    let (pd, session) = adding();
    let cache = WalkCache::default();
    let (first, beside) = beside_from([&pd, &pd], &session, &cache, 2, || ());
    assert_eq!(beside.applied, [0_u128; 0]);
    assert_no_shared_body(&beside.model, &first.expect("the first walk ends"));
}

#[test]
fn a_walk_beside_one_stuck_in_a_later_step_ends_before_it() {
    let pd = three_cubes();
    let mut other = pd.clone();
    set_depth(&mut other, 4, "2");
    let cache = WalkCache::default();
    let beside = RefCell::new(None);
    let stuck = Watched::new(|step| {
        if step == 6 {
            *beside.borrow_mut() = Some(other.build_cached(&NoProject, &cache.join()));
        }
    });
    let _ = pd.build_cached(&stuck, &cache.join());
    assert_alike(
        &beside
            .into_inner()
            .expect("a walk ran beside the last step"),
        &other.build(),
    );
}
