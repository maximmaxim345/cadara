use model_cache::{
    Background, Extras, Lines, LinesError, LinesTask, ModelCache, PartStep, Remote, Replica,
    SheetCut, Soon, ViewParts,
};
use project::{DataId, ProjectView};
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use view_lines::{Direction, LineKind};

use assembly_module::explosion::{Exploded, Extent};
use assembly_module::session::SessionChange;
use assembly_module::AssemblyModule;

use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;

mod common;
use common::{walked, Fixture};

const SMOOTH: Extras = Extras {
    smooth: true,
    axes: false,
};

type Work = Box<dyn FnOnce() + Send>;

/// Holds the work it is given until the test runs it.
#[derive(Default)]
struct Queue {
    work: Mutex<Vec<Work>>,
    landed: AtomicUsize,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Background for Queue {
    fn spawn(&self, work: Work) {
        self.work.lock().unwrap().push(work);
    }

    fn landed(&self) {
        self.landed.fetch_add(1, Ordering::SeqCst);
    }
}

impl Queue {
    fn run(&self) {
        while let Some(work) = self.work.lock().unwrap().pop() {
            work();
        }
    }
}

/// Requests with their ids.
type Requests = Mutex<Vec<(u64, Vec<u8>)>>;

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    builds: Requests,
    drawn: Requests,
    forgotten: Mutex<Vec<u64>>,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.builds.lock().unwrap().push((id, request));
    }

    fn draw(&self, id: u64, request: Vec<u8>) {
        self.drawn.lock().unwrap().push((id, request));
    }

    fn forget(&self, id: u64) {
        self.forgotten.lock().unwrap().push(id);
    }

    fn read(&self, _id: u64, _file: &[u8], _to_store: bool) {}

    fn drop_read(&self, _id: u64) {}

    fn compare(&self, _id: u64, _request: Vec<u8>) {}

    fn restart(&self) {}
}

/// The request sent last.
fn take(requests: &Requests) -> (u64, Vec<u8>) {
    requests.lock().unwrap().pop().unwrap()
}

fn remote() -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire::default());
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    (wire, cache)
}

fn run(task: LinesTask, go_on: impl Fn() -> bool) -> Option<Lines> {
    let mut running = pin!(task.run(async || go_on()));
    match running
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(lines) => lines,
        Poll::Pending => panic!("nothing in it waits"),
    }
}

fn bodies(cache: &Arc<ModelCache>, view: &Arc<ProjectView>, part: DataId) -> ViewParts {
    let built = cache.built_ready(view, part).unwrap();
    ViewParts::Bodies(built.bodies.iter().map(|body| body.id.clone()).collect())
}

fn ask(
    cache: &Arc<ModelCache>,
    view: &Arc<ProjectView>,
    data: DataId,
    parts: ViewParts,
) -> model_cache::AskedLines {
    ask_from(cache, view, data, parts, Direction::Front)
}

fn ask_from(
    cache: &Arc<ModelCache>,
    view: &Arc<ProjectView>,
    data: DataId,
    parts: ViewParts,
    from: Direction,
) -> model_cache::AskedLines {
    match cache.view_lines(view, data, parts, from.frame(), SMOOTH) {
        Some(Soon::Built(Ok(asked))) => asked,
        other => panic!("the model is built, not {other:?}"),
    }
}

/// The least and the greatest x of `lines`.
fn across(lines: &Lines) -> [f64; 2] {
    let lines = lines.as_ref().unwrap();
    let xs: Vec<f64> = (lines.iter())
        .flat_map(|line| line.curve.points(0.01))
        .map(|point| point[0])
        .collect();
    [
        xs.iter().copied().fold(f64::MAX, f64::min),
        xs.iter().copied().fold(f64::MIN, f64::max),
    ]
}

#[test]
fn lines_are_worked_out_on_a_thread_of_their_own_until_dropped() {
    let mut f = Fixture::new();
    let part = f.part(3.0).1;
    let queue = Arc::new(Queue::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let view = f.view();
    let parts = bodies(&cache, &view, part);
    queue.run();
    let before = queue.landed.load(Ordering::SeqCst);

    let asked = ask(&cache, &view, part, parts.clone());
    assert_eq!(asked.get(), None);
    assert!(cache.drawing_lines());
    queue.run();
    assert_eq!(across(&asked.get().unwrap()), [3.0, 4.0]);
    assert!(!cache.drawing_lines());
    assert_eq!(queue.landed.load(Ordering::SeqCst), before + 1);

    drop(ask(&cache, &view, part, parts));
    queue.run();
    assert_eq!(queue.landed.load(Ordering::SeqCst), before + 1);
}

#[test]
fn a_replica_works_out_the_same_lines() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let view = f.view();
    let here = Arc::new(ModelCache::new(modules::kinds()));
    let mut parts = bodies(&here, &view, part);
    if let ViewParts::Bodies(ids) = &mut parts {
        ids.remove(0);
    }
    let own = ask(&here, &view, part, parts.clone()).get().unwrap();
    assert_eq!(
        across(&own),
        [3.0, 4.0],
        "only the second body is asked for"
    );

    let (wire, cache) = remote();
    cache.built_ready(&view, part).unwrap();
    let asked = ask(&cache, &view, part, parts.clone());
    let (id, request) = take(&wire.drawn);
    let mut replica = Replica::new(modules::kinds());
    let task = replica.lines(&request, f.registry()).unwrap();
    let lines = run(task, || true).unwrap();
    assert_eq!(asked.get(), None);
    cache.land_lines(id, &LinesTask::reply(Some(&lines)));
    assert_eq!(asked.get(), Some(own));
    drop(asked);
    assert!(wire.forgotten.lock().unwrap().is_empty());

    drop(ask(&cache, &view, part, parts));
    let (id, request) = take(&wire.drawn);
    assert_eq!(*wire.forgotten.lock().unwrap(), [id]);
    let task = replica.lines(&request, f.registry()).unwrap();
    assert_eq!(run(task, || false), None);
}

#[test]
fn a_view_of_an_assembly_shows_its_instances_in_place() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 5.0);
    f.place(assembly, 2, part, 9.0);
    let view = f.view();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    cache.shown_ready(&view, assembly).unwrap();
    let instances = |ids: &[u128]| {
        ViewParts::Instances(ids.iter().map(|id| uuid::Uuid::from_u128(*id)).collect())
    };
    let seen = |parts| across(&ask(&cache, &view, assembly, parts).get().unwrap());
    assert_eq!(seen(instances(&[1, 2])), [5.0, 10.0]);
    assert_eq!(seen(instances(&[2])), [9.0, 10.0]);

    let id = uuid::Uuid::from_u128(30);
    f.change(assembly, common::pulled_apart(id, 2, [7.0, 0.0, 0.0]));
    let exploded = Exploded {
        explosion: id,
        extent: Extent::APART,
    };
    f.session::<AssemblyModule>(assembly, SessionChange::Explode(Some(exploded)));
    let view = f.view();
    let shown = cache.shown_ready(&view, assembly).unwrap();
    let x = |place: usize| shown.model().occurrences[place].placement.translation.x;
    assert_eq!(x(1), 16.0, "the session shows them apart");
    let lines = ask(&cache, &view, assembly, instances(&[1, 2])).get();
    assert_eq!(across(&lines.unwrap()), [5.0, 10.0]);
}

#[test]
fn everything_of_a_model_shows_alike_here_and_from_a_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 5.0);
    f.place(assembly, 2, part, 9.0);
    let view = f.view();
    let here = Arc::new(ModelCache::new(modules::kinds()));
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    for (data, wide) in [(part, [0.0, 4.0]), (assembly, [5.0, 13.0])] {
        here.built_ready(&view, data).unwrap();
        cache.built_ready(&view, data).unwrap();
        for from in [Direction::Front, Direction::Iso] {
            let own = ask_from(&here, &view, data, ViewParts::All, from);
            let own = own.get().unwrap();
            if from == Direction::Front {
                assert_eq!(across(&own), wide);
            }

            let asked = ask_from(&cache, &view, data, ViewParts::All, from);
            let (id, request) = take(&wire.drawn);
            let task = replica.lines(&request, f.registry()).unwrap();
            let lines = run(task, || true).unwrap();
            cache.land_lines(id, &LinesTask::reply(Some(&lines)));
            assert_eq!(asked.get(), Some(own));
        }
    }
}

/// What a view on a sheet shows apart as the exploded view `id`.
fn apart(id: uuid::Uuid) -> ViewParts {
    ViewParts::OnSheet {
        explosion: Some(id),
        left_out: BTreeSet::new(),
        cut: None,
    }
}

#[test]
fn a_part_left_out_goes_with_its_trail_and_hides_nothing() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 5.0);
    f.place(assembly, 2, part, 9.0);
    let id = uuid::Uuid::from_u128(30);
    f.change(assembly, common::pulled_apart(id, 2, [7.0, 0.0, 0.0]));
    let view = f.view();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let model = cache.built_ready(&view, assembly).unwrap();
    let without = |explosion, ids: &[u128]| ViewParts::OnSheet {
        explosion,
        left_out: ids.iter().map(|id| uuid::Uuid::from_u128(*id)).collect(),
        cut: None,
    };
    let seen = |parts: &ViewParts| ask(&cache, &view, assembly, parts.clone()).get().unwrap();
    let trails = |lines: &Lines| {
        let lines = lines.as_ref().unwrap().iter();
        lines.filter(|line| line.kind == LineKind::Trail).count()
    };
    let owners = |parts: &ViewParts| {
        let owners = parts.owners(&model).into_iter().flatten();
        owners.map(|id| id.as_u128()).collect::<Vec<_>>()
    };

    assert_eq!(owners(&without(Some(id), &[])), [1, 2]);
    let first = without(Some(id), &[2]);
    assert_eq!(
        (across(&seen(&first)), trails(&seen(&first))),
        ([5.0, 6.0], 0)
    );
    assert_eq!(owners(&first), [1]);
    let second = without(Some(id), &[1]);
    // Its trail starts in the middle of where it stands assembled.
    assert_eq!(across(&seen(&second)), [9.5, 17.0]);
    assert!(trails(&seen(&second)) >= 1);
    // The lines count the bodies that are left.
    assert_eq!(owners(&second), [2]);
    assert_eq!(second.body(&model, 0).unwrap().0.unwrap().as_u128(), 2);
    assert!(second.body(&model, 1).is_none());
    assert_eq!(across(&seen(&without(None, &[1]))), [9.0, 10.0]);

    let unknown = without(None, &[77]);
    assert_eq!(seen(&unknown), seen(&ViewParts::All));
    assert!(seen(&without(None, &[1, 2])).unwrap().is_empty());
}

#[test]
fn an_exploded_view_shows_alike_here_and_from_a_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 5.0);
    f.place(assembly, 2, part, 9.0);
    let id = uuid::Uuid::from_u128(30);
    f.change(assembly, common::pulled_apart(id, 2, [7.0, 0.0, 0.0]));
    let view = f.view();
    let here = Arc::new(ModelCache::new(modules::kinds()));
    here.built_ready(&view, assembly).unwrap();
    let seen = |parts| ask(&here, &view, assembly, parts).get().unwrap();
    let own = seen(apart(id));
    assert_eq!(across(&own), [5.0, 17.0]);
    let trails = |lines: &Lines| {
        let lines = lines.as_ref().unwrap().iter();
        lines.filter(|line| line.kind == LineKind::Trail).count()
    };
    // From the middle of the part at x 9.5 to 16.5, the last half millimeter within it.
    assert!(trails(&own) >= 1);
    let together = seen(ViewParts::All);
    assert_eq!((across(&together), trails(&together)), ([5.0, 10.0], 0));
    let gone = seen(apart(uuid::Uuid::from_u128(31)));
    assert_eq!(gone, together, "one that is gone shows the parts together");

    let (wire, cache) = remote();
    cache.built_ready(&view, assembly).unwrap();
    let asked = ask(&cache, &view, assembly, apart(id));
    let (request_id, request) = take(&wire.drawn);
    let task = Replica::new(modules::kinds())
        .lines(&request, f.registry())
        .unwrap();
    let lines = run(task, || true).unwrap();
    cache.land_lines(request_id, &LinesTask::reply(Some(&lines)));
    assert_eq!(asked.get(), Some(own));
}

#[test]
fn a_dying_replica_takes_its_lines_before_a_build_is_blamed() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let view = f.view();
    let parts = bodies(&cache, &view, part);
    let asked = ask(&cache, &view, part, parts);
    f.cube(part, 3.0, 3);
    let _ = cache.built_ready(&f.view(), part);
    assert_eq!(wire.builds.lock().unwrap().len(), 1);

    cache.replica_died();
    assert_eq!(asked.get(), Some(Err(LinesError::CutOff)));
    assert_eq!(
        wire.builds.lock().unwrap().len(),
        2,
        "the build is sent again"
    );
    assert!(cache.building(part));

    cache.replica_died();
    assert!(!cache.building(part), "now the build is what fails");
}

/// The steps the second replica of the test below started on.
static WALKS: Mutex<Vec<PartStep>> = Mutex::new(Vec::new());

#[test]
fn a_new_replica_leaves_a_stopped_step_out_of_the_lines() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    cache.built_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let view = f.view();
    let _ = cache.built_ready(&view, part);
    cache.walking(take(&wire.builds).0, Some(walked(&f, part, 4)));
    cache.stop(part);
    let mut first = Replica::new(modules::kinds());
    let (id, request) = take(&wire.builds);
    let served = first.serve(&request, f.registry(), &mut |reply| {
        cache.land(id, Some(&reply));
    });
    served.unwrap();
    cache.replica_died();

    let parts = bodies(&cache, &view, part);
    let asked = ask(&cache, &view, part, parts);
    let (id, request) = take(&wire.drawn);
    let mut second = Replica::new(modules::kinds()).reporting(|step| {
        WALKS.lock().unwrap().extend(step);
    });
    let lines = run(second.lines(&request, f.registry()).unwrap(), || true);
    cache.land_lines(id, &LinesTask::reply(lines.as_ref()));
    assert_eq!(across(&asked.get().unwrap()), [0.0, 1.0]);
    let walks = WALKS.lock().unwrap();
    assert!(!walks.is_empty(), "the second replica builds the part anew");
    assert!(
        !walks.contains(&walked(&f, part, 4)),
        "it never starts on the step"
    );
}

#[test]
fn a_replica_dying_on_lines_no_one_wants_any_more_leaves_the_waiting_build() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let view = f.view();
    let parts = bodies(&cache, &view, part);
    drop(ask(&cache, &view, part, parts.clone()));
    f.cube(part, 3.0, 3);
    let _ = cache.built_ready(&f.view(), part);
    cache.replica_died();
    assert!(cache.building(part), "the lines may be what ended it");

    drop(ask(&cache, &view, part, parts));
    cache.land_lines(take(&wire.drawn).0, &LinesTask::reply(None));
    cache.replica_died();
    assert!(!cache.building(part), "the replica was done with the lines");
}

#[test]
fn lines_that_can_not_be_had_say_why() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let view = f.view();
    let parts = bodies(&cache, &view, part);
    let asked = ask(&cache, &view, part, parts.clone());
    let (id, _) = take(&wire.drawn);
    cache.land_lines(id, br#"{"Ok":[null]}"#);
    assert_eq!(asked.get(), Some(Err(LinesError::Damaged)));

    let _asked = ask(&cache, &view, part, parts);
    let (_, mut request) = take(&wire.drawn);
    // The replica is asked for data it has no document of.
    let known = serde_json::to_vec(&part).unwrap();
    let unknown = serde_json::to_vec(&uuid::Uuid::from_u128(9)).unwrap();
    let at = request.windows(known.len()).rposition(|w| w == known);
    request[at.unwrap()..][..unknown.len()].copy_from_slice(&unknown);
    let task = Replica::new(modules::kinds())
        .lines(&request, f.registry())
        .unwrap();
    assert_eq!(run(task, || true), Some(Err(LinesError::Model)));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn drawing_projection_uses_committed_geometry_while_a_draft_is_open() {
    let mut f = Fixture::new();
    let part = f.part(3.0).1;
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let before = ask(&cache, &f.view(), part, ViewParts::All).get().unwrap();
    assert_eq!(across(&before), [3.0, 4.0]);
    f.open_depth_draft(part, uuid::Uuid::from_u128(2), 7.0);
    let view = f.view();
    let draft = cache.shown(&view, part).unwrap();
    let (_, high) = draft.model().bodies[0].shape.bounding_box().unwrap();
    assert!((high[2] - 7.0).abs() < 1e-5);
    assert_eq!(
        cache.drawing_projection(&view, part, &ViewParts::All, Direction::Front.frame(), true),
        before
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_projection_budget_counts_overlapping_placements_before_dropping_duplicate_lines() {
    use model_cache::ProjectionBudget;

    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    for id in 1..=64 {
        f.place(assembly, id, part, 0.0);
    }
    let view = f.view();
    let cache = ModelCache::new(modules::kinds());
    let from = Direction::Front.frame();
    let draw = |data, budget: &mut ProjectionBudget| {
        cache.drawing_projection_bounded(&view, data, &ViewParts::All, from, true, budget)
    };
    let initial = ProjectionBudget {
        inputs: 1_000_000,
        looks: 16_000_000,
    };
    let mut part_left = initial;
    let single = draw(part, &mut part_left).unwrap();
    let one = initial.inputs - part_left.inputs;
    let mut small = ProjectionBudget {
        inputs: one * 64 - 1,
        ..initial
    };
    assert_eq!(draw(assembly, &mut small), Err(LinesError::CutOff));
    assert_eq!(small.looks, initial.looks, "the grid was never started");

    // Enough to project the vertices and examine the triangles, but
    // counting all their overlapping grid cells runs out partway through.
    let mut grid = ProjectionBudget {
        looks: one * 64,
        ..initial
    };
    assert_eq!(draw(assembly, &mut grid), Err(LinesError::CutOff));
    assert!(grid.looks < one * 64);

    let mut left = initial;
    let all = draw(assembly, &mut left).unwrap();
    assert_eq!(all.len(), single.len());
    assert_eq!(initial.inputs - left.inputs, 64 * one);
    let work = initial.looks - left.looks;
    assert!(work > 64 * (initial.looks - part_left.looks));
    let mut across_views = ProjectionBudget {
        looks: work,
        ..initial
    };
    assert_eq!(draw(assembly, &mut across_views), Ok(all));
    assert_eq!(across_views.looks, 0);
    let before = across_views.inputs;
    assert_eq!(draw(part, &mut across_views), Err(LinesError::CutOff));
    assert_eq!(
        across_views.inputs, before,
        "no input read for another view"
    );
    assert_eq!(
        cache.drawing_projection(&view, part, &ViewParts::All, from, true),
        Ok(single)
    );
}

#[test]
fn the_axes_of_holes_come_only_when_asked_for_and_alike_from_a_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(0.5, 0.5)],
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(0.4)
    };
    f.step(part, 5, ModelingOperation::Hole(hole));
    let view = f.view();
    let here = Arc::new(ModelCache::new(modules::kinds()));
    let (wire, cache) = remote();
    here.built_ready(&view, part).unwrap();
    cache.built_ready(&view, part).unwrap();
    let ask = |cache: &Arc<ModelCache>, axes| {
        let extras = Extras { axes, ..SMOOTH };
        let frame = Direction::Front.frame();
        match cache.view_lines(&view, part, ViewParts::All, frame, extras) {
            Some(Soon::Built(Ok(asked))) => asked,
            other => panic!("the model is built, not {other:?}"),
        }
    };
    let own = ask(&here, true).get().unwrap();
    let asked = ask(&cache, true);
    let (id, request) = take(&wire.drawn);
    let mut replica = Replica::new(modules::kinds());
    let task = replica.lines(&request, f.registry()).unwrap();
    let lines = run(task, || true).unwrap();
    cache.land_lines(id, &LinesTask::reply(Some(&lines)));
    assert_eq!(asked.get().as_ref(), Some(&own));

    let mut rest = own.unwrap().to_vec();
    let all = rest.len();
    rest.retain(|line| line.kind != LineKind::Axis);
    assert_eq!(all - rest.len(), 1);
    assert_eq!(ask(&here, false).get(), Some(Ok(Arc::new(rest))));
}

#[test]
fn a_section_cuts_open_what_it_is_not_to_leave_whole_here_and_from_a_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 5.0);
    f.place(assembly, 2, part, 9.0);
    let view = f.view();
    let here = Arc::new(ModelCache::new(modules::kinds()));
    here.built_ready(&view, assembly).unwrap();
    // The middle of the cubes, seen from the front.
    let cut = |whole: &[u128]| ViewParts::OnSheet {
        explosion: None,
        left_out: BTreeSet::new(),
        cut: Some(SheetCut {
            depth: -0.5,
            spacing: 0.1,
            whole: whole.iter().map(|id| uuid::Uuid::from_u128(*id)).collect(),
        }),
    };
    let own = |parts: &ViewParts| ask(&here, &view, assembly, parts.clone()).get().unwrap();
    // The way of the hatching of each solid, in degrees.
    let hatching = |lines: &Lines| -> Vec<Option<f64>> {
        let lines = lines.as_ref().unwrap();
        let turn = |solid| {
            let of = lines.iter().filter(move |line| line.from.solid == solid);
            let hatch = of.clone().find(|line| line.kind == LineKind::Hatch)?;
            let points = hatch.curve.points(0.1);
            let [from, to] = [points[0], *points.last()?];
            let turn = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
            Some(turn.rem_euclid(180.0).round())
        };
        (0..2).map(turn).collect()
    };
    assert_eq!(hatching(&own(&cut(&[]))), [Some(45.0), Some(135.0)]);
    assert_eq!(hatching(&own(&cut(&[1]))), [None, Some(135.0)]);

    let (wire, cache) = remote();
    cache.built_ready(&view, assembly).unwrap();
    let asked = ask(&cache, &view, assembly, cut(&[1]));
    let (id, request) = take(&wire.drawn);
    let mut replica = Replica::new(modules::kinds());
    let task = replica.lines(&request, f.registry()).unwrap();
    let lines = run(task, || true).unwrap();
    cache.land_lines(id, &LinesTask::reply(Some(&lines)));
    assert_eq!(asked.get(), Some(own(&cut(&[1]))));
}

#[test]
fn a_part_beside_those_of_a_sub_assembly_is_hatched_another_way() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let [inner, outer] = [f.assembly(), f.assembly()];
    f.place(inner, 1, part, 0.0);
    f.place(inner, 2, part, 1.0);
    // The two of the inner assembly, then a part right beside them.
    f.place(outer, 3, inner, 0.0);
    f.place(outer, 4, part, 2.0);
    let view = f.view();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    cache.built_ready(&view, outer).unwrap();
    let cut = ViewParts::OnSheet {
        explosion: None,
        left_out: BTreeSet::new(),
        cut: Some(SheetCut {
            depth: -0.5,
            spacing: 0.1,
            whole: BTreeSet::new(),
        }),
    };
    let lines = ask(&cache, &view, outer, cut).get().unwrap().unwrap();
    let ways: BTreeSet<i64> = (lines.iter())
        .filter(|line| line.kind == LineKind::Hatch)
        .map(|line| {
            let points = line.curve.points(0.1);
            let [from, to] = [points[0], points[points.len() - 1]];
            let turn = (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees();
            #[expect(clippy::cast_possible_truncation, reason = "whole degrees")]
            let turn = turn.rem_euclid(180.0).round() as i64;
            turn
        })
        .collect();
    assert_eq!(ways, [30, 45, 135].into());
}
