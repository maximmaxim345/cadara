//! What the caches on a shelf and the window's cache take from each other, and what not.

use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::AssemblyModule;
use model_cache::{Begun, ModelCache, Shelf, Trials, Work};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, RenameBody};
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{DataId, ProjectView};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{walked, Fixture};

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

/// What `window` built of `view`, as the branch of it showed it, for a caller who may edit.
fn begun(window: &ModelCache, view: &Arc<ProjectView>) -> Begun {
    window.begun_for_edits(Arc::clone(view), view.branch().unwrap())
}

/// A shelf that begins with [`begun`].
fn begin(window: &ModelCache, view: &Arc<ProjectView>) -> Arc<Shelf> {
    window.shelf(Some(&begun(window, view)))
}

/// `work` without what was walked ahead.
const fn asked(work: Work) -> Work {
    Work { ahead: 0, ..work }
}

/// A cache of one call on `shelf`.
fn call(shelf: &Arc<Shelf>) -> ModelCache {
    let mut cache = cache();
    cache.build_on(shelf);
    cache
}

/// What `run` adds to the work of `window` and its shelves.
fn cost(window: &ModelCache, run: impl FnOnce()) -> Work {
    let before = window.work();
    run();
    let after = window.work();
    Work {
        builds: after.builds - before.builds,
        steps: after.steps - before.steps,
        meshes: after.meshes - before.meshes,
        ahead: after.ahead - before.ahead,
    }
}

/// Checks an edit of the part `data` on a cache of `shelf` as the tools do, then builds it.
fn attempt(shelf: &Arc<Shelf>, view: &Arc<ProjectView>, data: DataId) {
    let own = call(shelf);
    if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
        own.trying(data, || {
            let trials = Trials::current();
            let _ = part.persistent.build_cached(&NoProject, &trials.walk());
        });
    }
    let _ = own.built(view, data);
}

#[test]
fn a_shelf_begins_with_what_the_window_built() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.);
    let view = f.view();
    let window = cache();
    window.built(&view, assembly).unwrap();
    let shelf = begin(&window, &view);
    let read = cost(&window, || {
        call(&shelf).built(&view, assembly).unwrap();
        // The parts an assembly places come along with it.
        call(&shelf).built(&view, part).unwrap();
    });
    assert_eq!(asked(read), Work::default());
    f.bar(part, [3., 5.], 5, ExtrudeMode::Add);
    let edited = f.view();
    let edit = cost(&window, || {
        call(&shelf).built(&edited, part).unwrap();
    });
    assert_eq!((edit.builds, edit.steps), (1, 2));
}

#[test]
fn a_shelf_gets_nothing_the_window_builds_later() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    let window = cache();
    let shelf = begin(&window, &view);
    window.built(&view, part).unwrap();
    let read = cost(&window, || {
        call(&shelf).built(&view, part).unwrap();
    });
    assert_eq!((read.builds, read.steps, read.ahead), (1, 0, 2));
}

#[test]
fn shelves_that_begin_alike_get_the_same_whatever_the_window_built_since() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let view = f.view();
    f.bar(part, [3., 5.], 5, ExtrudeMode::Add);
    let edited = f.view();
    let mut window = cache();
    window.built(&view, part).unwrap();
    let begun = begun(&window, &view);
    let costs = |window: &ModelCache| {
        let shelf = window.shelf(Some(&begun));
        [&view, &edited].map(|view| {
            cost(window, || {
                call(&shelf).built(view, part).unwrap();
            })
        })
    };
    let first = costs(&window);
    let [read, edit] = first;
    assert_eq!((asked(read), edit.steps), (Work::default(), 2));
    window.built(&edited, part).unwrap();
    // The walk ahead is there already.
    assert_eq!(costs(&window), first.map(asked));
    // One that leaves out a step since then cannot go on from a state that has it.
    window.inherit_halts(&HashMap::from([(
        walked(&f, part, 4),
        model_cache::Halt::Crashed,
    )]));
    assert_ne!(asked(costs(&window)[0]), Work::default());
}

#[test]
fn a_shelf_after_another_begins_with_what_was_built_there_and_nothing_else() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let edited = f.view();
    f.bar(part, [3., 5.], 5, ExtrudeMode::Add);
    let again = f.view();
    let mut window = cache();
    window.built(&view, part).unwrap();
    let first = begin(&window, &view);
    let costs = |window: &ModelCache, state: &Arc<ProjectView>| {
        let shelf = window.shelf_after(&first, state);
        [state, &again].map(|view| {
            cost(window, || {
                call(&shelf).built(view, part).unwrap();
            })
        })
    };
    // Nothing of what the window has beyond it, but its steps are taken.
    window.built(&edited, part).unwrap();
    let [read, edit] = costs(&window, &edited);
    assert_eq!((read.builds, read.steps), (1, 2));
    assert_eq!((edit.builds, edit.steps), (1, 2));
    call(&first).built(&edited, part).unwrap();
    let own = costs(&window, &edited);
    assert_eq!((asked(own[0]), own[1].steps), (Work::default(), 2));
    window.built(&again, part).unwrap();
    assert_eq!(costs(&window, &edited), own);
    window.inherit_halts(&HashMap::from([(
        walked(&f, part, 4),
        model_cache::Halt::Crashed,
    )]));
    assert_ne!(asked(costs(&window, &edited)[0]), Work::default());
}

#[test]
fn a_build_goes_with_the_last_that_begins_with_it() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    let window = cache();
    let model = Arc::downgrade(&window.built(&view, part).unwrap());
    let begun = begun(&window, &view);
    drop(window);
    assert!(model.strong_count() > 0);
    drop(begun);
    assert_eq!(model.strong_count(), 0);
}

#[test]
fn a_shelf_gets_a_build_of_another_branch_only_once_its_own_shows_it() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let main = f.fork();
    let window = cache();
    window.built(&f.view(), part).unwrap();
    f.switch(main);
    let view = f.view();
    let read = || {
        let shelf = begin(&window, &view);
        cost(&window, || drop(call(&shelf).built(&view, part)))
    };
    let first = read();
    assert_eq!((first.builds, first.steps, first.ahead), (1, 0, 2));
    window.built(&view, part).unwrap();
    assert_eq!(asked(read()), Work::default());
}

/// Makes one of two changes, which differ only in a value.
type Change = Box<dyn Fn(&mut Fixture, bool)>;

/// Something two branches can hold alike: what the window shows, and the change that makes it alike.
type Way = fn() -> (Fixture, DataId, Change);

fn blind(name: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: Uuid::from_u128(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(name, Units::default())),
        settled: None,
    }
}

fn a_step() -> (Fixture, DataId, Change) {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let change = move |f: &mut Fixture, first: bool| {
        let end = if first { 3. } else { 4. };
        f.bar(part, [0., end], 3, ExtrudeMode::Add);
    };
    (f, part, Box::new(change))
}

fn an_override() -> (Fixture, DataId, Change) {
    let mut f = Fixture::new();
    let leg = f.part(0.).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(leg, blind("depth"));
    let table = f.assembly();
    f.place(table, 1, leg, 0.);
    let change =
        move |f: &mut Fixture, first: bool| set_depth(f, table, &depth, 7 + u32::from(first));
    (f, table, Box::new(change))
}

/// Sets the parameter `depth` of the first part `table` places to `value` millimeters.
fn set_depth(f: &mut Fixture, table: DataId, depth: &Parameter, value: u32) {
    let value = Expression::new(format!("{value} mm"), Units::default());
    let change = AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(1),
        change: InstanceChange::SetOverrides([(depth.id, value)].into()),
    };
    f.change(table, change);
}

fn a_parameter_around_an_inline_part() -> (Fixture, DataId, Change) {
    let mut f = Fixture::new();
    let (document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(document);
    let inline = InlinePart {
        data: leg,
        name: "Leg".into(),
    };
    f.change(table, AssemblyTransaction::AddInlinePart(inline));
    let gap = Parameter::new("gap", "10 mm");
    f.change(table, AssemblyTransaction::SetParameter(gap.clone()));
    f.part_change(leg, blind("gap"));
    let change = move |f: &mut Fixture, first: bool| {
        let mut gap = gap.clone();
        let value = if first { "20 mm" } else { "21 mm" };
        gap.expression = Expression::new(value, Units::default());
        f.change(table, AssemblyTransaction::SetParameter(gap));
    };
    (f, leg, Box::new(change))
}

/// Rounds the edge of `model` with its middle at `at`.
fn fillet(model: &modeling_module::persistent_data::BuiltModel, at: [f64; 3]) -> ModelingOperation {
    let mut edges = model.shape.edges().map(|edge| Shape::from_edge(&edge));
    let edge = edges.find(|edge| {
        let c = edge.as_edge().unwrap().centroid().unwrap();
        (c.x() - at[0]).hypot(c.y() - at[1]).hypot(c.z() - at[2]) < 1e-6
    });
    let edge = model.names.reference(&edge.unwrap(), &model.shape).unwrap();
    ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(vec![edge])))
}

/// A cube with a rounded edge and three steps after it, and what rounds that edge again or another one.
fn rounded() -> (Fixture, DataId, [ModelingOperation; 2]) {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let sharp = cache().built(&f.view(), part).unwrap();
    let picks = [[0.5, 0., 1.], [0.5, 1., 1.]].map(|at| fillet(&sharp, at));
    f.step(part, 3, picks[0].clone());
    for i in 2..5_u32 {
        let x = f64::from(i);
        f.bar(part, [x, x + 1.], u128::from(i) * 2, ExtrudeMode::Add);
    }
    (f, part, picks)
}

fn a_later_pick() -> (Fixture, DataId, Change) {
    let (f, part, picks) = rounded();
    let change = move |f: &mut Fixture, first: bool| {
        f.step(part, 50, picks[usize::from(first)].clone());
    };
    (f, part, Box::new(change))
}

fn a_part_number() -> (Fixture, DataId, Change) {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    f.bar(part, [1., 2.], 3, ExtrudeMode::Add);
    let change = move |f: &mut Fixture, first: bool| {
        let view = f.view();
        let of = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let copy = Create {
            id: Uuid::from_u128(50),
            before: None,
            name: "New".into(),
            operation: of.persistent.steps()[1].operation.clone(),
            part_number: Some(7 + u32::from(first)),
            joins_touching: true,
            folder: None,
        };
        f.part_change(part, ModelingTransaction::Create(copy));
    };
    (f, part, Box::new(change))
}

fn a_part_name() -> (Fixture, DataId, Change) {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let id = cache().built(&f.view(), part).unwrap().bodies[0].id.clone();
    let change = move |f: &mut Fixture, first: bool| {
        let new_name = if first { "Lid" } else { "Box" }.into();
        let name = RenameBody {
            id: id.clone(),
            new_name,
        };
        f.part_change(part, ModelingTransaction::RenameBody(name));
        f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    };
    (f, part, Box::new(change))
}

/// What a caller on a shelf pays while the window shows the state of another branch that made the
/// change `theirs`: to read its own state, to try the change `mine` and to read it once it is
/// written. Then what the first try costs on a new shelf after the window went back to the other
/// branch, and after it showed the caller's. With `late`, the window sees the other branch only
/// after the change was tried, so it can take the model from there.
fn paid(way: Way, theirs: bool, mine: bool, late: bool) -> [Work; 5] {
    let (mut f, shown, change) = way();
    let window = cache();
    let committed = f.view();
    let show = |view: &Arc<ProjectView>| drop(window.built(view, shown));
    show(&committed);
    let main = f.fork();
    change(&mut f, theirs);
    let other = f.view();
    if !late {
        show(&other);
    }
    f.switch(main);
    change(&mut f, mine);
    let guess = f.view();
    let try_on = |shelf| cost(&window, || attempt(shelf, &guess, shown));
    let shelf = begin(&window, &committed);
    [
        cost(&window, || drop(call(&shelf).built(&committed, shown))),
        try_on(&shelf),
        cost(&window, || drop(call(&shelf).built(&guess, shown))),
        {
            show(&other);
            try_on(&begin(&window, &guess))
        },
        {
            show(&guess);
            try_on(&begin(&window, &guess))
        },
    ]
}

#[test]
fn what_a_call_pays_tells_nothing_about_another_branch() {
    let ways: [(&str, Way); 6] = [
        ("a step", a_step),
        ("an override", an_override),
        (
            "a parameter around an inline part",
            a_parameter_around_an_inline_part,
        ),
        ("a later pick", a_later_pick),
        ("a part number", a_part_number),
        ("a part name", a_part_name),
    ];
    for (name, way) in ways {
        for (mine, late) in [(false, false), (true, false), (false, true), (true, true)] {
            let [right, wrong] = [mine, !mine].map(|theirs| paid(way, theirs, mine, late));
            assert_eq!(right, wrong, "{name}");
            assert_eq!(asked(right[0]), Work::default(), "{name}");
            assert!(right[1].builds > 0 && right[3].builds > 0, "{name}");
        }
    }
}

#[test]
fn what_a_call_pays_tells_nothing_about_an_open_draft() {
    let paid = |theirs: usize, mine: usize| {
        let (mut f, part, picks) = rounded();
        let window = cache();
        let committed = f.view();
        window.built(&committed, part).unwrap();
        let of = committed.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut item = of.persistent.steps()[2].clone();
        item.id = Uuid::from_u128(50);
        item.operation = picks[theirs].clone();
        let draft = Draft {
            item,
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        };
        f.session::<ModelingModule>(part, SessionChange::OpenDraft(draft));
        let _ = window.shown(&f.view(), part);
        let shelf = begin(&window, &committed);
        let read = cost(&window, || drop(call(&shelf).built(&committed, part)));
        f.step(part, 51, picks[mine].clone());
        let trial = cost(&window, || attempt(&shelf, &f.view(), part));
        [read, trial]
    };
    for mine in [0, 1] {
        assert_eq!(paid(0, mine), paid(1, mine));
    }
}

#[test]
fn a_shelf_begins_without_overrides_the_state_does_not_place() {
    let mut f = Fixture::new();
    let leg = f.part(0.).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(leg, blind("depth"));
    let table = f.assembly();
    f.place(table, 1, leg, 0.);
    let window = cache();
    // The window still holds both, shown on the same branch.
    for value in [7, 5] {
        set_depth(&mut f, table, &depth, value);
        window.built(&f.view(), table).unwrap();
    }
    let committed = f.view();
    let [right, wrong] = [7, 8].map(|guess| {
        set_depth(&mut f, table, &depth, guess);
        let shelf = begin(&window, &committed);
        cost(&window, || {
            call(&shelf).built(&f.view(), table).unwrap();
        })
    });
    assert_eq!(right, wrong);
    assert!(right.steps > 0, "{right:?}");
}

#[test]
fn a_shelf_lets_go_of_overrides_nothing_places() {
    let mut f = Fixture::new();
    let leg = f.part(0.).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(leg, blind("depth"));
    let table = f.assembly();
    f.place(table, 1, leg, 0.);
    let window = cache();
    let shelf = begin(&window, &f.view());
    let mut built = Vec::new();
    for value in 0..40 {
        set_depth(&mut f, table, &depth, value + 2);
        let view = f.view();
        let own = call(&shelf);
        own.retain(&view);
        let model = own.built(&view, table).unwrap();
        built.push(Arc::downgrade(&model.occurrences[0].source));
    }
    let alive = || built.iter().filter(|m| m.strong_count() > 0).count();
    // The window keeps as many earlier states.
    assert!(alive() <= 10, "{}", alive());
    window.retire(&shelf);
    assert_eq!(alive(), 1);
}

#[test]
fn two_shelves_take_nothing_from_each_other() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    let window = cache();
    let [first, second] = [(); 2].map(|()| window.shelf(None));
    let builds = cost(&window, || {
        call(&first).built(&view, part).unwrap();
        call(&first).built(&view, part).unwrap();
        call(&second).built(&view, part).unwrap();
    });
    assert_eq!((builds.builds, builds.steps), (2, 4));
}

#[test]
fn the_window_takes_from_every_shelf_in_use() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    let window = cache();
    let first = window.shelf(None);
    call(&first).built(&view, part).unwrap();
    let _others = [(); 11].map(|()| window.shelf(None));
    let taken = cost(&window, || {
        window.built(&view, part).unwrap();
    });
    assert_eq!(taken, Work::default());
}

#[test]
fn the_window_takes_from_a_shelf_also_after_it_retired() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let view = f.view();
    let window = cache();
    let shelf = window.shelf(None);
    call(&shelf).built(&view, part).unwrap();
    window.retire(&shelf);
    let taken = cost(&window, || {
        window.built(&view, part).unwrap();
    });
    assert_eq!(taken, Work::default());
}

#[test]
fn the_window_forgets_all_but_the_shelves_retired_last() {
    let mut f = Fixture::new();
    let window = cache();
    let parts = [0., 5., 10., 15., 20.].map(|x| f.part(x).1);
    let view = f.view();
    let shelves = parts.map(|_| window.shelf(None));
    for (shelf, part) in shelves.iter().zip(parts) {
        call(shelf).built(&view, part).unwrap();
    }
    // Made last, retired first.
    for shelf in shelves.iter().rev() {
        window.retire(shelf);
    }
    let built = parts.map(|part| {
        cost(&window, || {
            window.built(&view, part).unwrap();
        })
        .builds
    });
    assert_eq!(built, [0, 0, 0, 1, 1]);
}

#[test]
fn a_build_that_leaves_out_a_step_is_not_shared() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let view = f.view();
    let window = cache();
    let shelf = window.shelf(None);
    let mut stopped = cache();
    stopped.inherit_halts(&HashMap::from([(
        walked(&f, part, 4),
        model_cache::Halt::Stopped,
    )]));
    stopped.build_on(&shelf);
    let partial = stopped.built(&view, part).unwrap();
    let whole = window.built(&view, part).unwrap();
    assert!(whole.shape.volume() > partial.shape.volume() + 0.1);
}

#[test]
fn a_step_stopped_in_the_window_is_built_on_a_shelf_and_stays_out_of_the_window() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let view = f.view();
    let mut window = cache();
    let begun = begun(&window, &view);
    let before = window.shelf(Some(&begun));
    window.inherit_halts(&HashMap::from([(
        walked(&f, part, 4),
        model_cache::Halt::Stopped,
    )]));
    assert!(window.shared_halts().is_empty());
    let whole = call(&before).built(&view, part).unwrap();
    assert!(whole.errors.is_empty());
    // One made after the stop begins with the same.
    let after = window.shelf_after(&before, &view);
    let read = cost(&window, || {
        call(&after).built(&view, part).unwrap();
    });
    assert_eq!(read, Work::default());
    let partial = window.built(&view, part).unwrap();
    assert!(whole.shape.volume() > partial.shape.volume() + 0.1);
}

#[test]
fn a_state_between_two_changes_gets_no_mesh() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let before = f.view();
    f.bar(part, [0., 3.], 3, ExtrudeMode::Add);
    let after = f.view();
    let cache = cache();
    let between = cost(&cache, || {
        let _guard = cache.between();
        cache.built(&before, part).unwrap();
    });
    assert_eq!((between.steps, between.meshes), (2, 0));
    // The end goes on from there, and the state before gets a mesh once somebody shows it.
    let end = cost(&cache, || {
        cache.built(&after, part).unwrap();
    });
    assert_eq!((end.steps, end.meshes), (2, 1));
}
