use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, Snap};
use assembly_module::AssemblyModule;
use model_cache::{Halt, ModelCache, PartStep, Remote, Replica, Soon, WalkedStep};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::loft::{Loft, LoftChange};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::snap::SnapGeometry;
use modeling_module::step_error::WalkError;
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use modeling_module::VIEW_DEFLECTION;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

mod common;
use common::Fixture;

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
    restarts: AtomicUsize,
    first_away: bool,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.sent.lock().unwrap().push((id, request));
    }

    fn restart(&self) {
        self.sent.lock().unwrap().clear();
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }

    fn first_away(&self) -> bool {
        self.first_away
    }
}

fn remote() -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire::default());
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    (wire, cache)
}

/// Notes the steps a walk names to its project.
#[derive(Default)]
struct Walked(Mutex<Vec<WalkedStep>>);

impl ProjectInputs for Walked {
    fn walking(&self, step: WalkedStep) {
        self.0.lock().unwrap().push(step);
    }
}

/// Step `id` of `data` as a walk names it to its project.
fn walked(f: &Fixture, data: project::DataId, id: u128) -> PartStep {
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let walked = Walked::default();
    let _ = part.persistent.build_with(&walked);
    let step = walked
        .0
        .into_inner()
        .unwrap()
        .into_iter()
        .find(|walked| walked.step == uuid::Uuid::from_u128(id))
        .unwrap();
    PartStep { part: data, step }
}

/// The id of the one request waiting.
fn waiting(wire: &Wire) -> u64 {
    let sent = wire.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    sent[0].0
}

/// Serves every request sent so far and lands the replies, the count served.
fn serve(f: &Fixture, wire: &Wire, replica: &mut Replica, cache: &ModelCache) -> usize {
    let sent = std::mem::take(&mut *wire.sent.lock().unwrap());
    for (id, request) in &sent {
        let reply = replica.serve(request, f.registry()).unwrap();
        assert!(cache.land(*id, Some(&reply)));
    }
    sent.len()
}

fn bodies(cache: &Arc<ModelCache>, f: &Fixture, data: project::DataId) -> usize {
    cache
        .shown_ready(&f.view(), data)
        .unwrap()
        .model()
        .bodies
        .len()
}

#[test]
fn a_build_a_replica_landed_holds_until_the_part_changes() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    assert_eq!(bodies(&cache, &f, part), 1);
    assert!(wire.sent.lock().unwrap().is_empty());

    for (step, x, before) in [(3, 3.0, 1), (5, 6.0, 2)] {
        f.cube(part, x, step);
        assert_eq!(bodies(&cache, &f, part), before);
        assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    }

    assert_eq!(bodies(&cache, &f, part), 3);
    assert!(!cache.building(part));
    f.cube(part, 9.0, 7);
    assert_eq!(bodies(&cache, &f, part), 3);
    assert!(cache.building(part));
}

/// The name of each face and edge of `model` with the fingerprints it holds, in shape order.
fn names(model: &BuiltModel) -> Vec<String> {
    let subshapes = model.shape.faces().map(|f| Shape::from_face(&f));
    let subshapes = subshapes.chain(model.shape.edges().map(|e| Shape::from_edge(&e)));
    subshapes
        .map(|sub| {
            let name = model.names.name_of(&sub).unwrap();
            let held: Vec<_> = model
                .names
                .resolve(name)
                .iter()
                .map(|l| l.fingerprint)
                .collect();
            format!("{name:?} {held:?}")
        })
        .collect()
}

#[test]
fn a_model_a_replica_built_names_like_one_built_here() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 14.829_037_328_432_975, 3);
    let view = f.view();
    let _ = cache.shown_ready(&view, part).unwrap();

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let landed = cache.shown_ready(&view, part).unwrap();
    let here = ModelCache::new(modules::kinds())
        .shown(&view, part)
        .unwrap();
    assert_eq!(names(landed.model()), names(here.model()));
}

#[test]
fn an_undo_while_the_replica_builds_keeps_the_model_from_before_the_edit() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let before = f.view();
    let _ = cache.shown_ready(&before, part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let undone = Arc::new((*before).clone());
    let _ = cache.shown_ready(&undone, part).unwrap();

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let shown = cache.shown_ready(&undone, part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert!(wire.sent.lock().unwrap().is_empty());
}

#[test]
fn a_part_never_shown_builds_in_the_replica_when_asked_for_soon() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let view = f.view();

    assert!(matches!(cache.built_soon(&view, part), Soon::Building));
    assert!(matches!(cache.built_soon(&view, part), Soon::Building));
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );

    let Soon::Built(Ok(model)) = cache.built_soon(&view, part) else {
        panic!("the replica's model holds");
    };
    assert_eq!(model.bodies.len(), 1);
}

#[test]
fn an_abandoned_replica_leaves_the_builds_to_the_page() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();

    cache.abandon_remote();

    assert!(!cache.building(part));
    assert_eq!(bodies(&cache, &f, part), 2);
    assert_eq!(wire.sent.lock().unwrap().len(), 1);
}

#[test]
fn an_assembly_a_replica_built_holds_until_its_part_changes() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();

    f.place(assembly, 2, part, 5.0);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    serve(&f, &wire, &mut replica, &cache);
    let placed = cache.shown_ready(&f.view(), assembly).unwrap();
    assert_eq!(placed.model().occurrences.len(), 2);
    assert!(!cache.building(assembly));

    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    assert!(cache.building(assembly));
}

#[test]
fn a_failed_build_keeps_the_last_model_until_the_next_change_builds_on_a_new_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let (id, _) = wire.sent.lock().unwrap().pop().unwrap();

    assert!(cache.land(id, None));

    assert!(cache.take_failure(&f.view(), part));
    assert_eq!(bodies(&cache, &f, part), 1);
    assert!(wire.sent.lock().unwrap().is_empty());
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    assert_eq!(bodies(&cache, &f, part), 3);
}

#[test]
fn a_reply_that_cannot_be_read_fails_the_build_on_a_new_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let id = waiting(&wire);

    assert!(cache.land(id, Some(b"not a reply")));

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert!(cache.take_failure(&f.view(), part));
}

#[test]
fn a_stopped_build_builds_again_on_a_new_replica_without_the_step_it_walked() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let hanging = walked(&f, part, 4);
    cache.walking(waiting(&wire), Some(hanging));
    assert_eq!(cache.progress(&f.view(), part).unwrap().step, Some(hanging));

    cache.stop(part);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert_eq!(shown.model().errors.len(), 1);
    assert_eq!(
        shown.model().errors[0].error,
        WalkError::Halted(Halt::Stopped)
    );
}

#[test]
fn a_stop_of_an_earlier_state_leaves_no_step_out_of_the_project() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let (wire, cache) = remote();
    let last = f.project().history(f.registry()).unwrap();
    let key = last.entries().last().unwrap().key;
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let copy = f
        .project()
        .read_only_at(f.registry(), Some(key), project::UserStateAt::Present)
        .unwrap();
    let earlier = Arc::new(copy.create_view(f.registry()).unwrap());
    let _ = cache.shown_ready(&earlier, part).unwrap();
    cache.walking(waiting(&wire), Some(walked(&f, part, 4)));

    cache.stop(part);

    assert!(!cache.building(part), "the earlier state builds no more");
    let _ = cache.shown_ready(&earlier, part).unwrap();
    assert!(!cache.building(part), "until it is asked for anew");
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().errors, []);
    assert_eq!(shown.model().bodies.len(), 3);
}

#[test]
fn a_step_that_crashes_the_replica_is_tried_once_more_then_left_out() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let crashing = walked(&f, part, 4);

    for _ in 0..2 {
        let id = waiting(&wire);
        wire.sent.lock().unwrap().clear();
        cache.walking(id, Some(crashing));
        assert!(cache.land(id, None));
        assert!(!cache.take_failure(&f.view(), part));
    }

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(
        shown.model().errors[0].error,
        WalkError::Halted(Halt::Crashed)
    );
}

#[test]
fn a_first_build_away_shows_an_empty_model_until_the_replica_lands() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));

    assert_eq!(bodies(&cache, &f, part), 0);
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    assert_eq!(bodies(&cache, &f, part), 1);
}

#[test]
fn a_worker_that_fails_to_start_leaves_the_first_build_to_the_page() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    assert_eq!(bodies(&cache, &f, part), 0);

    // The app gives up on a worker that never starts once the cache let go of its locks.
    cache.abandon_remote();

    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert!(shown.model().shape.triangulated(VIEW_DEFLECTION));
    assert!(!cache.building(part));
    assert_eq!(wire.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_stop_while_waiting_behind_another_request_stops_the_one_served() {
    let mut f = Fixture::new();
    let first = f.part(0.0).1;
    let second = f.part(5.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), first).unwrap();
    let _ = cache.shown_ready(&f.view(), second).unwrap();
    f.cube(first, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), first).unwrap();
    let served = waiting(&wire);
    f.cube(second, 8.0, 3);
    let _ = cache.shown_ready(&f.view(), second).unwrap();
    let hanging = walked(&f, first, 4);
    cache.walking(served, Some(hanging));
    assert_eq!(
        cache.progress(&f.view(), second).unwrap().step,
        Some(hanging)
    );

    cache.stop(second);

    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        2
    );
    let errors = |data| {
        cache
            .shown_ready(&f.view(), data)
            .unwrap()
            .model()
            .errors
            .len()
    };
    assert_eq!(errors(first), 1);
    assert_eq!(errors(second), 0);
    assert_eq!(bodies(&cache, &f, second), 2);
}

#[test]
fn an_overridden_instance_reading_an_assembly_parameter_lands_and_holds_until_it_changes() {
    let mut f = Fixture::new();
    let (document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(document);
    f.change(
        table,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: leg,
            name: "Leg".into(),
        }),
    );
    let gap =
        |mm: f64| AssemblyTransaction::SetParameter(Parameter::new("gap", format!("{mm} mm")));
    f.change(table, gap(10.0));
    let depth = Parameter::new("depth", "1 mm");
    f.part_change(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.part_change(
        leg,
        ModelingTransaction::SetExpression {
            step_id: uuid::Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    f.place(table, 1, leg, 0.0);
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: uuid::Uuid::from_u128(1),
            change: InstanceChange::SetOverrides(ParameterOverrides::from([(
                depth.id,
                Expression::new("gap", Units::default()),
            )])),
        },
    );
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), table).unwrap();

    f.change(table, gap(20.0));
    let _ = cache.shown_ready(&f.view(), table).unwrap();
    serve(&f, &wire, &mut replica, &cache);
    let placed = cache.shown_ready(&f.view(), table).unwrap();
    let height = common::max_z(&placed.model().occurrences[0].source.shape);
    assert_eq!(
        ((height - 20.0).abs() < 1e-6, cache.building(table)),
        (true, false)
    );

    f.change(table, gap(30.0));
    let _ = cache.shown_ready(&f.view(), table).unwrap();
    assert!(cache.building(table));
}

#[test]
fn a_face_the_replica_mesher_left_out_lands_left_out() {
    let mut f = Fixture::new();
    let (_, part) = f.document::<ModelingModule>();
    f.half_turn(
        part,
        1,
        [-1.766_379_682_521_801_4e-7, 4.799_999_713_897_705],
        1.050_001_201_837_858_4,
        [
            [-7.000_000_953_674_316, -1.087_999_820_709_228_5],
            [7.000_000_476_837_158, 0.895_333_528_518_676_8],
        ],
    );
    f.half_turn(
        part,
        3,
        [1.360_000_133_514_404_3, -4.800_000_190_734_863],
        1.049_999_713_897_705,
        [
            [-7.0, 1.280_666_828_155_517_6],
            [6.999_998_092_651_367, -0.702_666_521_072_387_7],
        ],
    );
    let (wire, cache) = remote();
    let view = f.view();
    let _ = cache.built_soon(&view, part);

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 0);
    let Soon::Built(Ok(model)) = cache.built_soon(&view, part) else {
        panic!("the replica's model lands");
    };
    let mesh = model.shape.mesh_mapped(VIEW_DEFLECTION).unwrap();
    let counts: Vec<usize> = mesh.face_spans().iter().map(|span| span.count).collect();
    assert_eq!(counts.iter().filter(|&&n| n == 0).count(), 1, "{counts:?}");
}

#[test]
fn a_replica_builds_the_host_of_a_part_edited_in_place_with_the_draft_opened_after() {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let table = f.assembly();
    f.place(table, 1, leg, 0.0);
    f.place(table, 2, leg, 2.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let second_height = |cache: &Arc<ModelCache>, f: &Fixture| {
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        let (shown, settled) = cache
            .hosting_tracked(&tracked, table, uuid::Uuid::from_u128(1), leg)
            .unwrap();
        let occurrences = &shown.model().occurrences;
        assert!(!occurrences[0].shown);
        let (min, max) = occurrences[1].source.shape.bounding_box().unwrap();
        ((max[2] - min[2]).round(), settled)
    };
    assert_eq!(second_height(&cache, &f), (1.0, true));

    f.open_depth_draft(leg, uuid::Uuid::from_u128(2), 4.0);
    assert_eq!(second_height(&cache, &f), (1.0, false));
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(second_height(&cache, &f), (4.0, true));
}

/// Draws a rectangle, a triangle, a rectangle and a hexagon 15 mm above each other in `part` and
/// lofts them. They differ in their number of corners, so the sides of the loft are numbered.
fn numbered_loft(f: &mut Fixture, part: project::DataId) {
    let sections: [&[(f64, f64)]; 4] = [
        &[(-10.0, -8.0), (10.0, -8.0), (10.0, 8.0), (-10.0, 8.0)],
        &[(9.55, 2.96), (-7.34, 6.8), (-2.22, -9.75)],
        &[(-5.0, -7.0), (5.0, -7.0), (5.0, 7.0), (-5.0, 7.0)],
        &[
            (8.955, 0.898),
            (3.699, 8.205),
            (-5.256, 7.306),
            (-8.955, -0.898),
            (-3.699, -8.205),
            (5.256, -7.306),
        ],
    ];
    for (i, corners) in (1u128..).zip(sections) {
        let (ids, count) = (i * 1000, corners.len() as u128);
        let point = |(k, (x, y)): (u128, &(f64, f64))| {
            let pos = Point2D::new(*x, *y);
            (Uuid::from_u128(ids + k), SketchPoint { pos, fixed: false })
        };
        let line = |k| {
            let start = Uuid::from_u128(ids + k);
            let end = Uuid::from_u128(ids + (k + 1) % count);
            (
                Uuid::from_u128(ids + 10 + k),
                SketchEntity::Line { start, end },
            )
        };
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY).with_offset(15.0 * (i - 1) as f64),
            points: (0..).zip(corners).map(point).collect(),
            entities: (0..count).map(line).collect(),
            ..Sketch::default()
        };
        f.step(part, i, ModelingOperation::Sketch(sketch));
    }
    let loft = Loft {
        sections: [1, 2, 3, 4].map(Uuid::from_u128).to_vec(),
        ..Loft::new()
    };
    f.step(part, LOFT, ModelingOperation::Loft(loft));
}

const LOFT: u128 = 10;

/// A corner on the front of the bottom, along the seam that rises from it, and a side next to the
/// seam. Only the number of the seam tells it from others, and another order gives it to another.
fn on_a_seam(model: &BuiltModel) -> (SnapGeometry, TopoRef) {
    let corner = Shape::from_vertex(&Vertex::from_point(&Point::new(-5.714, -8.0, 0.0)));
    let near = |sub: &Shape| sub.distance(&corner).is_some_and(|d| d.value < 0.01);
    let named = |sub: Shape| model.names.reference(&sub, &model.shape).unwrap();
    let rises = |named: &TopoRef| named.fingerprint.centroid[2] > 1.0;
    let mut vertices = model.shape.vertices().map(|v| Shape::from_vertex(&v));
    let vertex = Box::new(named(vertices.find(near).unwrap()));
    let edges = model.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = edges.filter(near).map(named).find(rises).unwrap();
    let faces = model.shape.faces().map(|f| Shape::from_face(&f));
    let side = faces.filter(near).map(named).find(rises).unwrap();
    (SnapGeometry::Vertex { vertex, edge }, side)
}

#[test]
fn a_loft_a_replica_rebuilt_in_another_order_warns_on_the_page_and_in_its_assembly() {
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>().1;
    numbered_loft(&mut f, part);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let (at, side) = on_a_seam(cache.shown_ready(&f.view(), part).unwrap().model());
    let picks: Vec<TopoRef> = at.references().into_iter().cloned().collect();
    let table = f.assembly();
    f.place(table, 1, part, 0.0);
    f.place(table, 2, part, 100.0);
    let snap = |instance, at, on| Some(Box::new(Snap::new(Uuid::from_u128(instance), at, on)));
    let joint = Joint {
        id: Uuid::from_u128(3),
        first: snap(1, at, Some(side)),
        second: snap(2, SnapGeometry::Origin { axis: WorldAxis::Z }, None),
        ..Joint::default()
    };
    f.change(table, AssemblyTransaction::AddJoint(joint));
    let warned = |f: &Fixture| {
        let shown = cache.shown_ready(&f.view(), table).unwrap();
        let built = shown.output::<BuiltAssembly>().unwrap();
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        built.joint_warnings.clone()
    };
    let doubted = |f: &Fixture| {
        let shown = cache.shown_ready(&f.view(), part).unwrap();
        let names = &shown.model().names;
        picks.iter().any(|pick| names.found_by_fingerprint(pick))
    };
    let _ = (doubted(&f), warned(&f));
    serve(&f, &wire, &mut replica, &cache);
    assert_eq!((doubted(&f), warned(&f)), (false, vec![]));

    let moved = [1, 3, 2, 4].map(Uuid::from_u128).to_vec();
    f.part_change(
        part,
        ModelingTransaction::Edit {
            step_id: Uuid::from_u128(LOFT),
            change: ModelingChange::Loft(LoftChange::SetSections(moved)),
        },
    );
    let _ = (doubted(&f), warned(&f));
    assert!(serve(&f, &wire, &mut replica, &cache) > 0);

    assert!(!cache.building(part) && !cache.building(table));
    assert_eq!(
        (doubted(&f), warned(&f)),
        (true, vec![(Uuid::from_u128(3), 0)])
    );
}
