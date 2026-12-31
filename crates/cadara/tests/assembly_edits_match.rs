//! An edit of an Assembly made in its workspace and the same edit planned from a command write the
//! same changes, or differ in what the test names.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::JointChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::assembly_edit::Edit;
use modeling_module::ModelingModule;
use module::DataSection as _;
use project::{DataId, LogPayload, Project};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

fn data_id(id: &str) -> DataId {
    serde_json::from_value(json!(id)).expect("a data id")
}

/// The Assembly of `assembly-edit/hinge.bin`: a grounded base, an arm on a hinge from 0 to 90
/// degrees and a grounded stop.
fn hinge() -> WorkspaceHarness {
    let log = include_bytes!("data/assembly-edit/hinge.bin");
    let reg = modules::registry();
    let project = Project::from_bytes(log, &reg).expect("the fixture opens");
    let view = project.create_view(&reg).expect("modules are registered");
    let data = view
        .documents()
        .find(|d| d.name() == "ZHinge")
        .expect("the fixture holds the hinge")
        .primary();
    let folder = std::env::temp_dir().join(format!("cadara-edits-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temp folder is writable");
    std::fs::write(storage::layout::log_path(&folder), log).expect("the folder is writable");
    let harness = WorkspaceHarness::load(&folder, data);
    std::fs::remove_dir_all(&folder).expect("the folder is this test's");
    harness
}

/// An Assembly of one part with the parameter `knob_h`.
fn knob() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    WorkspaceHarness::load(
        std::path::Path::new(folder),
        data_id("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"),
    )
}

fn assembly(h: &WorkspaceHarness) -> Assembly {
    h.view()
        .open_data_by_id::<AssemblyModule>(h.data())
        .expect("an Assembly is on screen")
        .persistent
        .clone()
}

/// Whether the planner refuses `edit` on the project of `h`.
fn refused(h: &WorkspaceHarness, edit: Value) -> bool {
    try_plan(h, edit).is_err()
}

/// What the planner writes for `edit` on the project of `h`, without writing it.
fn planned(h: &WorkspaceHarness, edit: Value) -> Vec<AssemblyTransaction> {
    let shown = edit.to_string();
    try_plan(h, edit)
        .unwrap_or_else(|e| panic!("{shown}: {e:?}"))
        .writes
}

fn try_plan(
    h: &WorkspaceHarness,
    edit: Value,
) -> Result<design_tools::assembly_edit::Plan, design_tools::PlanError> {
    let edit: Edit = serde_json::from_value(edit).expect("the command reads");
    let document = h.view().owner_of(h.data()).expect("a document owns it");
    design_tools::assembly_edit::plan(
        h.project(),
        &modules::registry(),
        &model_cache::ModelCache::new(modules::kinds()),
        document.uuid(),
        &edit,
        Uuid::new_v4(),
    )
}

/// What the workspace writes for `messages` as one undo step: the changes of the Assembly and how
/// many other changes of data go with them.
fn made(h: &mut WorkspaceHarness, messages: &[&str]) -> (Vec<AssemblyTransaction>, usize) {
    let before = h.project().log_len();
    for message in messages {
        h.msg(message);
    }
    let mut changes = Vec::new();
    let mut others = 0;
    let mut steps = 0;
    for entry in &h.project().log()[before..] {
        let LogPayload::Changes(entry) = entry.payload() else {
            continue;
        };
        let found = (changes.len(), others);
        for change in entry {
            if let Some((_, change)) = change.transaction::<AssemblyModule>() {
                changes.push(change.clone());
            } else if change.transaction::<ModelingModule>().is_some() {
                others += 1;
            }
        }
        steps += usize::from((changes.len(), others) != found);
    }
    assert!(steps <= 1, "{messages:?} leaves {steps} undo steps");
    (changes, others)
}

/// `changes` with every id the Assembly `known` does not hold numbered in order of appearance.
fn comparable(changes: &[AssemblyTransaction], known: &Assembly) -> Vec<String> {
    let known = serde_json::to_string(known).expect("an Assembly serializes");
    let mut new = BTreeMap::new();
    let named = |id: &str| known.contains(id);
    let mut number = |text: String| {
        let mut out = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let id = rest.get(..36).filter(|t| Uuid::parse_str(t).is_ok());
            if let Some(id) = id.filter(|id| !named(id)) {
                let next = new.len();
                let at = *new.entry(id.to_owned()).or_insert(next);
                out.push_str(&format!("new {at}"));
                rest = &rest[36..];
            } else {
                let end = rest.chars().next().map_or(0, char::len_utf8);
                out.push_str(&rest[..end]);
                rest = &rest[end..];
            }
        }
        out
    };
    changes
        .iter()
        .map(|c| number(serde_json::to_string(c).expect("a change serializes")))
        .collect()
}

/// Fails unless `messages` and `edit` write the same on the project of `h`, and something.
fn same(h: &mut WorkspaceHarness, messages: &[&str], edit: Value) {
    let known = assembly(h);
    let by_command = planned(h, edit);
    let (by_hand, others) = made(h, messages);
    assert!(!by_hand.is_empty(), "{messages:?} writes nothing");
    assert_eq!(
        comparable(&by_hand, &known),
        comparable(&by_command, &known),
        "{messages:?}"
    );
    assert_eq!(others, 0, "{messages:?} changes no part");
}

/// Fails unless `messages` and `edit` lead to the same Assembly and write the same but for what the
/// workspace writes beyond the command, each a change `extra` names.
fn same_beyond(
    h: &mut WorkspaceHarness,
    messages: &[&str],
    edit: Value,
    extra: impl Fn(&AssemblyTransaction) -> bool,
) {
    let known = assembly(h);
    let by_command = planned(h, edit);
    let (by_hand, others) = made(h, messages);
    let mut commanded = known.clone();
    for change in &by_command {
        commanded.apply(change.clone());
    }
    assert_eq!(assembly(h), commanded, "{messages:?}");
    let shared: Vec<_> = by_hand.iter().filter(|c| !extra(c)).cloned().collect();
    assert!(shared.len() < by_hand.len(), "{messages:?} writes no more");
    assert_eq!(
        comparable(&shared, &known),
        comparable(&by_command, &known),
        "{messages:?}"
    );
    assert_eq!(others, 0, "{messages:?} changes no part");
}

/// A number typed in a dialog drops the formula it had, also when it had none. A command only sets
/// a number without one.
fn drops_a_formula(change: &AssemblyTransaction) -> bool {
    matches!(
        change,
        AssemblyTransaction::EditJoint {
            change: JointChange::SetExpression(_, None),
            ..
        } | AssemblyTransaction::EditInstance {
            change: InstanceChange::SetExpression(_, None),
            ..
        }
    )
}

/// A limit typed digit by digit can push the joint on the way, so the dialog puts the joint back
/// where it stood. A command gives the whole limit at once.
fn puts_the_joint_back(change: &AssemblyTransaction) -> bool {
    matches!(
        change,
        AssemblyTransaction::EditJoint {
            change: JointChange::SetAngle(_) | JointChange::SetOffset(_),
            ..
        }
    )
}

/// Applies the plan of `edit` to the project of `h`.
fn apply(h: &mut WorkspaceHarness, edit: Value) {
    for change in planned(h, edit) {
        h.change_assembly(change);
    }
}

fn instance(h: &WorkspaceHarness, at: usize) -> Uuid {
    assembly(h).instances()[at].id
}

fn joint(h: &WorkspaceHarness) -> Uuid {
    assembly(h).joints()[0].id
}

/// The index of the first free placement and of the last grounded one.
fn arm_and_stop(h: &WorkspaceHarness) -> (usize, usize) {
    let assembly = assembly(h);
    let instances = assembly.instances();
    (
        instances.iter().position(|i| !i.grounded).expect("an arm"),
        instances.iter().rposition(|i| i.grounded).expect("a stop"),
    )
}

#[test]
fn renaming() {
    let mut h = hinge();
    let id = instance(&h, 0);
    same(
        &mut h,
        &["partrename:0", "renametext:_Back_wall_", "renamecommit"],
        json!({"action":"rename_instance","instance":id,"name":" Back wall "}),
    );
    let id = joint(&h);
    same(
        &mut h,
        &["jointrename:0", "renametext:Door_hinge", "renamecommit"],
        json!({"action":"rename_joint","joint":id,"name":"Door hinge"}),
    );
}

#[test]
fn removing_takes_along_what_needs_the_item() {
    let mut h = hinge();
    let id = joint(&h);
    same(
        &mut h,
        &["deljoint:0"],
        json!({"action":"remove_joint","joint":id}),
    );

    for at in 0..assembly(&hinge()).instances().len() {
        let mut h = hinge();
        let id = instance(&h, at);
        same(
            &mut h,
            &[&format!("partdelete:{at}"), "confirmdelete"],
            json!({"action":"remove_instance","instance":id}),
        );
    }
}

#[test]
fn grounding() {
    let mut h = hinge();
    let (_, stop) = arm_and_stop(&h);
    let id = instance(&h, stop);
    for grounded in [false, true] {
        same(
            &mut h,
            &[&format!("ground:{stop}")],
            json!({"action":"ground","instance":id,"grounded":grounded}),
        );
    }
}

#[test]
fn moving_a_free_placement() {
    let mut h = hinge();
    let (_, stop) = arm_and_stop(&h);
    let id = instance(&h, stop);
    apply(
        &mut h,
        json!({"action":"ground","instance":id,"grounded":false}),
    );
    let [_, y, z] = assembly(&h).instances()[stop].placement.translation;
    same_beyond(
        &mut h,
        &[&format!("move:{stop}"), "value:x=35", "accept"],
        json!({"action":"move","instance":id,"translation_mm":[35.0, y, z]}),
        drops_a_formula,
    );
}

#[test]
fn joint_numbers_and_limits() {
    let mut h = hinge();
    let id = joint(&h);
    same_beyond(
        &mut h,
        &["editjoint:0", "value:Angle=45", "accept"],
        json!({"action":"drive_joint","joint":id,"field":"angle_deg","value":45.0}),
        drops_a_formula,
    );
    same_beyond(
        &mut h,
        &[
            "editjoint:0",
            "value:Maximum_angle=6",
            "value:Maximum_angle=60",
            "accept",
        ],
        json!({"action":"set_limit","joint":id,"field":"angle_deg","bound":"max","value":60.0}),
        puts_the_joint_back,
    );
    same(
        &mut h,
        &["editjoint:0", "jlimit:Maximum_angle", "accept"],
        json!({"action":"clear_limit","joint":id,"field":"angle_deg","bound":"max"}),
    );
}

#[test]
fn a_limit_below_the_joint_moves_it_the_same() {
    let mut h = hinge();
    let id = joint(&h);
    apply(
        &mut h,
        json!({"action":"drive_joint","joint":id,"field":"angle_deg","value":45.0}),
    );
    same_beyond(
        &mut h,
        &["editjoint:0", "value:Maximum_angle=30", "accept"],
        json!({"action":"set_limit","joint":id,"field":"angle_deg","bound":"max","value":30.0}),
        puts_the_joint_back,
    );
}

#[test]
fn what_a_joint_is() {
    let mut h = hinge();
    let id = joint(&h);
    same(
        &mut h,
        &["editjoint:0", "flip", "accept"],
        json!({"action":"flip_joint","joint":id}),
    );
    same(
        &mut h,
        &["editjoint:0", "jtype:cylindrical", "accept"],
        json!({"action":"change_joint_kind","joint":id,"kind":"cylindrical"}),
    );
    same(
        &mut h,
        &["editjoint:0", "jaxis:x", "accept"],
        json!({"action":"set_axis","joint":id,"axis":"x"}),
    );
}

#[test]
fn motion_links() {
    let mut h = hinge();
    let id = joint(&h);
    apply(
        &mut h,
        json!({"action":"change_joint_kind","joint":id,"kind":"cylindrical"}),
    );
    apply(
        &mut h,
        json!({"action":"create_link","reversed":false,"sides":[
            {"joint":id,"field":"angle_deg","per":360.0},
            {"joint":id,"field":"offset_mm","per":2.0}]}),
    );
    let link = assembly(&h).motion_links()[0].id;
    same(
        &mut h,
        &["linkrename:0", "renametext:Lead_screw", "renamecommit"],
        json!({"action":"rename_link","link":link,"name":"Lead screw"}),
    );
    same(
        &mut h,
        &["editlink:0", "reverse", "accept"],
        json!({"action":"reverse_link","link":link}),
    );
    same(
        &mut h,
        &["dellink:0"],
        json!({"action":"remove_link","link":link}),
    );
}

#[test]
fn exploded_views() {
    let mut h = hinge();
    let (arm, stop) = arm_and_stop(&h);
    let (arm, stop) = (instance(&h, arm), instance(&h, stop));
    apply(
        &mut h,
        json!({"action":"create_explosion","name":"Apart","instances":[arm],
            "translation_mm":[0.0, 0.0, 20.0]}),
    );
    let view = assembly(&h).explosions()[0].id;
    apply(
        &mut h,
        json!({"action":"add_step","explosion":view,"instances":[stop],
            "translation_mm":[0.0, 30.0, 0.0]}),
    );
    same(
        &mut h,
        &[
            "explosionrename:0",
            "renametext:Taken_apart",
            "renamecommit",
        ],
        json!({"action":"rename_explosion","explosion":view,"name":"Taken apart"}),
    );
    let trails = assembly(&h).explosions()[0].trails;
    same(
        &mut h,
        &["explode:0", "traillines", "accept"],
        json!({"action":"set_trails","explosion":view,"trails":!trails}),
    );
    let steps = assembly(&h).explosions()[0].steps.clone();
    same(
        &mut h,
        &["explode:0", "step:0", "value:Distance=25", "accept"],
        json!({"action":"edit_step","explosion":view,"step":steps[0].id,"instances":[arm],
            "translation_mm":[0.0, 0.0, 25.0]}),
    );
    same(
        &mut h,
        &["explode:0", "stepdelete:1", "accept"],
        json!({"action":"remove_step","explosion":view,"step":steps[1].id}),
    );
}

#[test]
fn inserting_a_part() {
    // The command names the place the dialog finds beside the others.
    let mut inserted = hinge();
    made(&mut inserted, &["insert", "insertsrc:0", "accept"]);
    let placed = assembly(&inserted);
    let placed = placed.instances().last().expect("a part was inserted");
    let mut h = hinge();
    let document = h.view().owner_of(placed.source).expect("a document");
    same(
        &mut h,
        &["insert", "insertsrc:0", "accept"],
        json!({"action":"insert","source_document":document.uuid(),
            "translation_mm":placed.placement.translation,
            "rotation_deg":placed.placement.rotation_deg}),
    );
}

fn knob_height(h: &WorkspaceHarness) -> Uuid {
    let source = assembly(h).instances()[0].source;
    h.view()
        .open_data_by_id::<ModelingModule>(source)
        .expect("a part is placed")
        .persistent
        .parameters()
        .iter()
        .find(|p| p.name == "knob_h")
        .expect("the part has the parameter")
        .id
}

#[test]
fn parameter_overrides() {
    let mut h = knob();
    let (id, parameter) = (instance(&h, 0), knob_height(&h));
    same(
        &mut h,
        &["partparams:0", "override:knob_h=14 mm", "accept"],
        json!({"action":"set_override","instance":id,"parameter":parameter,"expression":"14 mm"}),
    );
    same(
        &mut h,
        &["partparams:0", "override:knob_h=", "accept"],
        json!({"action":"reset_override","instance":id,"parameter":parameter}),
    );
}

#[test]
fn a_parameter_follows_its_part_by_one_rule() {
    use modeling_module::expression::{Expression, Parameter, Units};
    use modeling_module::persistent_data::ModelingTransaction;
    let mut h = knob();
    let (id, height) = (instance(&h, 0), knob_height(&h));
    let source = assembly(&h).instances()[0].source;
    let lid = Parameter::new("lid_h", "knob_h");
    h.change_elsewhere::<ModelingModule>(source, [ModelingTransaction::SetParameter(lid.clone())]);
    let set = |parameter: Uuid, text: &str| json!({"action":"set_override","instance":id,"parameter":parameter,"expression":text});
    let own = {
        let view = h.view();
        let part = view.open_data_by_id::<ModelingModule>(source).unwrap();
        let mut parameters = part.persistent.parameters().iter();
        let own = parameters.find(|p| p.id == height).unwrap();
        own.expression.text.clone()
    };

    // The formula of the part is no override, however it is set.
    apply(&mut h, set(height, "14 mm"));
    same(
        &mut h,
        &["partparams:0", &format!("override:knob_h={own}"), "accept"],
        set(height, &own),
    );
    assert!(assembly(&h).instances()[0].overrides.is_empty());

    // A reset that closes a circle leaves everything as it is.
    apply(&mut h, set(lid.id, "20 mm"));
    apply(&mut h, set(height, "lid_h"));
    let before = assembly(&h);
    let (by_hand, _) = made(
        &mut h,
        &["partparams:0", "overridereset:lid_h", "accept", "cancel"],
    );
    assert_eq!(by_hand, []);
    assert_eq!(assembly(&h), before);
    let reset =
        |parameter: Uuid| json!({"action":"reset_override","instance":id,"parameter":parameter});
    assert!(refused(&h, reset(lid.id)));

    // Once the other override is gone, the refused text of the field holds.
    let known = assembly(&h);
    let (by_hand, _) = made(
        &mut h,
        &[
            "partparams:0",
            "overridereset:lid_h",
            "overridereset:knob_h",
            "accept",
        ],
    );
    assert!(!by_hand.is_empty());
    assert!(assembly(&h).instances()[0].overrides.is_empty());
    assert!(!known.instances()[0].overrides.is_empty());

    // The override of a parameter the part lost goes with a reset.
    let gone = Uuid::new_v4();
    let left = [(gone, Expression::new("3 mm", Units::default()))];
    h.change_assembly(AssemblyTransaction::EditInstance {
        id,
        change: InstanceChange::SetOverrides(left.into_iter().collect()),
    });
    assert!(refused(&h, set(gone, "4 mm")));
    apply(&mut h, reset(gone));
    assert!(assembly(&h).instances()[0].overrides.is_empty());
}

#[test]
fn the_panel_names_the_part_a_command_only_the_placement() {
    let mut h = knob();
    let id = instance(&h, 0);
    assert_eq!(assembly(&h).parts().len(), 1, "the part is made in here");
    let by_command = planned(
        &h,
        json!({"action":"rename_instance","instance":id,"name":"Dial"}),
    );
    assert_eq!(
        by_command,
        [AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::Rename("Dial".to_owned())
        }]
    );
    let source = assembly(&h).instances()[0].source;
    let (by_hand, _) = made(&mut h, &["partrename:0", "renametext:Dial", "renamecommit"]);
    assert_eq!(
        by_hand,
        [AssemblyTransaction::RenameInlinePart {
            data: source,
            name: "Dial".to_owned()
        }]
    );
}
