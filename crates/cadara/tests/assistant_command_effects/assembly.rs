//! The commands on the parts, joints and exploded views of an Assembly.
use super::{
    common::{self, Fixture},
    json,
    smuggle::{Extra, Named},
    Bench, Change, DataId, ProjectView, SubshapeKind, Uuid, Value,
};
use assembly_module::{
    assembly::{Assembly, AssemblyTransaction as Tx, InstanceChange, InstanceTarget},
    explosion::ExplosionChange,
    joint::{JointChange, JointKind},
    motion_link::MotionLinkChange,
    number::Number,
    pattern::{InstancePattern, InstancePatternKind},
    AssemblyModule,
};
use desktop_mcp::policy::assembly_edit::Edit;
use modeling_module::{
    expression::{AngleUnit, Expression, LengthUnit, Parameter, ParameterOverrides, Units},
    persistent_data::ModelingTransaction,
    ModelingModule,
};

const BASE: Uuid = Uuid::from_u128(10);
const ARM: Uuid = Uuid::from_u128(11);
/// Two parts far away with a joint of their own, which no command names.
const POST: Uuid = Uuid::from_u128(900);
const FLAG: Uuid = Uuid::from_u128(901);

pub const SMUGGLED: &[&str] = &[
    "a write to another document",
    "a write to no document",
    "a transaction of another module",
    "a repeated create",
    "a repeated edit",
    "a missing part",
    "another new part",
    "another deleted part",
    "another renamed part",
    "another grounded part",
    "inputs of another part",
    "a formula of another part",
    "another shown state",
    "a flexible part",
    "a file origin",
    "another new joint",
    "another deleted joint",
    "another renamed joint",
    "another joint kind",
    "another turned joint",
    "another limited joint",
    "a joint without its snap",
    "a formula of another joint",
    "a joint solved alone",
    "another new link",
    "another deleted link",
    "another reversed link",
    "another renamed link",
    "another new exploded view",
    "another deleted exploded view",
    "another renamed exploded view",
    "steps of another exploded view",
    "a pattern",
    "a parameter",
    "other units",
    // What the command says itself.
    "another ID",
    "another model",
    "another name",
    "the opposite switch",
];

fn assembly(view: &ProjectView, data: DataId) -> &Assembly {
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
}

#[allow(clippy::too_many_lines, reason = "one line per kind of write")]
pub fn extras(view: &ProjectView, data: DataId, edit: &Edit, named: &Named) -> Vec<Extra> {
    let assembly = assembly(view, data);
    assert!(named.none_of(POST), "{edit:?} names a guard");
    let new = Uuid::new_v4();
    let post = assembly.instance(POST).unwrap();
    let part = |change| Tx::EditInstance { id: POST, change };
    let formula = || Some(Expression::new("4", Units::default()));
    let mut placed = post.clone();
    placed.id = new;
    let mut extras = vec![
        (
            "a missing part",
            Tx::EditInstance {
                id: new,
                change: InstanceChange::SetPlacement(post.placement),
            },
        ),
        ("another new part", Tx::AddInstance(placed)),
        ("another deleted part", Tx::RemoveInstance(POST)),
        (
            "another renamed part",
            part(InstanceChange::Rename("Smuggled".into())),
        ),
        (
            "another grounded part",
            part(InstanceChange::SetGrounded(!post.grounded)),
        ),
        (
            "inputs of another part",
            part(InstanceChange::SetOverrides(ParameterOverrides::new())),
        ),
        (
            "a formula of another part",
            part(InstanceChange::SetExpression(
                Number::Position(0),
                formula(),
            )),
        ),
        (
            "another shown state",
            part(InstanceChange::SetTarget(InstanceTarget::Whole)),
        ),
        ("a flexible part", part(InstanceChange::SetFlexible(true))),
        ("a file origin", part(InstanceChange::SetOrigin(None))),
        (
            "a pattern",
            Tx::AddPattern(InstancePattern {
                id: new,
                name: String::new(),
                parts: vec![POST],
                kind: InstancePatternKind::Holes { joint: None },
                skipped: Vec::new(),
                expressions: Default::default(),
            }),
        ),
        (
            "a parameter",
            Tx::SetParameter(Parameter::new("smuggled", "1 mm")),
        ),
        ("other units", Tx::SetLengthUnit(LengthUnit::Inch)),
        ("other units", Tx::SetAngleUnit(AngleUnit::default())),
    ];
    if let Some(other) = assembly.joints().iter().find(|j| named.none_of(j.id)) {
        let id = other.id;
        let joint = |change| Tx::EditJoint { id, change };
        let mut copy = other.clone();
        copy.id = new;
        extras.extend([
            ("another new joint", Tx::AddJoint(copy)),
            ("another deleted joint", Tx::RemoveJoint(id)),
            (
                "another renamed joint",
                joint(JointChange::Rename("Smuggled".into())),
            ),
            (
                "another joint kind",
                joint(JointChange::SetKind(JointKind::Rigid)),
            ),
            (
                "another turned joint",
                joint(JointChange::SetFlip(!other.flip)),
            ),
            (
                "another limited joint",
                joint(JointChange::SetLimits(other.limits)),
            ),
            (
                "a joint without its snap",
                joint(JointChange::SetFirst(None)),
            ),
            (
                "a joint without its snap",
                joint(JointChange::SetSecond(None)),
            ),
            (
                "a formula of another joint",
                joint(JointChange::SetExpression(Number::Angle, formula())),
            ),
            (
                "a joint solved alone",
                joint(JointChange::SetTogether(false)),
            ),
        ]);
    }
    if let Some(other) = (assembly.motion_links().iter()).find(|l| named.none_of(l.id)) {
        let id = other.id;
        let mut copy = other.clone();
        copy.id = new;
        let mut motion = other.motion.clone();
        motion.reversed = !motion.reversed;
        let link = |change| Tx::EditMotionLink { id, change };
        extras.extend([
            ("another new link", Tx::AddMotionLink(copy)),
            ("another deleted link", Tx::RemoveMotionLink(id)),
            (
                "another reversed link",
                link(MotionLinkChange::SetMotion(motion)),
            ),
            (
                "another renamed link",
                link(MotionLinkChange::Rename("Smuggled".into())),
            ),
        ]);
    }
    if let Some(other) = (assembly.explosions().iter()).find(|e| named.none_of(e.id)) {
        let id = other.id;
        let mut copy = other.clone();
        copy.id = new;
        let exploded = |change| Tx::EditExplosion { id, change };
        extras.extend([
            ("another new exploded view", Tx::AddExplosion(copy)),
            ("another deleted exploded view", Tx::RemoveExplosion(id)),
            (
                "another renamed exploded view",
                exploded(ExplosionChange::Rename("Smuggled".into())),
            ),
            (
                "steps of another exploded view",
                exploded(ExplosionChange::SetSteps(Vec::new())),
            ),
        ]);
    }
    let extras = extras.into_iter();
    extras
        .map(|(what, tx)| (what, Change::new_transaction::<AssemblyModule>(data, tx)))
        .collect()
}

pub fn tampered(group: &[Change]) -> Vec<(&'static str, usize, Change)> {
    let mut tampered = Vec::new();
    for (index, change) in group.iter().enumerate() {
        let (data, tx) = change.transaction::<AssemblyModule>().unwrap();
        let mut add = |what, tx| {
            let change = Change::new_transaction::<AssemblyModule>(data, tx);
            tampered.push((what, index, change));
        };
        let new = Uuid::new_v4();
        match tx.clone() {
            Tx::AddInstance(mut i) => {
                let mut other = i.clone();
                other.id = new;
                add("another ID", Tx::AddInstance(other));
                i.source = data;
                add("another model", Tx::AddInstance(i));
            }
            Tx::AddJoint(mut j) => {
                let mut other = j.clone();
                other.id = new;
                add("another ID", Tx::AddJoint(other));
                j.flip = !j.flip;
                add("the opposite switch", Tx::AddJoint(j));
            }
            Tx::AddMotionLink(mut link) => {
                link.id = new;
                add("another ID", Tx::AddMotionLink(link));
            }
            Tx::AddExplosion(mut e) => {
                let mut other = e.clone();
                other.id = new;
                add("another ID", Tx::AddExplosion(other));
                e.name.push('2');
                add("another name", Tx::AddExplosion(e));
            }
            Tx::EditInstance { id, change } => {
                let mut edit = |what, change| add(what, Tx::EditInstance { id, change });
                match change {
                    InstanceChange::Rename(name) => {
                        edit("another name", InstanceChange::Rename(name + "2"));
                    }
                    InstanceChange::SetGrounded(set) => {
                        edit("the opposite switch", InstanceChange::SetGrounded(!set));
                    }
                    _ => {}
                }
            }
            Tx::EditJoint {
                id,
                change: JointChange::SetTogether(set),
            } => add(
                "the opposite switch",
                Tx::EditJoint {
                    id,
                    change: JointChange::SetTogether(!set),
                },
            ),
            Tx::EditMotionLink {
                id,
                change: MotionLinkChange::Rename(name),
            } => add(
                "another name",
                Tx::EditMotionLink {
                    id,
                    change: MotionLinkChange::Rename(name + "2"),
                },
            ),
            Tx::EditExplosion { id, change } => {
                let mut edit = |what, change| add(what, Tx::EditExplosion { id, change });
                match change {
                    ExplosionChange::Rename(name) => {
                        edit("another name", ExplosionChange::Rename(name + "2"));
                    }
                    ExplosionChange::SetTrails(set) => {
                        edit("the opposite switch", ExplosionChange::SetTrails(!set));
                    }
                    ExplosionChange::SetSteps(_) => {}
                }
            }
            _ => {}
        }
    }
    tampered
}

pub fn run() -> Bench {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    f.assembly();
    let (doc, data) = f.document::<AssemblyModule>();
    for (id, x, grounded) in [
        (BASE, 0., true),
        (ARM, 10., false),
        (POST, 1000., true),
        (FLAG, 1010., false),
    ] {
        let mut placed = common::instance(id.as_u128(), part, x);
        placed.grounded = grounded;
        f.change(data, Tx::AddInstance(placed));
    }
    let mut bench = Bench::new(f.project());
    let b = &mut bench;
    let mut run = |edit: Value| b.run("assembly_edit", doc, edit);

    // The first of each kind is the guard of the ones after it.
    let own = run(
        json!({"action":"create_joint","first":FLAG,"second":BASE,"kind":"cylindrical","axis":"z","flip":false}),
    );
    let link = |joint: Uuid| {
        json!({"action":"create_link","reversed":false,"sides":[
            {"joint":joint,"field":"angle_deg","per":360},{"joint":joint,"field":"offset_mm","per":2}]})
    };
    run(link(own));
    run(
        json!({"action":"create_explosion","name":"Guard","instances":[FLAG],"translation_mm":[0,0,9]}),
    );

    let loose = run(
        json!({"action":"insert","source_document":source,"translation_mm":[30,0,0],"rotation_deg":[0,0,0]}),
    );
    for edit in [
        json!({"action":"move","instance":loose,"translation_mm":[30,5,0],"rotation_deg":[0,0,20]}),
        json!({"action":"ground","instance":loose,"grounded":true}),
        json!({"action":"ground","instance":loose,"grounded":false}),
        json!({"action":"rename_instance","instance":loose,"name":" Loose "}),
        json!({"action":"set_override","instance":loose,"parameter":depth.id,"expression":"4 mm"}),
        json!({"action":"reset_override","instance":loose,"parameter":depth.id}),
    ] {
        run(edit);
    }

    let exploded = run(
        json!({"action":"create_explosion","name":" Apart ","instances":[ARM],"translation_mm":[0,0,5]}),
    );
    let step = run(
        json!({"action":"add_step","explosion":exploded,"instances":[loose],"translation_mm":[0,3,0]}),
    );
    for edit in [
        json!({"action":"edit_step","explosion":exploded,"step":step,"instances":[loose],"translation_mm":[0,4,0]}),
        json!({"action":"remove_step","explosion":exploded,"step":step}),
        json!({"action":"rename_explosion","explosion":exploded,"name":" Open "}),
        json!({"action":"set_trails","explosion":exploded,"trails":false}),
    ] {
        run(edit);
    }

    let joint = run(
        json!({"action":"create_joint","first":ARM,"second":BASE,"kind":"cylindrical","axis":"z","flip":false}),
    );
    let linked = run(link(joint));
    for edit in [
        json!({"action":"rename_link","link":linked,"name":" Pitch "}),
        json!({"action":"reverse_link","link":linked}),
        json!({"action":"remove_link","link":linked}),
        json!({"action":"rename_joint","joint":joint,"name":" Hinge "}),
        json!({"action":"set_limit","joint":joint,"field":"angle_deg","bound":"max","value":60}),
        json!({"action":"drive_joint","joint":joint,"field":"angle_deg","value":20}),
        json!({"action":"clear_limit","joint":joint,"field":"angle_deg","bound":"max"}),
        json!({"action":"change_joint_kind","joint":joint,"kind":"revolute"}),
        json!({"action":"set_axis","joint":joint,"axis":"x"}),
        json!({"action":"flip_joint","joint":joint}),
    ] {
        run(edit);
    }
    let face = b.pick(doc, &[ARM], SubshapeKind::Face);
    b.run(
        "assembly_edit",
        doc,
        json!({"action":"repick_snap","joint":joint,"side":"first","instance":ARM,"picks":[face]}),
    );
    // Joints of older projects each stood alone.
    b.write::<AssemblyModule>(
        data,
        Tx::EditJoint {
            id: joint,
            change: JointChange::SetTogether(false),
        },
    );
    for edit in [
        json!({"action":"solve_together","joint":joint}),
        json!({"action":"remove_joint","joint":joint}),
        json!({"action":"remove_instance","instance":ARM}),
    ] {
        b.run("assembly_edit", doc, edit);
    }
    assert!(b.view().open_data_by_id::<ModelingModule>(part).is_some());
    bench
}
