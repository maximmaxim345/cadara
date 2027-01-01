//! Nothing is built, walked or meshed twice, whoever asks for it. These count work and never time,
//! so they fail on every machine alike once two of the callers stop sharing their models.

use super::{common::Fixture, Call, Dispatch, Error, Open, Window};
use assembly_module::{
    assembly::{AssemblyTransaction, InlinePart, InstanceChange},
    AssemblyModule,
};
use desktop_mcp::policy::Role;
use model_cache::{ModelCache, Work};
use modeling_module::{
    expression::{Expression, Parameter, Units},
    number::{Input, Number},
    operation::{
        extrude::{ExtrudeChange, ExtrudeExtent, ExtrudeMode},
        pattern::{Axis, Pattern, PatternSource, WorldAxis},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{Create, Delete, ModelingTransaction},
    ModelingModule,
};
use module::{DataSection, Module};
use project::{BranchId, DataId, DocumentId, UserId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// How many steps [`Bench::new`] makes.
const STEPS: u64 = 5;

/// The extrude of the base.
const BASE: Uuid = Uuid::from_u128(20);

/// A window whose part has a base with a row of holes and another hole.
struct Bench {
    window: Window,
    document: DocumentId,
    part: DataId,
}

fn id(number: u128) -> Uuid {
    Uuid::from_u128(number)
}

fn work(builds: u64, steps: u64, meshes: u64) -> Work {
    Work {
        builds,
        steps,
        meshes,
        ahead: 0,
    }
}

/// `work` without what was walked ahead, which nothing it answers waits for.
const fn asked(work: Work) -> Work {
    Work { ahead: 0, ..work }
}

fn picture(document: DocumentId) -> Value {
    json!({"document":document,"view":"top","width_px":64,"height_px":64})
}

impl Bench {
    /// Shown in the window before the assistant is admitted, as in the app.
    fn new(role: Role) -> Self {
        let mut f = Fixture::new();
        let (document, part) = f.document::<ModelingModule>();
        f.bar(part, [0., 60.], 1, ExtrudeMode::Add);
        // The app numbers the part a step makes. One without a number depends on all later numbers.
        let view = f.view();
        let bar = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let operation = bar.persistent.steps()[1].operation.clone();
        let unnumbered = Delete {
            id: id(2),
            name: "Step 2".into(),
        };
        f.part_change(part, ModelingTransaction::Delete(unnumbered));
        let numbered = Create {
            id: BASE,
            before: None,
            name: "Base".into(),
            operation,
            part_number: Some(1),
            joins_touching: true,
            folder: None,
        };
        f.part_change(part, ModelingTransaction::Create(numbered));
        f.drill(part, &[(2.5, 0.5)], 4);
        f.step(
            part,
            5,
            ModelingOperation::Pattern(Pattern::Linear {
                source: PatternSource::Features(vec![id(4)]),
                direction: Axis::world(WorldAxis::X),
                count: 3,
                spacing: 5.,
                second: None,
            }),
        );
        f.drill(part, &[(40., 0.5)], 6);
        Self::of(&f, (document, part), role)
    }

    fn of(f: &Fixture, (document, part): (DocumentId, DataId), role: Role) -> Self {
        let mut bench = Self {
            window: Window::without_grant(f.project().fork_replica(UserId::new())),
            document,
            part,
        };
        bench.show();
        bench.window.admit(role);
        bench
    }

    /// Shows the part on the branch the window shows, as its tab does, and returns the volume.
    fn show(&self) -> f64 {
        let view = Arc::new(self.window.view());
        let shown = self.window.cache.shown(&view, self.part).unwrap();
        assert!(shown.model().errors.is_empty());
        shown.model().shape.volume()
    }

    /// Writes `edit` of what the window shows, as its user.
    fn commit<M: Module>(&mut self, edit: <M::PersistentData as DataSection>::Args) {
        let view = self.window.view();
        let data = view.open_data_by_id::<M>(self.part).unwrap();
        self.window.manual(&data, edit);
    }

    fn work(&self) -> Work {
        self.window.cache.work()
    }

    /// What `run` built beyond what was built before.
    fn cost(&mut self, run: impl FnOnce(&mut Self)) -> Work {
        let before = self.work();
        run(self);
        let after = self.work();
        Work {
            builds: after.builds - before.builds,
            steps: after.steps - before.steps,
            meshes: after.meshes - before.meshes,
            ahead: after.ahead - before.ahead,
        }
    }

    fn look(&mut self, tool: &str, mut args: Value) -> Value {
        args["grant"] = json!(self.window.auth.get(self.window.channel).unwrap().id);
        let reg = modules::registry();
        let w = &mut self.window;
        let call = Call::parse(tool, args).unwrap();
        let begun = w.auth.begin(w.channel, &w.project, &w.cache, &reg, call);
        let Dispatch::Run(job) = begun.unwrap() else {
            panic!("{tool} runs on a worker");
        };
        let cache = Arc::new(ModelCache::new(modules::kinds()));
        let done = job
            .spawn(cache, Default::default(), super::actual::execute)
            .unwrap()
            .recv()
            .unwrap();
        w.auth
            .finish(w.channel, &mut w.project, &w.cache, &reg, done, || true)
            .unwrap()
    }

    /// Has the assistant make another branch, which is its current one then.
    fn create_branch(&mut self, name: &str, from: Option<BranchId>) -> BranchId {
        let w = &mut self.window;
        let mut args = json!({"grant":w.auth.get(w.channel).unwrap().id,"name":name});
        if let Some(from) = from {
            args["from"] = json!(from);
        }
        let call = Call::parse("create_branch", args).unwrap();
        let open = Open {
            project: &mut w.project,
            cache: &w.cache,
            reg: &modules::registry(),
        };
        let made = w.auth.create_branch(w.channel, open, &call, || true);
        serde_json::from_value(made.unwrap()["branch"].clone()).unwrap()
    }

    /// A round boss on the bar at `x`, made with three operations and two steps.
    fn boss(&self, x: f64) -> Value {
        json!([
            {"op":"sketch_edit","document":self.document,"as":"outline","edit":{
                "action":"create","name":"Boss outline","plane":"xy"}},
            {"op":"sketch_edit","document":self.document,"edit":{
                "action":"round_profile","sketch":{"ref":"outline"},
                "x_mm":x,"y_mm":0.5,"radius_mm":0.3}},
            {"op":"part_edit","document":self.document,"as":"boss","edit":{
                "action":"extrude","name":"Boss","sketch":{"ref":"outline"},
                "mode":"add","depth_mm":4}}
        ])
    }

    /// Runs a batch that only changes the distances of extrudes.
    fn change(&mut self, operations: &Value, preview: bool) {
        let page = self.look("snapshot", json!({"document":self.document}));
        let request = Uuid::new_v4();
        self.look(
            "batch",
            json!({"operations":operations,"preview":preview,"request_id":request,
                "revision":page["revision"]}),
        );
    }

    fn write(&mut self, operations: &Value, preview: bool) {
        let document = self.document.uuid();
        self.window
            .batch(document, operations, preview, Uuid::new_v4())
            .unwrap();
    }
}

#[test]
fn what_the_window_built_no_call_builds_again() {
    let mut bench = Bench::new(Role::Main);
    assert_eq!(bench.work(), work(1, STEPS, 1));
    let document = bench.document;
    let looked = bench.cost(|b| {
        for section in ["steps", "geometry", "issues"] {
            b.look("inspect", json!({"document":document,"section":section}));
        }
        b.look("render", picture(document));
        b.show();
    });
    assert_eq!(asked(looked), Work::default());
}

#[test]
fn a_preview_its_write_and_the_window_build_only_the_new_steps_once() {
    let mut bench = Bench::new(Role::Main);
    let before = bench.show();
    let operations = bench.boss(20.);
    // The states after the first and the second operation, which nobody sees, and the last.
    let previewed = bench.cost(|b| b.write(&operations, true));
    assert_eq!(previewed.meshes, 1, "only the last state is triangulated");
    assert!(
        previewed.steps <= 3,
        "the leading steps are taken: {previewed:?}"
    );
    let written = bench.cost(|b| b.write(&operations, false));
    assert_eq!(written, Work::default(), "the preview built it all");
    let document = bench.document;
    let looked = bench.cost(|b| {
        assert!(b.show() > before);
        b.look("render", picture(document));
    });
    assert_eq!(looked, Work::default());
}

#[test]
fn a_later_edit_costs_its_own_step() {
    let mut bench = Bench::new(Role::Main);
    bench.show();
    bench.write(&bench.boss(20.), false);
    let second = bench.cost(|b| b.write(&b.boss(30.), false));
    assert!(second.steps <= 3 && second.meshes == 1, "{second:?}");
    assert_eq!(
        bench.cost(|b| {
            b.show();
        }),
        Work::default()
    );
}

#[test]
fn a_rename_builds_nothing_and_shows_at_once() {
    let mut bench = Bench::new(Role::Main);
    bench.show();
    let document = bench.document;
    let edit = |edit: Value| json!([{"op":"part_edit","document":document,"edit":edit}]);
    let renames = [
        edit(json!({"action":"rename","step":BASE,"name":"Plate"})),
        edit(json!({"action":"rename_body","body_step":BASE,"name":"Bracket"})),
    ];
    let renamed = bench.cost(|b| {
        for rename in &renames {
            b.write(rename, true);
            b.write(rename, false);
        }
        let steps = b.look("inspect", json!({"document":document,"section":"steps"}));
        assert!(steps.to_string().contains("Plate"), "{steps}");
        b.look("render", picture(document));
        b.show();
    });
    assert_eq!(asked(renamed), Work::default());
}

#[test]
fn the_window_takes_what_an_assistant_built_on_its_branch_whenever_it_goes_there() {
    let mut bench = Bench::new(Role::Own);
    let before = bench.show();
    bench.write(&bench.boss(20.), false);
    let channel = bench.window.channel;
    let theirs = bench.window.auth.get(channel).unwrap().target.branch;
    assert_ne!(theirs, BranchId::main());
    let first = bench.show();
    assert!((first - before).abs() < 1e-9, "another branch is shown");
    let opened = bench.cost(|b| {
        b.window.project.switch_branch(theirs);
        assert!(b.show() > before);
    });
    assert_eq!(opened, Work::default());

    // Neither does it matter whether the connection still stands.
    bench.window.project.switch_branch(BranchId::main());
    bench.write(&bench.boss(30.), false);
    bench.window.auth.stop(channel);
    let opened = bench.cost(|b| {
        b.window.project.switch_branch(theirs);
        assert!(b.show() > first);
    });
    assert_eq!(opened, Work::default());
}

/// Something two branches can hold alike: the design, how its user sets a value, and how an
/// assistant does, as a preview or for good.
struct Way {
    bench: Bench,
    theirs: Box<Theirs>,
    mine: Box<Mine>,
}

type Theirs = dyn Fn(&mut Bench, u32);
type Mine = dyn Fn(&mut Bench, u32, bool);

fn millimeters(value: u32) -> Expression {
    Expression::new(format!("{value} mm"), Units::default())
}

/// A part whose depth is the parameter `name`.
fn depends_on(name: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: id(2),
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(name, Units::default())),
        settled: None,
    }
}

fn the_depth_of_a_step() -> Way {
    Way {
        bench: Bench::new(Role::Own),
        theirs: Box::new(|bench, value| {
            let depth = f64::from(value);
            let extent = ExtrudeExtent::Blind { depth };
            let deeper = ModelingTransaction::Edit {
                step_id: BASE,
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
            };
            bench.commit::<ModelingModule>(deeper);
        }),
        mine: Box::new(|bench, value, preview| {
            let edit = json!([{"op":"change_extrude","document":bench.document,"step":BASE,
                "distance_mm":value}]);
            bench.change(&edit, preview);
        }),
    }
}

fn an_override() -> Way {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let depth = Parameter::new("depth", "1 mm");
    let parameter = depth.id;
    f.modeling(part, ModelingTransaction::SetParameter(depth));
    f.modeling(part, depends_on("depth"));
    let assembly = f.document::<AssemblyModule>();
    f.place(assembly.1, 10, part, 0.);
    Way {
        bench: Bench::of(&f, assembly, Role::Own),
        theirs: Box::new(move |bench, value| {
            let change = InstanceChange::SetOverrides([(parameter, millimeters(value))].into());
            bench
                .commit::<AssemblyModule>(AssemblyTransaction::EditInstance { id: id(10), change });
        }),
        mine: Box::new(move |bench, value, preview| {
            let edit = json!([{"op":"assembly_edit","document":bench.document,"edit":{
                "action":"set_override","instance":id(10),"parameter":parameter,
                "expression":format!("{value} mm")}}]);
            bench.write(&edit, preview);
        }),
    }
}

fn a_parameter_an_inline_part_reads() -> Way {
    let mut f = Fixture::new();
    let (document, assembly) = f.document::<AssemblyModule>();
    let data = f.inline_part(document);
    let name = "Leg".into();
    f.change(
        assembly,
        AssemblyTransaction::AddInlinePart(InlinePart { data, name }),
    );
    let gap = Parameter::new("gap", "10 mm");
    f.change(assembly, AssemblyTransaction::SetParameter(gap.clone()));
    f.part_change(data, depends_on("gap"));
    f.place(assembly, 10, data, 0.);
    let parameter = gap.id;
    Way {
        bench: Bench::of(&f, (document, assembly), Role::Own),
        theirs: Box::new(move |bench, value| {
            let mut gap = gap.clone();
            gap.expression = millimeters(value);
            bench.commit::<AssemblyModule>(AssemblyTransaction::SetParameter(gap));
        }),
        mine: Box::new(move |bench, value, preview| {
            let edit = json!([{"op":"assembly_edit","document":bench.document,"edit":{
                "action":"edit_parameter","parameter":parameter,
                "expression":format!("{value} mm")}}]);
            bench.write(&edit, preview);
        }),
    }
}

/// What each call costs an assistant with a branch of its own that sets 7 mm, while the user has
/// `theirs` on the main branch: to look at the design, to try the value, to write it and to read
/// it. Then what the first look costs the next assistant admitted to that branch, before and after
/// the user showed it. With `late`, the window sees the main branch only after the write.
fn costs(way: fn() -> Way, theirs: u32, late: bool) -> [Work; 6] {
    let mut way = way();
    let bench = &mut way.bench;
    (way.theirs)(bench, theirs);
    if !late {
        bench.show();
    }
    let look = |b: &mut Bench| {
        let document = b.document;
        b.look("inspect", json!({"document":document,"section":"geometry"}));
        b.look("render", picture(document));
    };
    let channel = bench.window.channel;
    let own = bench.window.auth.get(channel).unwrap().target.branch;
    let looked = bench.cost(look);
    let tried = bench.cost(|b| (way.mine)(b, 7, true));
    let written = bench.cost(|b| (way.mine)(b, 7, false));
    let read = bench.cost(look);
    bench.show();
    let mut next = |shown: bool| {
        let w = &mut bench.window;
        w.auth.stop(w.channel);
        w.project.switch_branch(own);
        if shown {
            bench.show();
        }
        bench.window.admit(Role::View);
        bench.window.project.switch_branch(BranchId::main());
        bench.cost(look)
    };
    [looked, tried, written, read, next(false), next(true)]
}

#[test]
fn a_guess_at_another_branch_costs_the_same_right_or_wrong() {
    let ways = [
        the_depth_of_a_step,
        an_override,
        a_parameter_an_inline_part_reads,
    ];
    for (index, way) in ways.into_iter().enumerate() {
        for late in [false, true] {
            let right = costs(way, 7, late);
            assert_eq!(right, costs(way, 8, late), "way {index}");
            let [looked, tried, written, read, ..] = right;
            assert_eq!(asked(looked), Work::default(), "the window built it");
            assert!(tried.steps > 0 && tried.meshes == 1, "{tried:?}");
            // An assembly places its parts again, which takes no step of them.
            assert_eq!((written.steps, written.meshes), (0, 0), "its own preview");
            assert_eq!(read, Work::default());
        }
    }
}

/// What an assistant whose first branch holds a depth of `other` mm pays on a second one, made
/// `from` the first or from the shared design: to look, to try 7 mm, to write it and to read it.
/// With `shown`, the window showed the first branch before.
fn costs_beside(other: u32, from_first: bool, shown: bool) -> [Work; 4] {
    let mut way = the_depth_of_a_step();
    let bench = &mut way.bench;
    let first = bench.window.auth.get(bench.window.channel).unwrap();
    let first = first.target.branch;
    (way.mine)(bench, other, false);
    if shown {
        bench.window.project.switch_branch(first);
        bench.show();
        bench.window.project.switch_branch(BranchId::main());
    }
    let second = bench.create_branch("Idea", from_first.then_some(first));
    assert_ne!(second, first);
    let look = |b: &mut Bench| {
        let document = b.document;
        b.look("inspect", json!({"document":document,"section":"geometry"}));
        b.look("render", picture(document));
    };
    [
        bench.cost(look),
        bench.cost(|b| (way.mine)(b, 7, true)),
        bench.cost(|b| (way.mine)(b, 7, false)),
        bench.cost(look),
    ]
}

#[test]
fn what_one_branch_of_an_approval_holds_costs_the_others_the_same() {
    for shown in [false, true] {
        let right = costs_beside(7, false, shown);
        assert_eq!(right, costs_beside(8, false, shown));
        let [looked, tried, written, read] = right;
        assert_eq!(
            asked(looked),
            Work::default(),
            "the window built the shared design"
        );
        assert!(tried.steps > 0 && tried.meshes == 1, "{tried:?}");
        assert_eq!([written, read], [Work::default(); 2], "its own preview");
    }
}

#[test]
fn a_branch_from_an_own_one_starts_with_what_the_assistant_built_there() {
    let costs = costs_beside(8, true, false);
    let [looked, tried, ..] = costs;
    assert_eq!(looked, Work::default());
    assert!(tried.steps < STEPS && tried.meshes == 1, "{tried:?}");
    let shown = costs_beside(8, true, true);
    assert_eq!(
        shown, costs,
        "whether the window showed that one says nothing"
    );
}

/// How an assistant can ask about the shared branch without a new approval: it tries or writes its
/// `guesses` on its first branch, the owner sets `theirs` on the shared one, and then it makes an
/// idea and edits there.
#[derive(Clone, Copy, Debug)]
struct Question {
    guesses: &'static [u32],
    written: bool,
    /// Whether the owner looks at the first branch of the assistant too.
    shown: bool,
    from_first: bool,
}

/// What the idea costs: to look and to try the values 30 mm and 31 mm.
fn answer(way: fn() -> Way, theirs: u32, question: Question) -> [Work; 3] {
    let mut way = way();
    let bench = &mut way.bench;
    let first = bench.window.auth.get(bench.window.channel).unwrap();
    let first = first.target.branch;
    for guess in question.guesses {
        (way.mine)(bench, *guess, !question.written);
    }
    (way.theirs)(bench, theirs);
    bench.show();
    if question.shown {
        bench.window.project.switch_branch(first);
        bench.show();
        bench.window.project.switch_branch(BranchId::main());
        bench.show();
    }
    bench.create_branch("Idea", question.from_first.then_some(first));
    let document = bench.document;
    [
        bench.cost(|b| {
            b.look("inspect", json!({"document":document,"section":"geometry"}));
        }),
        bench.cost(|b| (way.mine)(b, 30, true)),
        bench.cost(|b| (way.mine)(b, 31, true)),
    ]
}

/// Checks that the answers to a right and to a wrong guess at 7 mm are the same.
fn no_idea_tells(way: fn() -> Way) {
    for from_first in [false, true] {
        for (guesses, written, shown) in [
            (&[7][..], false, false),
            (&[7], true, true),
            (&[5, 6, 7, 9], false, true),
        ] {
            let question = Question {
                guesses,
                written,
                shown,
                from_first,
            };
            let right = answer(way, 7, question);
            assert_eq!(right, answer(way, 8, question), "{question:?}");
            assert_eq!(asked(right[0]), Work::default(), "{question:?}");
        }
    }
}

#[test]
fn an_idea_tells_nothing_of_the_depth_the_owner_set_since() {
    no_idea_tells(the_depth_of_a_step);
}

#[test]
fn an_idea_tells_nothing_of_the_override_the_owner_set_since() {
    no_idea_tells(an_override);
}

#[test]
fn an_idea_tells_nothing_of_the_parameter_the_owner_set_since() {
    no_idea_tells(a_parameter_an_inline_part_reads);
}

#[test]
fn no_idea_tells_whether_the_owner_did_anything() {
    let mut way = the_depth_of_a_step();
    let bench = &mut way.bench;
    let document = bench.document;
    let mut told = Vec::new();
    for (idea, depth) in [None, Some(9), None, Some(1), None].into_iter().enumerate() {
        if let Some(depth) = depth {
            (way.theirs)(bench, depth);
            bench.show();
        }
        bench.create_branch(&format!("Idea {idea}"), None);
        let looked = bench.cost(|b| {
            b.look("inspect", json!({"document":document,"section":"geometry"}));
        });
        let boss = bench.boss(20.);
        told.push([looked, bench.cost(|b| b.write(&boss, true))]);
    }
    let [looked, tried] = told[0];
    assert_eq!(looked.ahead, STEPS, "the first look has the part walked");
    told[0][0] = asked(looked);
    assert_eq!(told[0][0], Work::default());
    assert!(tried.steps <= 3, "it goes on from the shared design");
    assert_eq!(told, [told[0]; 5]);
}

/// What a second idea from the shared design costs once `since` happened, given the first
/// idea: to look, to try 7 mm, to write it and to read it.
fn costs_of_a_later_idea(since: impl FnOnce(&mut Way, BranchId)) -> [Work; 4] {
    let mut way = the_depth_of_a_step();
    let first = way.bench.create_branch("First", None);
    since(&mut way, first);
    way.bench.create_branch("Second", None);
    let bench = &mut way.bench;
    let look = |b: &mut Bench| {
        let document = b.document;
        b.look("inspect", json!({"document":document,"section":"geometry"}));
        b.look("render", picture(document));
    };
    [
        bench.cost(look),
        bench.cost(|b| (way.mine)(b, 7, true)),
        bench.cost(|b| (way.mine)(b, 7, false)),
        bench.cost(look),
    ]
}

#[test]
fn a_later_idea_costs_the_same_whatever_was_built_since_the_approval() {
    let first = costs_of_a_later_idea(|_, _| ());
    let [looked, tried, written, read] = first;
    assert_eq!([asked(looked), written, read], [Work::default(); 3]);
    assert!(
        tried.steps < STEPS && tried.meshes == 1,
        "it goes on from the shared design: {tried:?}"
    );
    for value in [7, 8] {
        // The owner changes the shared branch.
        let changed = costs_of_a_later_idea(|way, _| {
            (way.theirs)(&mut way.bench, value);
            way.bench.show();
        });
        assert_eq!(changed, first, "{value} mm on the shared branch");
        // The assistant holds it on another idea, which the owner looks at or not.
        for shown in [false, true] {
            let beside = costs_of_a_later_idea(|way, idea| {
                (way.mine)(&mut way.bench, value, false);
                if shown {
                    way.bench.window.project.switch_branch(idea);
                    way.bench.show();
                    way.bench.window.project.switch_branch(BranchId::main());
                }
            });
            // The assistant had the part walked ahead when it looked there.
            assert_eq!(
                beside,
                first.map(asked),
                "{value} mm on an idea, shown: {shown}"
            );
        }
    }
}

#[test]
fn what_ideas_begin_with_goes_with_the_approval() {
    let held = |role: Role| {
        let mut bench = Bench::new(role);
        let view = Arc::new(bench.window.view());
        let model = Arc::downgrade(bench.window.cache.shown(&view, bench.part).unwrap().model());
        let during = model.strong_count();
        bench.window.auth.stop(bench.window.channel);
        [during, model.strong_count()]
    };
    let [kept, left] = held(Role::Own);
    let [plain, after] = held(Role::View);
    assert_eq!((kept, left), (plain + 1, after));
}

#[test]
fn the_ids_of_a_preview_tell_nothing_of_other_branches() {
    let mut way = the_depth_of_a_step();
    let operations = way.bench.boss(20.);
    let preview = |bench: &mut Bench| {
        let document = bench.document.uuid();
        let answer = bench
            .window
            .batch(document, &operations, true, Uuid::new_v4())
            .unwrap();
        answer["result"]["aliases"].clone()
    };
    let first = preview(&mut way.bench);
    assert!(first["boss"]["id"].is_string());
    assert_eq!(preview(&mut way.bench), first);
    (way.theirs)(&mut way.bench, 3);
    assert_eq!(preview(&mut way.bench), first);
    // Once it is written, the same edit makes other steps.
    way.bench.write(&operations, false);
    assert_ne!(preview(&mut way.bench), first);
}

#[test]
fn a_cancelled_job_leaves_the_window_its_model() {
    let mut bench = Bench::new(Role::Main);
    let operations = bench.boss(20.);
    let page = bench
        .window
        .call("snapshot", json!({"document":bench.document}))
        .unwrap();
    let w = &mut bench.window;
    let grant = w.auth.get(w.channel).unwrap().id;
    let call = Call::parse(
        "batch",
        json!({"grant":grant,"operations":operations,"request_id":Uuid::new_v4(),
            "preview":true,"revision":page["revision"]}),
    )
    .unwrap();
    let reg = modules::registry();
    let begun = w.auth.begin(w.channel, &w.project, &w.cache, &reg, call);
    let Ok(Dispatch::Run(job)) = begun else {
        panic!("the batch runs on a worker");
    };
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let worker = job
        .spawn(cache, Default::default(), |_, _, _, _| Err(Error::Failed))
        .unwrap();
    // Both start on the same state of the same part, and the job goes while the window builds.
    let view = Arc::new(w.view());
    let shown = std::thread::scope(|scope| {
        let window = scope.spawn(|| w.cache.shown(&view, bench.part));
        drop(worker);
        window.join().unwrap()
    });
    let model = shown.unwrap();
    assert!(model.model().errors.is_empty(), "no step is left out");
    assert!(!w.cache.is_partial(&view, bench.part));
    workspace_kit::background::finish();
    // What the job left on the shelf holds no step it was stopped on either.
    let channel = bench.window.channel;
    bench.write(&operations, false);
    assert!(bench.show() > 0.);
    bench.window.auth.stop(channel);
}

/// When the next connection is approved.
#[derive(Clone, Copy, Debug)]
enum Next {
    AfterTheFirst,
    BesideIt,
    AfterARestart,
}

/// The assistant tries 7 mm on its branch, or writes it. The owner sets `theirs` on the main
/// branch and sees it or not, goes back to a branch Side with 3 mm and approves a connection there,
/// which may not read the main one. What that one pays: to look, to try 30 mm and to try it on an
/// idea.
fn costs_on_side(
    way: fn() -> Way,
    theirs: u32,
    written: bool,
    next: Next,
    seen: bool,
) -> [Work; 3] {
    let mut way = way();
    let bench = &mut way.bench;
    let side = BranchId::new();
    let reg = modules::registry();
    let project = &mut bench.window.project;
    project.create_branch(side, "Side", &reg).unwrap();
    project.switch_branch(side);
    (way.theirs)(bench, 3);
    bench.show();
    (way.mine)(bench, 7, !written);
    bench.window.project.switch_branch(BranchId::main());
    (way.theirs)(bench, theirs);
    if matches!(next, Next::AfterARestart) {
        bench.window.auth.stop(bench.window.channel);
        bench.window.cache = Arc::new(ModelCache::new(modules::kinds()));
        bench.window.project.switch_branch(side);
        bench.show();
        bench.window.project.switch_branch(BranchId::main());
    }
    if seen {
        bench.show();
    }
    bench.window.project.switch_branch(side);
    bench.show();
    if matches!(next, Next::AfterTheFirst) {
        bench.window.auth.stop(bench.window.channel);
    }
    bench.window.admit(Role::Own);
    let document = bench.document;
    [
        bench.cost(|b| {
            b.look("inspect", json!({"document":document,"section":"geometry"}));
        }),
        bench.cost(|b| (way.mine)(b, 30, true)),
        {
            bench.create_branch("Idea", None);
            bench.cost(|b| (way.mine)(b, 30, true))
        },
    ]
}

/// Checks that an approval on another branch costs the same after a right and a wrong guess.
fn no_approval_tells(way: fn() -> Way) {
    for next in [Next::AfterTheFirst, Next::BesideIt, Next::AfterARestart] {
        for (written, seen) in [(false, false), (false, true), (true, false), (true, true)] {
            let [right, wrong] =
                [7, 8].map(|theirs| costs_on_side(way, theirs, written, next, seen));
            assert_eq!(right, wrong, "{next:?}, written {written}, seen {seen}");
        }
    }
}

#[test]
fn an_approval_on_another_branch_tells_nothing_of_a_depth() {
    no_approval_tells(the_depth_of_a_step);
}

#[test]
fn an_approval_on_another_branch_tells_nothing_of_an_override() {
    no_approval_tells(an_override);
}

#[test]
fn an_approval_on_another_branch_tells_nothing_of_a_parameter() {
    no_approval_tells(a_parameter_an_inline_part_reads);
}

#[test]
fn an_approval_on_another_branch_tells_nothing_of_two_parts_at_once() {
    let costs = |theirs: [u32; 2]| {
        let mut f = Fixture::new();
        let parts = [0, 1].map(|n| {
            let (document, part) = f.document::<ModelingModule>();
            f.bar(part, [0., 60.], 100 + 10 * n, ExtrudeMode::Add);
            f.drill(part, &[(2.5, 0.5)], 105 + 10 * n);
            (document, part)
        });
        let mut bench = Bench::of(&f, parts[0], Role::Own);
        let view = bench.window.view();
        let steps = parts.map(|(_, part)| {
            let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
            part.persistent.steps()[1].id
        });
        let set = |bench: &mut Bench, i: usize, depth: u32| {
            bench.part = parts[i].1;
            bench.commit::<ModelingModule>(ModelingTransaction::Edit {
                step_id: steps[i],
                change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                    depth: f64::from(depth),
                })),
            });
            bench.show();
        };
        let attempt = |bench: &mut Bench, i: usize, depth: u32| {
            bench.document = parts[i].0;
            let edit = json!([{"op":"change_extrude","document":parts[i].0,"step":steps[i],
                "distance_mm":depth}]);
            bench.change(&edit, true);
        };
        let side = BranchId::new();
        let reg = modules::registry();
        let project = &mut bench.window.project;
        project.create_branch(side, "Side", &reg).unwrap();
        project.switch_branch(side);
        for i in [0, 1] {
            set(&mut bench, i, 3);
        }
        for i in [0, 1] {
            attempt(&mut bench, i, 7);
        }
        bench.window.project.switch_branch(BranchId::main());
        for i in [0, 1] {
            set(&mut bench, i, theirs[i]);
        }
        bench.window.project.switch_branch(side);
        for (_, part) in parts {
            bench.part = part;
            bench.show();
        }
        bench.window.auth.stop(bench.window.channel);
        bench.window.admit(Role::Own);
        [0, 1].map(|i| bench.cost(|b| attempt(b, i, 30)))
    };
    let right = costs([7, 7]);
    assert!(right.iter().all(|cost| cost.ahead > 0), "{right:?}");
    for theirs in [[7, 8], [8, 7], [8, 8]] {
        assert_eq!(costs(theirs), right, "{theirs:?}");
    }
}

#[test]
fn only_an_approval_that_may_edit_has_a_part_walked_ahead_and_once() {
    for (role, steps) in [(Role::View, 0), (Role::Main, STEPS), (Role::Own, STEPS)] {
        let mut bench = Bench::new(role);
        let document = bench.document;
        let look = |b: &mut Bench| {
            b.look("inspect", json!({"document":document,"section":"geometry"}));
        };
        let first = bench.cost(look);
        assert_eq!((asked(first), first.ahead), (Work::default(), steps));
        assert_eq!(bench.cost(look), Work::default());
        if role == Role::Own {
            bench.create_branch("Idea", None);
            assert_eq!(bench.cost(look), Work::default());
        }
        if role != Role::View {
            let tried = bench.cost(|b| b.write(&b.boss(20.), true));
            assert!(tried.steps <= 3 && tried.ahead == 0, "{tried:?}");
        }
    }
}
