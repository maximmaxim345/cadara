//! What a build does once a step, a body or a parameter has another name.

use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, Rename, RenameBody, Reorder,
};
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::DataId;
use uuid::Uuid;

mod common;
use common::Fixture;

fn id(step: u128) -> Uuid {
    Uuid::from_u128(step)
}

/// A cube cut in two under an Extrude of its top, which warns of the half it leaves out by name.
fn halved(f: &mut Fixture) -> DataId {
    let part = f.part(0.).1;
    let view = f.view();
    let built = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let built = built.persistent.build();
    let faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let mut picks = faces.filter_map(|face| built.names.reference(&face, &built.shape));
    let top = picks.find(|pick| (pick.fingerprint.centroid[2] - 1.).abs() < 1e-9);
    f.step(
        part,
        90,
        ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            faces: vec![top.unwrap()],
            ..Extrude::default()
        }),
    );
    f.slot(part, [0.3, 0.5], 10);
    for step in [10, 11] {
        f.modeling(
            part,
            ModelingTransaction::Reorder(Reorder {
                id: id(step),
                before: Some(id(90)),
                folder: None,
            }),
        );
    }
    part
}

fn texts(built: &BuiltModel) -> Vec<String> {
    let errors = built.errors.iter().map(ToString::to_string);
    let warnings = built.warnings.iter().map(|warning| warning.message.clone());
    let notes = built.notes.iter().map(|note| note.message.clone());
    errors.chain(warnings).chain(notes).collect()
}

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

fn rename(step: u128, new_name: &str) -> ModelingTransaction {
    ModelingTransaction::Rename(Rename {
        id: id(step),
        new_name: new_name.into(),
    })
}

/// Calls body `number` of `built` `new_name`.
fn rename_body(built: &BuiltModel, number: u32, new_name: &str) -> ModelingTransaction {
    let body = built.bodies.iter().find(|body| body.number == number);
    ModelingTransaction::RenameBody(RenameBody {
        id: body.unwrap().id.clone(),
        new_name: new_name.into(),
    })
}

/// What `run` adds to the builds and walked steps of `window` and its shelves.
fn cost(window: &ModelCache, run: impl FnOnce()) -> [u64; 2] {
    let before = window.work();
    run();
    let after = window.work();
    [after.builds - before.builds, after.steps - before.steps]
}

#[test]
fn a_warning_names_a_body_as_it_is_called_now() {
    let mut f = Fixture::new();
    let part = halved(&mut f);
    let cache = cache();
    let built = cache.built(&f.view(), part).unwrap();
    let left_out = "and its piece on Part 2 is left out";
    assert!(texts(&built)[0].contains(left_out), "{:?}", texts(&built));
    f.modeling(part, rename_body(&built, 2, "Foot"));
    let now = texts(&cache.built(&f.view(), part).unwrap());
    assert!(
        now[0].contains("and its piece on Foot is left out"),
        "{now:?}"
    );
}

#[test]
fn an_error_names_a_suppressed_step_as_it_is_called_now() {
    let mut f = Fixture::new();
    let part = halved(&mut f);
    f.modeling(
        part,
        ModelingTransaction::Suppress {
            step_id: id(2),
            suppressed: true,
        },
    );
    let cache = cache();
    for name in ["Base", "Block"] {
        f.modeling(part, rename(2, name));
        let now = texts(&cache.built(&f.view(), part).unwrap());
        assert!(now.contains(&format!("{name} is suppressed.")), "{now:?}");
    }
}

#[test]
fn a_rename_no_message_holds_builds_nothing() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.);
    let cache = cache();
    let built = cache.built(&f.view(), part).unwrap();
    cache.built(&f.view(), assembly).unwrap();
    for change in [rename(2, "Base"), rename_body(&built, 1, "Foot")] {
        f.modeling(part, change.clone());
        let spent = cost(&cache, || {
            cache.built(&f.view(), part).unwrap();
            cache.built(&f.view(), assembly).unwrap();
        });
        assert_eq!(spent, [0, 0], "{change:?}");
    }
}

#[test]
fn a_parameter_rename_builds_without_walking_a_step() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    for change in [
        ModelingTransaction::SetParameter(Parameter::new("tall", "1 mm")),
        ModelingTransaction::SetExpression {
            step_id: id(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("tall", Units::default())),
            settled: None,
        },
    ] {
        f.modeling(part, change);
    }
    let cache = cache();
    cache.built(&f.view(), part).unwrap();
    f.modeling(
        part,
        ModelingTransaction::RenameParameter {
            from: "tall".into(),
            to: "height".into(),
        },
    );
    let spent = cost(&cache, || {
        cache.built(&f.view(), part).unwrap();
    });
    assert_eq!(spent, [1, 0]);
}

#[test]
fn a_guess_at_a_name_costs_the_same_right_or_wrong() {
    let mut f = Fixture::new();
    let part = halved(&mut f);
    let committed = f.view();
    let built = cache().built(&committed, part).unwrap();
    f.modeling(part, rename_body(&built, 2, "Secret"));
    let secret = f.view();
    f.modeling(part, rename_body(&built, 2, "Guess"));
    let wrong = f.view();
    let spent = [&secret, &wrong].map(|guess| {
        let window = cache();
        window.built(&committed, part).unwrap();
        window.built(&secret, part).unwrap();
        let mut call = cache();
        let shown_on = committed.branch().unwrap();
        call.build_on(&window.shelf(Some(&window.begun_of(&committed, shown_on))));
        cost(&window, || {
            call.built(guess, part).unwrap();
        })
    });
    assert_eq!(spent[0], spent[1]);
    assert!(spent[0][0] > 0, "{spent:?}");
}
