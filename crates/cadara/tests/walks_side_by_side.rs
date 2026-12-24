//! The builds of a part that run side by side on one walk cache make what
//! each makes alone and share their steps, for parts of `data/baselines` that
//! hold every kind of geometry between them.

use modeling_module::inputs::{Halt, ProjectInputs, WalkedStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, Delete, ModelingTransaction, PersistentData, WalkCache, Walking,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::{Attachment, AttachmentId, ProjectView};
use std::cell::Cell;
use std::path::Path;
use std::sync::{mpsc, Arc};
use storage::files::{deserialize_project, unarchive_project};

fn open(name: &str) -> ProjectView {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/baselines")
        .join(format!("{name}.cadara"));
    let bytes = std::fs::read(file).expect("the baseline is readable");
    let archive = unarchive_project(&bytes).expect("the baseline unarchives");
    let reg = modules::registry();
    deserialize_project(&archive.project_file, &reg)
        .expect("the baseline loads")
        .create_view(&reg)
        .expect("the baseline replays")
}

/// The step of `pd` at `index` opened for editing, a changed radius typed into a Fillet.
fn editing(pd: &PersistentData, index: usize) -> SessionData {
    let mut item = pd.steps()[index].clone();
    if let ModelingOperation::Fillet(fillet) = &mut item.operation {
        fillet.radius *= 0.9;
    }
    SessionData {
        draft: Some(Draft {
            item,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        }),
        ..SessionData::default()
    }
}

/// The builds of a part the app may run at once while the draft of `session` is open.
const BUILDS: usize = 4;

/// Reads from `view`, counting the steps a walk applies.
struct Counted<'a> {
    view: &'a ProjectView,
    applied: Cell<usize>,
    /// Called with the number of steps applied before each one.
    before: &'a dyn Fn(usize),
    /// Called when the walk names the step it applies or waits for.
    named: &'a dyn Fn(),
}

impl ProjectInputs for Counted<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        ProjectInputs::attachment(self.view, id)
    }

    fn walking(&self, _step: WalkedStep) {
        (self.named)();
    }

    fn halted(&self, _step: WalkedStep) -> Option<Halt> {
        (self.before)(self.applied.get());
        self.applied.set(self.applied.get() + 1);
        None
    }
}

fn build(
    pd: &PersistentData,
    session: &SessionData,
    view: &Counted<'_>,
    kind: usize,
    walking: Option<&Walking<'_>>,
) -> BuiltModel {
    let shown = session.shown();
    match (kind, walking) {
        (0, Some(walking)) => pd.build_cached(view, walking),
        (0, None) => pd.build_with(view),
        (1, Some(walking)) => pd.build_shown_cached(shown, view, walking),
        (1, None) => pd.build_shown(shown, view),
        (2, walking) => pd.build_before_draft(
            shown.before_draft().expect("a draft is open"),
            view,
            walking,
        ),
        (_, walking) => pd.build_drafted(shown.draft.expect("a draft is open"), view, walking),
    }
}

/// What a build made: its messages, its bodies, the names of its subshapes and their sizes.
#[derive(Debug, PartialEq)]
struct Made {
    messages: Vec<String>,
    bodies: Vec<String>,
    names: Vec<String>,
}

fn made(model: &BuiltModel) -> Made {
    let shape = &model.shape;
    let subshapes = shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(shape.edges().map(|e| Shape::from_edge(&e)))
        .chain(shape.vertices().map(|v| Shape::from_vertex(&v)));
    let mut names: Vec<_> = subshapes
        .map(|sub| {
            model.names.live_of(&sub).map_or_else(
                || "unnamed".to_owned(),
                |(name, print)| format!("{name:?} {:.6}", print.size),
            )
        })
        .collect();
    names.sort();
    Made {
        messages: (model.errors.iter().map(ToString::to_string))
            .chain(model.warnings.iter().map(|w| w.message.clone()))
            .chain(model.notes.iter().map(|n| n.message.clone()))
            .collect(),
        bodies: (model.bodies.iter())
            .map(|body| format!("{:?} {:.5}", body.id, body.shape.volume()))
            .collect(),
        names,
    }
}

/// Checks every build of `pd` with its step at `index` open, on `cache` at once, against the same build alone.
/// With `hands` the first build waits before the last step they share until the others asked for the state after it.
fn check(pd: &PersistentData, view: &ProjectView, index: usize, cache: &WalkCache, hands: bool) {
    let session = editing(pd, index);
    let shared = pd.steps()[..index].iter().filter(|s| !s.suppressed).count();
    let run = |kind, walking: Option<Walking<'_>>, before: &dyn Fn(usize), named: &dyn Fn()| {
        let inputs = Counted {
            view,
            applied: Cell::new(0),
            before,
            named,
        };
        let model = build(pd, &session, &inputs, kind, walking.as_ref());
        model_mesh::rich_mesh::triangulate(&model);
        drop(walking);
        (made(&model), inputs.applied.get())
    };
    let run = &run;
    let alone: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..BUILDS)
            .map(|kind| scope.spawn(move || run(kind, None, &|_| (), &|| ())))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("the build ends"))
            .collect()
    });
    let together: Vec<_> = std::thread::scope(|scope| {
        let (asks, asked) = mpsc::channel();
        let (starts, threads): (Vec<_>, Vec<_>) = (1..BUILDS)
            .map(|kind| {
                let asks = asks.clone();
                let (start, started) = mpsc::channel();
                let thread = scope.spawn(move || {
                    // Goes on alone when the first build panicked.
                    let _ = started.recv();
                    let ask = || {
                        let _ = asks.send(());
                    };
                    run(kind, Some(cache.join()), &|_| (), &ask)
                });
                (start, thread)
            })
            .unzip();
        let start = || {
            for start in &starts {
                start.send(()).expect("the other builds wait to start");
            }
        };
        let walking = cache.join();
        if !hands {
            start();
        }
        let hand = |applied| {
            if hands && applied + 1 == shared {
                start();
                for _ in 1..BUILDS {
                    asked.recv().expect("the other builds ask");
                }
            }
        };
        let first = run(0, Some(walking), &hand, &|| ());
        let others = threads
            .into_iter()
            .map(|thread| thread.join().expect("the build ends"));
        std::iter::once(first).chain(others).collect()
    });
    for (kind, ((alone, steps), (together, applied))) in alone.iter().zip(&together).enumerate() {
        assert_eq!(together, alone, "step {index}, build {kind}");
        assert!(
            kind == 0 || applied + shared <= *steps,
            "step {index}, build {kind} applied {applied} of its {steps} steps, sharing {shared}"
        );
    }
}

/// Checks the first `steps` steps of each part of `baseline`, or of the one named `only`.
fn check_baseline(baseline: &str, only: Option<&str>, steps: usize) {
    let view = open(baseline);
    let mut checked = 0;
    for document in view.documents() {
        if only.is_some_and(|only| only != document.name()) {
            continue;
        }
        for data in document.data() {
            let Some(part) = view.open_data_by_id::<ModelingModule>(*data) else {
                continue;
            };
            let mut pd = part.persistent.clone();
            for step in part.persistent.steps().iter().skip(steps) {
                pd.apply(ModelingTransaction::Delete(Delete {
                    id: step.id,
                    name: step.name.clone(),
                }));
            }
            let last = pd.steps().len() - 1;
            // The first round starts on an empty cache, the second on the walks of the first.
            let cache = WalkCache::default();
            check(&pd, &view, last, &cache, true);
            check(&pd, &view, last / 2, &cache, false);
            checked += 1;
        }
    }
    assert!(checked > 0, "the baseline holds the part");
}

#[test]
fn coils_build_alike_side_by_side() {
    check_baseline("coil", None, 4);
}

#[test]
fn fillets_and_patterned_holes_build_alike_side_by_side() {
    check_baseline("example", None, usize::MAX);
}

#[test]
fn holes_build_alike_side_by_side() {
    check_baseline("holes", None, usize::MAX);
}

#[test]
fn sketch_fillets_build_alike_side_by_side() {
    check_baseline("sketch-fillets", None, usize::MAX);
}

#[test]
fn offset_curves_build_alike_side_by_side() {
    check_baseline("sketch-offset", None, usize::MAX);
}

#[test]
fn sweeps_along_chains_build_alike_side_by_side() {
    check_baseline("sweep-chain", None, usize::MAX);
}

#[test]
fn a_shelled_sweep_with_a_revolve_builds_alike_side_by_side() {
    check_baseline("tester-a", Some("Elbow"), usize::MAX);
}
