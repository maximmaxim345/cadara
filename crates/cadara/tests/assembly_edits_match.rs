//! An edit of an Assembly made in its workspace and the same edit planned from a command write the
//! same changes, or differ in what the test names.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::joint::JointChange;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use design_tools::commands::assembly_edit::Edit;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::Input;
use modeling_module::operation::sketch::{DistanceAxis, SketchChange, SketchConstraint};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use module::DataSection as _;
use project::{DataId, LogPayload, Project};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use common::machine::{APART, DOOR, HINGE, LEG, LINK, SEAT, STEPS};
use common::Fixture;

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
    opened(log, data)
}

fn opened(log: &[u8], data: DataId) -> WorkspaceHarness {
    let folder = std::env::temp_dir().join(format!("cadara-edits-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temp folder is writable");
    std::fs::write(storage::layout::log_path(&folder), log).expect("the folder is writable");
    let harness = WorkspaceHarness::load(&folder, data);
    std::fs::remove_dir_all(&folder).expect("the folder is this test's");
    harness
}

/// The Assembly of [`Fixture::machine`], and the part modeled in it.
fn machine() -> (WorkspaceHarness, DataId) {
    let mut f = Fixture::new();
    let machine = f.machine();
    let log = (f.project().to_bytes(f.registry())).expect("the fixture serializes");
    (opened(&log, machine.data), machine.leg)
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
    let (changes, others) = written(h, messages);
    (changes, others.len())
}

/// What the workspace writes for `messages`: the changes of the Assembly and those of parts.
fn written(
    h: &mut WorkspaceHarness,
    messages: &[&str],
) -> (Vec<AssemblyTransaction>, Vec<(DataId, ModelingTransaction)>) {
    let before = h.project().log_len();
    for message in messages {
        h.msg(message);
    }
    let mut changes = Vec::new();
    let mut others = Vec::new();
    let mut steps = 0;
    for entry in &h.project().log()[before..] {
        let LogPayload::Changes(entry) = entry.payload() else {
            continue;
        };
        let found = changes.len() + others.len();
        for change in entry {
            if let Some((_, change)) = change.transaction::<AssemblyModule>() {
                changes.push(change.clone());
            } else if let Some((part, change)) = change.transaction::<ModelingModule>() {
                others.push((part, change.clone()));
            }
        }
        steps += usize::from(changes.len() + others.len() != found);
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
fn taking_a_typed_limit_off_again_keeps_where_it_held_the_joint() {
    let mut h = hinge();
    let id = joint(&h);
    apply(
        &mut h,
        json!({"action":"drive_joint","joint":id,"field":"angle_deg","value":45.0}),
    );
    for msg in [
        "editjoint:0",
        "value:Maximum_angle=30",
        "jlimit:Maximum_angle",
        "accept",
    ] {
        h.msg(msg);
    }
    let assembly = assembly(&h);
    let stored = assembly.joint(id).expect("the hinge stays");
    assert_eq!(stored.limits.angle.max, None);
    assert!((stored.angle_deg - 30.0).abs() < 1e-9);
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

/// Fails unless `messages` and `edit` write the same into the Assembly of `h` and into the parts
/// made in it, `parts` of the latter.
fn same_with_parts(h: &mut WorkspaceHarness, messages: &[&str], edit: Value, parts: usize) {
    let known = assembly(h);
    let shown = edit.to_string();
    let plan = try_plan(h, edit).unwrap_or_else(|e| panic!("{shown}: {e:?}"));
    let (by_hand, others) = written(h, messages);
    assert!(!by_hand.is_empty(), "{messages:?} writes nothing");
    assert_eq!(
        comparable(&by_hand, &known),
        comparable(&plan.writes, &known),
        "{messages:?}"
    );
    assert_eq!(others, plan.parts, "{messages:?}");
    assert_eq!(others.len(), parts, "{messages:?}");
}

#[test]
fn parameters_of_the_assembly_and_what_reads_them() {
    let mut h = knob();
    let (id, height) = (instance(&h, 0), knob_height(&h));
    let source = assembly(&h).instances()[0].source;
    same_with_parts(
        &mut h,
        &["addparam:tall=14 mm"],
        json!({"action":"add_parameter","name":"tall","expression":"14 mm"}),
        0,
    );
    let stored = assembly(&h);
    let tall = stored.parameters().iter().find(|p| p.name == "tall");
    let tall = tall.expect("it was added").id;
    // Another parameter, the part, an override and a number of the placement read it.
    apply(
        &mut h,
        json!({"action":"add_parameter","name":"twice","expression":"tall * 2"}),
    );
    let lid = Parameter::new("lid_h", "tall / 2");
    h.change_elsewhere::<ModelingModule>(source, [ModelingTransaction::SetParameter(lid)]);
    let lid = |h: &WorkspaceHarness| {
        let view = h.view();
        let part = view.open_data_by_id::<ModelingModule>(source).unwrap();
        let mut parameters = part.persistent.parameters().iter();
        let lid = parameters.find(|p| p.name == "lid_h").unwrap();
        lid.expression.text.clone()
    };
    apply(
        &mut h,
        json!({"action":"set_override","instance":id,"parameter":height,"expression":"tall + 1 mm"}),
    );
    if assembly(&h).instances()[0].grounded {
        apply(
            &mut h,
            json!({"action":"ground","instance":id,"grounded":false}),
        );
    }
    same(
        &mut h,
        &["move:0", "value:x=tall", "accept"],
        json!({"action":"set_expression","item":id,"field":"x_mm","expression":"tall"}),
    );
    same_with_parts(
        &mut h,
        &["editparamvalue:tall", "paramexpr:20 mm", "paramcommit"],
        json!({"action":"edit_parameter","parameter":tall,"expression":"20 mm"}),
        0,
    );
    let placed = assembly(&h).instances()[0].placement;
    assert!((placed.translation[0] - 20.0).abs() < 1e-9);
    same_with_parts(
        &mut h,
        &["editparam:tall", "paramname:height", "paramcommit"],
        json!({"action":"rename_parameter","parameter":tall,"name":"height"}),
        1,
    );
    assert_eq!(
        assembly(&h).instances()[0].overrides[&height].text,
        "height + 1 mm"
    );
    assert_eq!(lid(&h), "height / 2");
    same_with_parts(
        &mut h,
        &["delparam:height", "confirmdelparam"],
        json!({"action":"remove_parameter","parameter":tall}),
        1,
    );
    assert!(assembly(&h).parameters().iter().all(|p| p.id != tall));
    assert!(!lid(&h).contains("height"), "{}", lid(&h));
    let stored = assembly(&h);
    let mut parameters = stored.parameters().iter();
    let twice = parameters.find(|p| p.name == "twice").unwrap();
    assert_eq!(twice.expression.text, "(20 mm) * 2");
}

/// An Assembly with `gap` = 4 mm and a part modeled in it, whose square of 1 mm has two sides that
/// read `gap / 2`. The dimension `gone` of the two is deleted.
fn beside_a_deleted_dimension(gone: Uuid) -> WorkspaceHarness {
    let mut f = Fixture::new();
    let (document, data) = f.document::<AssemblyModule>();
    let part = f.inline_part(document);
    let inline = InlinePart {
        data: part,
        name: "Leg".into(),
    };
    f.change(data, AssemblyTransaction::AddInlinePart(inline));
    let gap = Parameter::new("gap", "4 mm");
    f.change(data, AssemblyTransaction::SetParameter(gap));
    f.place(data, 10, part, 0.);
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(change),
    };
    for (side, id) in SIDES.into_iter().enumerate() {
        let constraint = SketchConstraint::Distance {
            a: Uuid::from_u128(100 + side as u128),
            b: Uuid::from_u128(101 + side as u128),
            value: 1.,
            axis: DistanceAxis::Aligned,
        };
        f.modeling(part, edit(SketchChange::AddConstraint { id, constraint }));
        let reads = ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(1),
            input: Input::Dimension(id),
            expression: Some(Expression::new("gap / 2", Units::default())),
            settled: None,
        };
        f.modeling(part, reads);
    }
    f.modeling(part, edit(SketchChange::DeleteConstraint { id: gone }));
    let log = (f.project().to_bytes(f.registry())).expect("the fixture serializes");
    opened(&log, data)
}

const SIDES: [Uuid; 2] = [Uuid::from_u128(901), Uuid::from_u128(902)];

#[test]
fn a_deleted_parameter_keeps_the_body_whichever_dimension_went_before() {
    for gone in SIDES {
        let mut h = beside_a_deleted_dimension(gone);
        let volume = |h: &WorkspaceHarness| {
            let cache = model_cache::ModelCache::new(modules::kinds());
            let built = design_tools::assembly_edit::build(&cache, h.view(), h.data());
            let model = &built.expect("the assembly builds").model;
            assert!(model.errors.is_empty());
            model.shape.volume()
        };
        let before = volume(&h);
        assert!((before - 1.).abs() > 0.1, "the side follows the parameter");
        let gap = assembly(&h).parameters().iter().next().unwrap().id;
        same_with_parts(
            &mut h,
            &["delparam:gap", "confirmdelparam"],
            json!({"action":"remove_parameter","parameter":gap}),
            2,
        );
        let after = volume(&h);
        assert!((after - before).abs() < 1e-6, "{after} is no {before}");
    }
}

#[test]
fn a_parameter_a_sketch_without_a_solution_reads_stays_without_a_question() {
    let mut h = beside_a_deleted_dimension(SIDES[1]);
    let part = assembly(&h).parts()[0].data;
    // The side of 1 mm can't become the 2 mm it reads.
    let fixed = [100, 101].map(|point| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(SketchChange::SetPointFixed {
            id: Uuid::from_u128(point),
            fixed: true,
        }),
    });
    h.change_elsewhere::<ModelingModule>(part, fixed);
    h.take_notices();
    h.msg("delparam:gap");
    assert_eq!(
        h.take_notices(),
        ["“gap” stays, a sketch in Leg reads it and its sizes contradict each other."]
    );
    assert!(h.ui_text("Delete").is_none(), "nothing is asked");
    assert_eq!(assembly(&h).parameters().iter().count(), 1);

    for msg in ["editparamvalue:gap", "paramexpr:2 mm", "paramcommit"] {
        h.msg(msg);
    }
    h.msg("delparam:gap");
    assert!(h.ui_text("Delete").is_some(), "a value that fits is asked");
    h.msg("confirmdelparam");
    assert_eq!(h.take_notices(), [""; 0]);
    assert_eq!(assembly(&h).parameters().iter().count(), 0);
}

#[test]
fn a_parameter_keeps_its_readers_or_stays_as_it_is() {
    let mut h = knob();
    let source = assembly(&h).instances()[0].source;
    apply(
        &mut h,
        json!({"action":"add_parameter","name":"tall","expression":"14 mm"}),
    );
    let stored = assembly(&h);
    let tall = stored.parameters().iter().find(|p| p.name == "tall");
    let tall = tall.expect("it was added").id;
    let lid = Parameter::new("lid_h", "tall / 2");
    h.change_elsewhere::<ModelingModule>(source, [ModelingTransaction::SetParameter(lid)]);
    for edit in [
        // The part has one of this name itself, which it would read then.
        json!({"action":"rename_parameter","parameter":tall,"name":"lid_h"}),
        json!({"action":"rename_parameter","parameter":tall,"name":"2 tall"}),
        json!({"action":"add_parameter","name":"tall","expression":"3 mm"}),
        json!({"action":"edit_parameter","parameter":tall,"expression":"tall + 1 mm"}),
        json!({"action":"edit_parameter","parameter":tall,"expression":"14 deg"}),
        json!({"action":"edit_parameter","parameter":tall,"expression":"missing"}),
        json!({"action":"edit_parameter","parameter":Uuid::new_v4(),"expression":"3 mm"}),
        // A number takes a formula that reads a parameter and fits its unit.
        json!({"action":"set_expression","item":source,"field":"x_mm","expression":"tall"}),
        json!({"action":"set_expression","item":instance(&h, 0),"field":"x_mm","expression":"5 mm"}),
        json!({"action":"set_expression","item":instance(&h, 0),"field":"angle_deg","expression":"tall"}),
        json!({"action":"clear_expression","item":instance(&h, 0),"field":"x_mm"}),
    ] {
        let shown = edit.to_string();
        assert!(refused(&h, edit), "{shown}");
    }
}

#[test]
fn the_formula_of_a_joint() {
    let mut h = hinge();
    let id = joint(&h);
    apply(
        &mut h,
        json!({"action":"add_parameter","name":"open","expression":"30 deg"}),
    );
    same(
        &mut h,
        &["editjoint:0", "value:Angle=open", "accept"],
        json!({"action":"set_expression","item":id,"field":"angle_deg","expression":"open"}),
    );
    let typed = |text: &str| json!({"action":"set_expression","item":id,"field":"angle_deg","expression":text});
    // The hinge opens to 90 degrees and has no offset to set.
    assert!(refused(&h, typed("open * 4")));
    assert!(refused(
        &h,
        json!({"action":"set_expression","item":id,"field":"tilt_deg","expression":"open"})
    ));
    apply(
        &mut h,
        json!({"action":"clear_expression","item":id,"field":"angle_deg"}),
    );
    let hinge = assembly(&h).joints()[0].clone();
    assert!(hinge.expressions.is_empty());
    assert!((hinge.angle_deg - 30.0).abs() < 1e-9);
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

/// The hinge with a second placement of its arm lying free, and that placement.
fn hinge_with_a_loose_arm() -> (WorkspaceHarness, usize) {
    let mut h = hinge();
    let (arm, _) = arm_and_stop(&h);
    let known = assembly(&h);
    let mut loose = known.instances()[arm].clone();
    loose.id = Uuid::new_v4();
    loose.number = known.next_number(loose.source);
    loose.placement.translation = [0.0, 0.0, 200.0];
    h.change_assembly(AssemblyTransaction::AddInstance(loose));
    (h, known.instances().len())
}

#[test]
fn making_and_changing_a_pattern() {
    let (mut h, at) = hinge_with_a_loose_arm();
    let loose = instance(&h, at);
    same(
        &mut h,
        &[
            &format!("part:{at}"),
            "pattern",
            "paxis:y",
            "value:count=4",
            "value:spacing=30",
            "accept",
        ],
        json!({"action":"create_linear_pattern","items":[loose],"axis":"y","count":4,"spacing_mm":30.0}),
    );
    let row = assembly(&h).patterns()[0].id;
    same(
        &mut h,
        &["patternrename:0", "renametext:_Row_", "renamecommit"],
        json!({"action":"rename_pattern","pattern":row,"name":" Row "}),
    );
    same(
        &mut h,
        &["editpattern:0", "flip", "accept"],
        json!({"action":"flip_pattern","pattern":row}),
    );
    same(
        &mut h,
        &[
            "editpattern:0",
            "paxis:x",
            "value:count=3",
            "value:spacing=25",
            "accept",
        ],
        json!({"action":"edit_pattern","pattern":row,"axis":"x","count":3,"spacing_mm":25.0}),
    );
    same(
        &mut h,
        &["editpattern:0", "ptype:circular", "accept"],
        json!({"action":"change_pattern_kind","pattern":row,"kind":"circular"}),
    );
    same(
        &mut h,
        &["editpattern:0", "value:angle=120", "accept"],
        json!({"action":"edit_pattern","pattern":row,"angle_deg":120.0}),
    );
    same(
        &mut h,
        &["delpattern:0"],
        json!({"action":"remove_pattern","pattern":row}),
    );
}

#[test]
fn what_the_copies_of_a_pattern_can_do() {
    let (mut h, at) = hinge_with_a_loose_arm();
    let loose = instance(&h, at);
    apply(
        &mut h,
        json!({"action":"create_linear_pattern","items":[loose],"axis":"y","count":5,"spacing_mm":30.0}),
    );
    let row = assembly(&h).patterns()[0].id;
    let copies = assembly(&h).copies_of(row).expect("a row of parts");
    same(
        &mut h,
        &["copyout:1"],
        json!({"action":"leave_out_copies","pattern":row,"copies":[copies[1]]}),
    );
    same(
        &mut h,
        &["editpattern:0", "restoreplaces", "accept"],
        json!({"action":"restore_copies","pattern":row}),
    );
    same(
        &mut h,
        &["copytake:0"],
        json!({"action":"take_out_copy","pattern":row,"copy":copies[0]}),
    );
    same(
        &mut h,
        &["patternbreak:0"],
        json!({"action":"break_up_pattern","pattern":row}),
    );
}

/// The index of the placement `id` in the Parts panel.
fn row(h: &WorkspaceHarness, id: Uuid) -> usize {
    let assembly = assembly(h);
    let mut instances = assembly.instances().iter();
    instances.position(|i| i.id == id).expect("it is placed")
}

#[test]
fn positions_of_a_flexible_part() {
    let (mut h, _) = machine();
    let at = row(&h, DOOR);
    let switch =
        |flexible: bool| json!({"action":"set_flexible","instance":DOOR,"flexible":flexible});
    let toggle = format!("partflexible:{at}");
    same(&mut h, &[&toggle], switch(true));
    let dialog = format!("partpositions:{at}");
    same(
        &mut h,
        &[&dialog, "position:Revolute_3=75", "accept"],
        json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"angle_deg","value":75.0}),
    );
    same(
        &mut h,
        &[&dialog, "positionreset:Revolute_3", "accept"],
        json!({"action":"reset_position","instance":DOOR,"joint":HINGE,"field":"angle_deg"}),
    );
    same(&mut h, &[&toggle], switch(false));
}

#[test]
fn linked_gears() {
    let (mut h, _) = machine();
    same(
        &mut h,
        &["editlink:0", "value:Joint_2_turns=2.5", "accept"],
        json!({"action":"edit_link","link":LINK,"side":"second","per":2.5}),
    );
    same(
        &mut h,
        &["editlink:0", "useteeth", "accept"],
        json!({"action":"use_teeth","link":LINK}),
    );
    same(
        &mut h,
        &["editlink:0", "interlock", "accept"],
        json!({"action":"interlock_teeth","link":LINK}),
    );
}

#[test]
fn the_other_face_of_an_edge() {
    let (mut h, _) = machine();
    let seat = assembly(&h);
    let seat = seat.joints().iter().position(|j| j.id == SEAT);
    let seat = seat.expect("the fixture holds the joint");
    same(
        &mut h,
        &[&format!("editjoint:{seat}"), "jface:first", "accept"],
        json!({"action":"other_face","joint":SEAT,"side":"first"}),
    );
}

#[test]
fn whole_exploded_views() {
    let (mut h, _) = machine();
    same(
        &mut h,
        &["explode:0", "stepup:1", "accept"],
        json!({"action":"reorder_step","explosion":APART,"step":STEPS[1],"before":STEPS[0]}),
    );
    same(
        &mut h,
        &["explosioncopy:0"],
        json!({"action":"duplicate_explosion","explosion":APART}),
    );
    // The dialog names the view itself and the command as it is told.
    let views = assembly(&h).explosions().len();
    let by_command = planned(&h, json!({"action":"suggest_explosion","name":"Suggested"}));
    let (by_hand, _) = made(&mut h, &["explode", "suggeststeps", "accept"]);
    let steps = |changes: &[AssemblyTransaction]| {
        let [AssemblyTransaction::AddExplosion(view)] = changes else {
            panic!("one new view, not {changes:?}");
        };
        let mut steps = view.steps.clone();
        for step in &mut steps {
            step.id = Uuid::nil();
        }
        (steps, view.trails)
    };
    assert_eq!(steps(&by_hand), steps(&by_command));
    assert_eq!(assembly(&h).explosions().len(), views + 1);
}

#[test]
fn a_new_part_inside() {
    // The command names the part and its place as the panel chooses them.
    let mut shown = machine().0;
    let (writes, _) = made(&mut shown, &["newpart"]);
    let [AssemblyTransaction::AddInlinePart(part), AssemblyTransaction::AddInstance(first)] =
        &writes[..]
    else {
        panic!("a part and its placement, not {writes:?}");
    };
    same(
        &mut machine().0,
        &["newpart"],
        json!({"action":"create_inline","name":part.name,
            "translation_mm":first.placement.translation,
            "rotation_deg":first.placement.rotation_deg}),
    );
}

#[test]
fn a_part_modeled_inside() {
    let (mut h, leg) = machine();
    let at = row(&h, LEG);
    same(
        &mut h,
        &[
            &format!("partrename:{at}"),
            "renametext:Foot",
            "renamecommit",
        ],
        json!({"action":"rename_inline","inline_part":leg.uuid(),"name":"Foot"}),
    );
}
