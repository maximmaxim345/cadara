//! What the review of a merge asks about placed parts: each parameter an instance sets for
//! itself, and where parts lie that joints hold (`docs/specs/branches.md` section 6).

#[path = "../../modules/tests/common/assemblies.rs"]
mod assemblies;
#[path = "../../modules/tests/common/peers.rs"]
mod peers;
#[path = "common/workshop.rs"]
mod workshop;

use assemblies::{joint, origin, JOINT, LEG, TOP};
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::joint::{Joint, JointChange, JointKind};
use assembly_module::tool::overrides::OverrideTool;
use assembly_module::AssemblyModule;
use merge_review::{review_left, Item, Review};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::{MovedNumbers, Placement};
use modeling_module::ModelingModule;
use peers::{sync, user, Peer, EXTRUDE, FILLET};
use project::format::{decode, encode};
use project::{BranchId, ModuleRegistry, Project};
use serde_json::{json, Value};
use uuid::Uuid;
use workshop::{built, field, Workshop};

/// The bracket on both branches with its extrude as deep as the parameter `depth` and its fillet
/// as large as `rounding`.
fn shop() -> Workshop {
    let mut shop = Workshop::new();
    for (name, value, step_id, input) in [
        ("depth", "10", EXTRUDE, Number::Depth),
        ("rounding", "1", FILLET, Number::Radius),
    ] {
        shop.part(ModelingTransaction::SetParameter(Parameter::new(
            name, value,
        )));
        shop.part(ModelingTransaction::SetExpression {
            step_id,
            input: Input::Number(input),
            expression: Some(Expression::new(name, Units::default())),
            settled: None,
        });
    }
    shop.bring_to_tall();
    shop
}

fn top_of(project: &Project, shop: &Workshop) -> Instance {
    let view = project.create_view(&shop.reg).unwrap();
    let table = view.open_data_by_id::<AssemblyModule>(shop.table).unwrap();
    table.persistent.instance(TOP).unwrap().clone()
}

/// The id of the parameter `name` of the bracket.
fn id_of(shop: &Workshop, name: &str) -> Uuid {
    let view = shop.view();
    let part = view.open_data_by_id::<ModelingModule>(shop.peer.part);
    let part = part.unwrap().persistent.clone();
    let mut all = part.parameters().iter();
    all.find(|parameter| parameter.name == name).unwrap().id
}

/// What Top sets of the bracket, sorted by name.
fn set_of(project: &Project, shop: &Workshop) -> Vec<(&'static str, String)> {
    let set = top_of(project, shop).overrides;
    let named = ["depth", "rounding"].into_iter().filter_map(|name| {
        let set = set.get(&id_of(shop, name))?;
        Some((name, set.text.clone()))
    });
    named.collect()
}

fn set(all: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    all.iter()
        .map(|(name, text)| (*name, (*text).to_string()))
        .collect()
}

/// Types `text` for the parameter `name` of Top as its dialog does, an empty one resets it.
fn type_in(shop: &mut Workshop, name: &str, text: &str) {
    let view = shop.view();
    let part = view.open_data_by_id::<ModelingModule>(shop.peer.part);
    let part = part.unwrap().persistent.clone();
    let top = top_of(&shop.peer.project, shop);
    let tool = OverrideTool::new(&part, &[], &top);
    let table = tool.typed(id_of(shop, name), text, Units::default());
    for edit in tool.set(table.unwrap()) {
        shop.assemble(edit);
    }
}

/// The whole table of Top, as versions before 24 of the module wrote it.
fn whole(shop: &Workshop, all: &[(&str, &str)]) -> AssemblyTransaction {
    let table = all.iter().map(|(name, text)| {
        let expression = Expression::new(*text, Units::default());
        (id_of(shop, name), expression)
    });
    AssemblyTransaction::EditInstance {
        id: TOP,
        change: InstanceChange::SetOverrides(table.collect::<ParameterOverrides>()),
    }
}

/// The label of `item` with its text and its inputs.
fn read(item: &Item) -> (&str, &str, Vec<&str>) {
    let field = field(item);
    let inputs = field.inputs.iter().map(|input| input.text.as_str());
    (&field.label, &item.text, inputs.collect())
}

fn reload(project: &Project, reg: &ModuleRegistry) -> Project {
    Project::from_bytes(&project.to_bytes(reg).unwrap(), reg).unwrap()
}

/// The merge with `choices` accepted, each the label of an item with the text of an input.
fn merged(shop: &Workshop, choices: &[(&str, &str)]) -> Project {
    let mut session = shop.session();
    for (label, text) in choices {
        let items = session.review().items();
        let item = items
            .map(field)
            .find(|field| field.label == *label)
            .unwrap();
        let input = item.inputs.iter().find(|input| input.text == *text);
        let (item, value) = (item.item.clone(), input.unwrap().value.clone());
        session.choose(&shop.reg, &item, Some(value)).unwrap();
    }
    let mut project = shop.peer.project.fork_replica(user(1));
    project.start_session();
    project.open_branch(BranchId::main());
    session.accept(&mut project, &shop.reg, shop.table).unwrap();
    project
}

/// What one branch does.
type Edits<'a> = &'a dyn Fn(&mut Workshop);

/// Runs `main` on Main and `tall` on Tall, then the other way round.
fn both_ways(
    start: impl Fn() -> Workshop,
    main: impl Fn(&mut Workshop),
    tall: impl Fn(&mut Workshop),
    check: impl Fn(&Workshop, bool),
) {
    for turned in [false, true] {
        let mut shop = start();
        let (main, tall): (Edits, Edits) = if turned {
            (&tall, &main)
        } else {
            (&main, &tall)
        };
        main(&mut shop);
        shop.on_tall(|shop| tall(shop));
        check(&shop, turned);
    }
}

#[test]
fn two_parameters_of_one_placed_part_set_on_two_branches_both_stay() {
    both_ways(
        shop,
        |shop| type_in(shop, "depth", "12"),
        |shop| type_in(shop, "rounding", "2"),
        |shop, turned| {
            assert_eq!(shop.review().items().count(), 0);
            let both = set(&[("depth", "12"), ("rounding", "2")]);
            let mut project = merged(shop, &[]);
            assert_eq!(set_of(&project, shop), both);
            assert_eq!(set_of(&reload(&project, &shop.reg), shop), both);
            project.undo();
            let own = if turned {
                [("rounding", "2")]
            } else {
                [("depth", "12")]
            };
            assert_eq!(set_of(&project, shop), set(&own));
            project.redo();
            assert_eq!(set_of(&project, shop), both);
        },
    );
}

#[test]
fn one_parameter_two_branches_set_apart_asks_with_its_name_and_unit() {
    both_ways(
        shop,
        |shop| {
            type_in(shop, "rounding", "2");
            type_in(shop, "depth", "12");
        },
        |shop| type_in(shop, "depth", "14"),
        |shop, turned| {
            let item = shop.only();
            let mut inputs = ["12 mm", "14 mm"];
            if turned {
                inputs.reverse();
            }
            let text = format!("Both branches changed this. The result uses {}.", inputs[1]);
            assert_eq!(read(&item), ("depth", text.as_str(), inputs.to_vec()));
            for (typed, input) in [("12", "12 mm"), ("14", "14 mm")] {
                let project = merged(shop, &[("depth", input)]);
                let kept = set(&[("depth", typed), ("rounding", "2")]);
                assert_eq!(set_of(&project, shop), kept);
                let loaded = reload(&project, &shop.reg);
                assert_eq!(set_of(&loaded, shop), kept);
                let left = review_left(&loaded, &shop.reg).unwrap();
                assert_eq!(left.items().count(), 0);
            }
        },
    );
}

#[test]
fn a_parameter_one_branch_resets_asks_only_where_the_other_sets_it_again() {
    let start = || {
        let mut shop = shop();
        type_in(&mut shop, "depth", "12");
        type_in(&mut shop, "rounding", "2");
        shop.bring_to_tall();
        shop
    };
    both_ways(
        start,
        |shop| type_in(shop, "depth", ""),
        |shop| type_in(shop, "rounding", "3"),
        |shop, _| {
            assert_eq!(shop.review().items().count(), 0);
            let kept = set(&[("rounding", "3")]);
            assert_eq!(set_of(&merged(shop, &[]), shop), kept);
        },
    );
    both_ways(
        start,
        |shop| type_in(shop, "depth", ""),
        |shop| type_in(shop, "depth", "14"),
        |shop, turned| {
            let mut inputs = vec!["10 mm, as in Bracket", "14 mm"];
            if turned {
                inputs.reverse();
            }
            let item = shop.only();
            assert_eq!((read(&item).0, read(&item).2), ("depth", inputs));
            let reset = merged(shop, &[("depth", "10 mm, as in Bracket")]);
            assert_eq!(set_of(&reset, shop), set(&[("rounding", "2")]));
            let kept = merged(shop, &[("depth", "14 mm")]);
            let both = set(&[("depth", "14"), ("rounding", "2")]);
            assert_eq!(set_of(&kept, shop), both);
        },
    );
}

#[test]
fn a_formula_for_a_parameter_shows_with_its_value() {
    let mut shop = shop();
    type_in(&mut shop, "depth", "rounding * 12");
    shop.on_tall(|shop| type_in(shop, "depth", "14"));
    let item = shop.only();
    assert_eq!(read(&item).2, ["rounding * 12 = 12 mm", "14 mm"]);
}

/// Two devices of one session, each with the project of `shop` on Main.
fn devices(shop: &Workshop) -> [Workshop; 2] {
    [1, 2].map(|n| Workshop {
        reg: modules::registry(),
        peer: shop.peer.fork(n),
        table: shop.table,
        tall: shop.tall,
    })
}

fn exchange([a, b]: &mut [Workshop; 2]) {
    let reg = modules::registry();
    let peers: &mut [&mut Peer] = &mut [&mut a.peer, &mut b.peer];
    sync(peers, &reg);
}

#[test]
fn parameters_two_devices_set_at_the_same_time_both_stay_until_one_undoes_its_own() {
    let mut both = devices(&shop());
    type_in(&mut both[0], "depth", "12");
    type_in(&mut both[1], "rounding", "2");
    exchange(&mut both);
    for device in &both {
        let left = review_left(&device.peer.project, &device.reg).unwrap();
        assert_eq!(left.items().count(), 0);
        let kept = set(&[("depth", "12"), ("rounding", "2")]);
        assert_eq!(set_of(&device.peer.project, device), kept);
    }
    let table = both[1].table;
    both[1].peer.project.undo_in(table);
    exchange(&mut both);
    for device in &both {
        assert_eq!(
            set_of(&device.peer.project, device),
            set(&[("depth", "12")])
        );
    }
}

/// Gives Top the whole table `all`, as an older version did.
fn old(shop: &mut Workshop, all: &[(&str, &str)]) {
    let table = whole(shop, all);
    shop.assemble(table);
}

/// The label of each item with its inputs, sorted.
fn asked(shop: &Workshop) -> Vec<(String, Vec<String>)> {
    let review = shop.review();
    let all = review.items().map(read);
    let all = all.map(|(label, _, inputs)| {
        let inputs = inputs.into_iter().map(str::to_string);
        (label.to_string(), inputs.collect())
    });
    let mut all: Vec<_> = all.collect();
    all.sort();
    all
}

fn question(label: &str, inputs: [&str; 2]) -> (String, Vec<String>) {
    (label.into(), inputs.map(str::to_string).into())
}

fn nothing_left(project: &Project, shop: &Workshop) {
    let left = review_left(project, &shop.reg).unwrap();
    assert_eq!(left.items().count(), 0);
}

#[test]
fn whole_tables_an_older_version_saved_ask_for_each_parameter_that_competes() {
    both_ways(
        shop,
        |shop| old(shop, &[("depth", "12"), ("rounding", "2")]),
        |shop| old(shop, &[("rounding", "3")]),
        |shop, turned| {
            // The later table holds both, and the other branch never had a depth.
            let (all, choices) = if turned {
                let all = vec![question("rounding", ["3 mm", "2 mm"])];
                (all, vec![("rounding", "3 mm")])
            } else {
                let all = vec![
                    question("depth", ["12 mm", "10 mm, as in Bracket"]),
                    question("rounding", ["2 mm", "3 mm"]),
                ];
                (all, vec![("depth", "12 mm"), ("rounding", "3 mm")])
            };
            assert_eq!(asked(shop), all);
            let loaded = reload(&merged(shop, &choices), &shop.reg);
            let kept = set(&[("depth", "12"), ("rounding", "3")]);
            assert_eq!(set_of(&loaded, shop), kept);
            nothing_left(&loaded, shop);
        },
    );
}

#[test]
fn a_parameter_set_after_a_whole_table_asks_once_and_keeps_its_choice() {
    both_ways(
        shop,
        |shop| {
            old(shop, &[("depth", "12"), ("rounding", "2")]);
            type_in(shop, "depth", "13");
        },
        |shop| type_in(shop, "depth", "14"),
        |shop, turned| {
            let mut inputs = ["13 mm", "14 mm"];
            if turned {
                inputs.reverse();
            }
            assert_eq!(asked(shop), [question("depth", inputs)]);
            for (input, depth) in [("13 mm", "13"), ("14 mm", "14")] {
                let project = merged(shop, &[("depth", input)]);
                let kept = set(&[("depth", depth), ("rounding", "2")]);
                assert_eq!(set_of(&project, shop), kept);
                nothing_left(&project, shop);
            }
        },
    );
}

#[test]
fn a_whole_table_that_drops_what_the_other_branch_set_loses_nothing_unasked() {
    both_ways(
        shop,
        |shop| type_in(shop, "depth", "12"),
        |shop| old(shop, &[("rounding", "2")]),
        |shop, turned| {
            let (all, choices) = if turned {
                (vec![], vec![])
            } else {
                let inputs = ["12 mm", "10 mm, as in Bracket"];
                (vec![question("depth", inputs)], vec![("depth", "12 mm")])
            };
            assert_eq!(asked(shop), all);
            let both = set(&[("depth", "12"), ("rounding", "2")]);
            assert_eq!(set_of(&merged(shop, &choices), shop), both);
        },
    );
}

/// `project` with its saved log as `write` leaves it.
fn rewritten(
    project: &Project,
    reg: &ModuleRegistry,
    write: impl FnOnce(&mut Vec<Value>),
) -> Project {
    let body = decode(&project.to_bytes(reg).unwrap()).unwrap();
    let mut body: Value = serde_json::from_slice(&body).unwrap();
    write(body["log"].as_array_mut().unwrap());
    Project::from_bytes(&encode(&serde_json::to_vec(&body).unwrap()), reg).unwrap()
}

/// A workshop where Top sets both parameters, all in entries of format version 1.
fn before_version_2() -> Workshop {
    let mut shop = shop();
    old(&mut shop, &[("depth", "12"), ("rounding", "2")]);
    let first = rewritten(&shop.peer.project, &shop.reg, |log| {
        for entry in log {
            entry.as_object_mut().unwrap().remove("seen");
        }
    });
    shop.peer.project = first.fork_replica(user(1));
    let project = &mut shop.peer.project;
    project.start_session();
    project.open_branch(BranchId::main());
    shop.tall = BranchId::new();
    project.create_branch(shop.tall, "High", &shop.reg).unwrap();
    project.open_branch(BranchId::main());
    shop
}

#[test]
fn what_a_project_set_before_format_version_2_stays_whatever_is_chosen() {
    both_ways(
        before_version_2,
        |shop| old(shop, &[("depth", "12"), ("rounding", "3")]),
        |shop| type_in(shop, "rounding", "4"),
        |shop, turned| {
            let mut inputs = ["3 mm", "4 mm"];
            if turned {
                inputs.reverse();
            }
            assert_eq!(asked(shop), [question("rounding", inputs)]);
            for (input, rounding) in [("3 mm", "3"), ("4 mm", "4")] {
                let project = merged(shop, &[("rounding", input)]);
                let kept = set(&[("depth", "12"), ("rounding", rounding)]);
                assert_eq!(set_of(&reload(&project, &shop.reg), shop), kept);
            }
        },
    );
    // One branch resets the depth, which the table of the other only carried along.
    both_ways(
        before_version_2,
        |shop| old(shop, &[("depth", "12"), ("rounding", "3")]),
        |shop| old(shop, &[("rounding", "2")]),
        |shop, turned| {
            let asks = asked(shop).iter().any(|(label, _)| label == "depth");
            // The reset holds where it came last, else the review asks about it.
            assert_eq!(asks, turned);
            let depth = set_of(&merged(shop, &[]), shop)
                .iter()
                .any(|(name, _)| *name == "depth");
            assert_eq!(depth, turned);
        },
    );
}

#[test]
fn a_choice_an_older_version_wrote_for_whole_tables_settles_each_parameter() {
    let mut shop = shop();
    let own = [("depth", "12"), ("rounding", "2")];
    old(&mut shop, &own);
    shop.on_tall(|shop| old(shop, &[("depth", "13"), ("rounding", "3")]));
    let project = merged(&shop, &[]);
    let open = project.review_items(&shop.reg, BranchId::main()).unwrap();
    assert_eq!(open.len(), 2);
    let settles = open[0].keys.clone();
    shop.peer.project = project;
    old(&mut shop, &own);
    let chosen = rewritten(&shop.peer.project, &shop.reg, |log| {
        let change = &mut log.last_mut().unwrap()["payload"]["Changes"][0];
        let made = change["Transaction"].clone();
        *change = json!({ "Resolve": {
            "kind": "field",
            "id": made["id"],
            "target": { "instance": TOP, "field": "overrides" },
            "settles": settles,
            "args": made["args"],
        } });
    });
    let left = chosen.review_items(&shop.reg, BranchId::main()).unwrap();
    assert_eq!(left, []);
    assert_eq!(set_of(&chosen, &shop), set(&own));
}

/// Top hinged on Leg, which is grounded, on both branches.
fn hinged() -> Workshop {
    let mut shop = shop();
    shop.assemble(AssemblyTransaction::AddJoint(Joint {
        kind: JointKind::Cylindrical,
        together: true,
        ..joint(origin(), origin())
    }));
    shop.bring_to_tall();
    shop
}

const fn on_joint(change: JointChange) -> AssemblyTransaction {
    AssemblyTransaction::EditJoint { id: JOINT, change }
}

const fn on(id: Uuid, change: InstanceChange) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance { id, change }
}

const fn at(z: f64, turn: f64) -> InstanceChange {
    InstanceChange::SetPlacement(Placement {
        translation: [0.0, 0.0, z],
        rotation_deg: [0.0, 0.0, turn],
    })
}

/// Turns the joint, with the place of Top that Accept stores with it.
fn turn(shop: &mut Workshop) {
    let edits = [
        on_joint(JointChange::SetAngle(30.0)),
        on(TOP, at(0.0, 30.0)),
    ];
    assemblies::assemble(&mut shop.peer, &shop.reg, shop.table, edits);
}

/// Shifts the joint, with the place of Top that Accept stores with it.
fn shift(shop: &mut Workshop) {
    let edits = [
        on_joint(JointChange::SetOffset([0.0, 0.0, 12.0])),
        on(TOP, at(12.0, 0.0)),
    ];
    assemblies::assemble(&mut shop.peer, &shop.reg, shop.table, edits);
}

fn dragged(id: Uuid, axis: usize, to: f64) -> AssemblyTransaction {
    let mut translation = [None; 3];
    translation[axis] = Some(to);
    let moved = MovedNumbers {
        translation,
        rotation_deg: None,
    };
    on(id, InstanceChange::MoveNumbers(moved))
}

#[test]
fn a_part_its_joint_holds_asks_nothing_about_its_place() {
    both_ways(hinged, turn, shift, |shop, _| {
        assert_eq!(shop.review().items().count(), 0);
        let project = merged(shop, &[]);
        let loaded = reload(&project, &shop.reg);
        for project in [&project, &loaded] {
            let left = review_left(project, &shop.reg).unwrap();
            assert_eq!(left.items().count(), 0);
        }
    });
}

#[test]
fn a_joint_two_branches_turn_apart_asks_for_its_angle_alone() {
    let mut shop = hinged();
    turn(&mut shop);
    shop.on_tall(|shop| {
        let edits = [
            on_joint(JointChange::SetAngle(45.0)),
            on(TOP, at(0.0, 45.0)),
        ];
        assemblies::assemble(&mut shop.peer, &shop.reg, shop.table, edits);
    });
    let item = shop.only();
    assert_eq!(field(&item).label, "Angle");
    assert_eq!(field(&item).item.target["joint"], json!(JOINT));
}

#[test]
fn a_place_somebody_set_by_hand_still_asks() {
    let free = |shop: &Workshop, _| {
        let item = shop.only();
        assert_eq!(read(&item).0, "X");
    };
    // No joint holds Top.
    let to = |x| move |shop: &mut Workshop| shop.assemble(dragged(TOP, 0, x));
    both_ways(shop, to(150.0), to(170.0), free);
    // Leg is grounded, whatever hangs on it.
    let to = |x| move |shop: &mut Workshop| shop.assemble(dragged(LEG, 0, x));
    both_ways(hinged, to(15.0), to(17.0), free);
    // The merge brings the end of the joint too.
    let apart = |shop: &mut Workshop| {
        shop.assemble(AssemblyTransaction::RemoveJoint(JOINT));
        shop.assemble(dragged(TOP, 2, 40.0));
    };
    both_ways(hinged, apart, shift, |shop, _| {
        let review = built(&mut shop.session(), &shop.reg);
        assert!(labels_of_fields(&review).contains(&"Z".to_string()));
    });
}

fn labels_of_fields(review: &Review) -> Vec<String> {
    let fields = review.items().filter_map(|item| match &item.about {
        merge_review::About::Field(field) => Some(field.label.clone()),
        _ => None,
    });
    fields.collect()
}

#[test]
fn of_two_jointed_parts_that_hang_on_nothing_one_keeps_its_place() {
    let start = || {
        let mut shop = hinged();
        shop.assemble(on(LEG, InstanceChange::SetGrounded(false)));
        shop.bring_to_tall();
        shop
    };
    // The build hangs Leg on Top, which stands where it was put.
    let to = |x| move |shop: &mut Workshop| shop.assemble(dragged(TOP, 0, x));
    both_ways(start, to(150.0), to(170.0), |shop, _| {
        assert_eq!(read(&shop.only()).0, "X");
    });
    let to = |x| move |shop: &mut Workshop| shop.assemble(dragged(LEG, 0, x));
    both_ways(start, to(15.0), to(17.0), |shop, _| {
        assert_eq!(shop.review().items().count(), 0);
    });
}

#[test]
fn a_place_a_joint_held_asks_again_once_a_later_change_takes_the_joint() {
    let mut shop = hinged();
    turn(&mut shop);
    shop.on_tall(shift);
    let project = merged(&shop, &[]);
    let reg = modules::registry();
    let items = |project: &Project| project.review_items(&reg, BranchId::main()).unwrap();
    assert_eq!(items(&project), []);
    shop.peer.project = project.fork_replica(user(1));
    shop.peer.project.start_session();
    shop.assemble(AssemblyTransaction::RemoveJoint(JOINT));
    assert!(!items(&shop.peer.project).is_empty());
}
