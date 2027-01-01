//! The commands on the parts, joints and exploded views of an Assembly.
use super::{
    common::{
        machine::{Machine, APART, DOOR, HINGE, LINK, PLATE as MACHINE_PLATE, SEAT, STEPS},
        Fixture,
    },
    json,
    smuggle::{Extra, Named},
    Bench, Change, DataId, DocumentId, ModuleId, ProjectView, SubshapeKind, Uuid, Value,
};
use assembly_module::{
    assembly::{Assembly, AssemblyTransaction as Tx, InlinePart, InstanceChange, InstanceTarget},
    explosion::ExplosionChange,
    flexible::Position,
    joint::{JointChange, JointKind},
    motion_link::MotionLinkChange,
    number::Number,
    pattern::{
        copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
    },
    AssemblyModule,
};
use desktop_mcp::policy::assembly_edit::Edit;
use modeling_module::{
    body::BodyId,
    expression::{AngleUnit, Expression, LengthUnit, Parameter, ParameterOverrides, Units},
    number::{Input, Number as PartNumber},
    operation::{
        extrude::{ExtrudeChange, ExtrudeMode},
        pattern::WorldAxis,
        sketch::{Plane, SketchChange, SketchPlane},
        ModelingChange,
    },
    persistent_data::{Create, Delete, ModelingTransaction, Rename, RenameBody, Reorder, Step},
    ModelingModule,
};

const BASE: Uuid = Uuid::from_u128(10);
const ARM: Uuid = Uuid::from_u128(11);
/// Two parts far away with a joint of their own, which no command names.
const POST: Uuid = Uuid::from_u128(900);
const FLAG: Uuid = Uuid::from_u128(901);
/// Places the part modeled in the Assembly.
const INSIDE: Uuid = Uuid::from_u128(12);
const PLATE: Uuid = Uuid::from_u128(13);
const PIN: Uuid = Uuid::from_u128(14);
/// A parameter no command names.
const GUARD: &str = "guard";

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
    "a position in another part",
    "a file origin",
    "another new inline part",
    "another renamed inline part",
    "another deleted inline part",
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
    "another new pattern",
    "another deleted pattern",
    "another renamed pattern",
    "another flipped pattern",
    "items of another pattern",
    "another pattern kind",
    "a number of another pattern",
    "a formula of another pattern",
    "a copy left out of another pattern",
    "a new part under the ID of a copy",
    "another new parameter",
    "another edited parameter",
    "another renamed parameter",
    "another deleted parameter",
    "a write to a part inside",
    "a write to a part inside of another document",
    "a formula in place of a number",
    "other units",
    // What the command says itself.
    "another ID",
    "another model",
    "another name",
    "the opposite switch",
    "the ID of other data",
    "new data",
    "new data that is no part",
    "new data of another document",
    "new data of no document",
];

/// What only a command on the part itself does.
pub const MODELED: &[&str] = &[
    "a step in a part inside",
    "a deleted step in a part inside",
    "a renamed step in a part inside",
    "a moved step in a part inside",
    "an edited step in a part inside",
    "an edited sketch in a part inside",
    "a folder in a part inside",
    "a body name in a part inside",
    "units of a part inside",
];

fn assembly(view: &ProjectView, data: DataId) -> &Assembly {
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
}

/// Whether `edit` makes parts of the copies in holes, which only a build knows by their IDs, with
/// joints of their own. The window compares those with the ones its own build makes.
fn parts_of_holes(assembly: &Assembly, edit: &Edit) -> bool {
    let (Edit::BreakUpPattern { pattern } | Edit::TakeOutCopy { pattern, .. }) = edit else {
        return false;
    };
    let named = format!("{pattern:?}");
    let mut patterns = assembly.patterns().iter();
    let of = patterns.find(|p| named.contains(&p.id.to_string()));
    let of = of.expect("a planned command names its pattern");
    matches!(of.kind, InstancePatternKind::Holes { .. })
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
    if parts_of_holes(assembly, edit) {
        placed.source = data;
    }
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
            "another new inline part",
            Tx::AddInlinePart(InlinePart {
                data: post.source,
                name: "Smuggled".into(),
            }),
        ),
        (
            "another new pattern",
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
            "another new parameter",
            Tx::SetParameter(Parameter::new("smuggled", "1 mm")),
        ),
        ("other units", Tx::SetLengthUnit(LengthUnit::Inch)),
        ("other units", Tx::SetAngleUnit(AngleUnit::default())),
    ];
    // A solve may move the joints inside of any part, and these solve nothing.
    if matches!(
        edit,
        Edit::RenameInstance { .. } | Edit::RenameInline { .. } | Edit::ReorderStep { .. }
    ) {
        let position = Position {
            path: Vec::new(),
            joint: HINGE,
            number: Number::Angle,
            value: Some(4.),
        };
        extras.push((
            "a position in another part",
            part(InstanceChange::SetPosition(position)),
        ));
    }
    if let Some(other) = (assembly.parts().iter()).find(|p| named.none_of(p.data.uuid())) {
        extras.extend([
            (
                "another renamed inline part",
                Tx::RenameInlinePart {
                    data: other.data,
                    name: "Smuggled".into(),
                },
            ),
            (
                "another deleted inline part",
                Tx::RemoveInlinePart(other.data),
            ),
        ]);
    }
    if let Some(other) = assembly.patterns().iter().find(|p| p.parts == [POST]) {
        assert!(named.none_of(other.id), "{edit:?} names a guard");
        let mut turned = other.kind.axis().unwrap().clone();
        turned.flip = !turned.flip;
        let pattern = |change| Tx::EditPattern {
            id: other.id,
            change,
        };
        let mut copy = post.clone();
        copy.id = assembly.copies_of(other.id).unwrap()[0];
        let holes = InstancePatternKind::Holes { joint: None };
        let read = Expression::new(GUARD, Units::default());
        extras.extend([
            ("another deleted pattern", Tx::RemovePattern(other.id)),
            (
                "another renamed pattern",
                pattern(InstancePatternChange::Rename("Smuggled".into())),
            ),
            (
                "another flipped pattern",
                pattern(InstancePatternChange::SetAxis(turned)),
            ),
            (
                "items of another pattern",
                pattern(InstancePatternChange::SetParts(vec![FLAG])),
            ),
            (
                "another pattern kind",
                pattern(InstancePatternChange::SetKind(holes)),
            ),
            (
                "a number of another pattern",
                pattern(InstancePatternChange::SetCount(9)),
            ),
            (
                "a formula of another pattern",
                pattern(InstancePatternChange::SetExpression(
                    Number::Spacing,
                    Some(read),
                )),
            ),
            (
                "a copy left out of another pattern",
                pattern(InstancePatternChange::SetSkipped(CopyKey::Index(1), true)),
            ),
            ("a new part under the ID of a copy", Tx::AddInstance(copy)),
        ]);
    }
    if let Some(other) = assembly.joints().iter().find(|j| named.none_of(j.id)) {
        let id = other.id;
        let joint = |change| Tx::EditJoint { id, change };
        let mut copy = other.clone();
        copy.id = new;
        if !parts_of_holes(assembly, edit) {
            extras.push(("another new joint", Tx::AddJoint(copy)));
        }
        extras.extend([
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
    if let Some(guard) = assembly.parameters().iter().find(|p| p.name == GUARD) {
        let mut edited = guard.clone();
        edited.expression = Expression::new("9 mm", Units::default());
        extras.extend([
            ("another edited parameter", Tx::SetParameter(edited)),
            (
                "another renamed parameter",
                Tx::RenameParameter {
                    from: GUARD.into(),
                    to: "smuggled".into(),
                },
            ),
            (
                "another deleted parameter",
                Tx::DeleteParameter {
                    name: GUARD.into(),
                    value: None,
                },
            ),
        ]);
    }
    let extras = extras.into_iter();
    extras
        .map(|(what, tx)| (what, Change::new_transaction::<AssemblyModule>(data, tx)))
        .chain(inside(view, data))
        .collect()
}

/// Writes to the parts modeled in the Assembly, and to one listed there that lives elsewhere.
fn inside(view: &ProjectView, data: DataId) -> Vec<Extra> {
    let mut extras = Vec::new();
    for inline in assembly(view, data).parts() {
        let what = if view.owner_of(inline.data) == view.owner_of(data) {
            "a write to a part inside"
        } else {
            "a write to a part inside of another document"
        };
        let part = view.open_data_by_id::<ModelingModule>(inline.data).unwrap();
        // One a command just made has none.
        let Some(step) = part.persistent.steps().first().map(|step| step.id) else {
            continue;
        };
        let (name, from, to) = (GUARD.into(), GUARD.into(), "smuggled".into());
        let writes = [
            ModelingTransaction::Suppress {
                step_id: step,
                suppressed: true,
            },
            ModelingTransaction::SetParameter(Parameter::new("smuggled", "1 mm")),
            ModelingTransaction::SetExpression {
                step_id: step,
                input: Input::Number(PartNumber::Depth),
                expression: Some(Expression::new("4", Units::default())),
                settled: None,
            },
            ModelingTransaction::RenameParameter { from, to },
            ModelingTransaction::DeleteParameter {
                name,
                value: Some("1 mm".into()),
                settled: None,
            },
        ];
        let writes = writes.map(|tx| Change::new_transaction::<ModelingModule>(inline.data, tx));
        extras.extend(writes.map(|change| (what, change)));
        extras.extend(modeled(part.persistent.steps()).map(|(what, tx)| {
            let change = Change::new_transaction::<ModelingModule>(inline.data, tx);
            (what, change)
        }));
    }
    extras
}

/// Writes of [`MODELED`] into a part of `steps`, a sketch and its extrusion.
fn modeled(steps: &[Step]) -> [(&'static str, ModelingTransaction); 9] {
    use ModelingTransaction as Part;
    let (sketch, block) = (&steps[0], &steps[1]);
    let new = Uuid::new_v4();
    let name = || String::from("Smuggled");
    let writes = [
        Part::Create(Create {
            id: new,
            before: None,
            name: name(),
            operation: sketch.operation.clone(),
            part_number: None,
            joins_touching: true,
            folder: None,
        }),
        Part::Delete(Delete {
            id: block.id,
            name: String::new(),
        }),
        Part::Rename(Rename {
            id: block.id,
            new_name: name(),
        }),
        Part::Reorder(Reorder {
            id: sketch.id,
            before: None,
            folder: None,
        }),
        Part::Edit {
            step_id: block.id,
            change: ModelingChange::Extrude(ExtrudeChange::SetTaper(0.1)),
        },
        Part::Edit {
            step_id: sketch.id,
            change: ModelingChange::Sketch(SketchChange::SetBase(SketchPlane::World(Plane::XZ))),
        },
        Part::Group {
            id: new,
            name: name(),
            steps: vec![block.id],
        },
        Part::RenameBody(RenameBody {
            id: BodyId {
                step: block.id,
                seed: None,
                index: 0,
            },
            new_name: name(),
        }),
        Part::SetUnits(Units::default()),
    ];
    let mut names = MODELED.iter();
    writes.map(|write| (*names.next().unwrap(), write))
}

/// The texts a parameter writes into a part reading it, with something else in their place.
fn tampered_inside(tx: &ModelingTransaction) -> Vec<(&'static str, ModelingTransaction)> {
    let new = Uuid::new_v4();
    match tx.clone() {
        ModelingTransaction::SetParameter(p) => {
            let mut other = p.clone();
            other.id = new;
            let mut named = p;
            named.name.push('2');
            vec![
                ("another ID", ModelingTransaction::SetParameter(other)),
                ("another name", ModelingTransaction::SetParameter(named)),
            ]
        }
        ModelingTransaction::SetExpression {
            step_id,
            input,
            expression,
            settled,
        } => {
            let set = |step_id, expression| ModelingTransaction::SetExpression {
                step_id,
                input,
                expression,
                settled: settled.clone(),
            };
            let cleared = set(step_id, flipped(expression.clone()));
            vec![
                ("another ID", set(new, expression)),
                ("a formula in place of a number", cleared),
            ]
        }
        _ => Vec::new(),
    }
}

pub fn tampered(
    view: &ProjectView,
    data: DataId,
    edit: &Edit,
    group: &[Change],
) -> Vec<(&'static str, usize, Change)> {
    let of_holes = parts_of_holes(assembly(view, data), edit);
    let mut tampered = Vec::new();
    for (index, change) in group.iter().enumerate() {
        if let Change::CreateData { id, module, owner } = change {
            let create = |id, module, owner| Change::CreateData { id, module, owner };
            let other = DataId::from_uuid(Uuid::new_v4());
            let assembly = ModuleId::from_module::<AssemblyModule>();
            let far = view.open_data_by_type::<AssemblyModule>();
            let mut far = far.filter_map(|assembly| view.owner_of(assembly.id));
            let far = far.find(|document| Some(*document) != *owner);
            assert!(far.is_some());
            tampered.extend([
                ("another ID", index, create(other, *module, *owner)),
                ("the ID of other data", index, create(data, *module, *owner)),
                (
                    "new data that is no part",
                    index,
                    create(*id, assembly, *owner),
                ),
                (
                    "new data of another document",
                    index,
                    create(*id, *module, far),
                ),
                ("new data of no document", index, create(*id, *module, None)),
            ]);
            continue;
        }
        let Some((data, tx)) = change.transaction::<AssemblyModule>() else {
            let (part, tx) = change.transaction::<ModelingModule>().unwrap();
            tampered.extend(tampered_inside(tx).into_iter().map(|(what, tx)| {
                let change = Change::new_transaction::<ModelingModule>(part, tx);
                (what, index, change)
            }));
            continue;
        };
        let mut add = |what, tx| {
            let change = Change::new_transaction::<AssemblyModule>(data, tx);
            tampered.push((what, index, change));
        };
        let new = Uuid::new_v4();
        match tx.clone() {
            Tx::AddInstance(mut i) => {
                let mut other = i.clone();
                other.id = new;
                if !of_holes {
                    add("another ID", Tx::AddInstance(other));
                }
                i.source = data;
                add("another model", Tx::AddInstance(i));
            }
            Tx::AddJoint(_) if of_holes => {}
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
            Tx::AddInlinePart(part) => {
                let mut other = part.clone();
                other.data = DataId::from_uuid(new);
                add("another ID", Tx::AddInlinePart(other));
                let mut named = part;
                named.name.push('2');
                add("another name", Tx::AddInlinePart(named));
            }
            Tx::RenameInlinePart { data, name } => {
                let name = name + "2";
                add("another name", Tx::RenameInlinePart { data, name });
            }
            Tx::EditInstance { id, change } => {
                let mut edit = |what, change| add(what, Tx::EditInstance { id, change });
                match change {
                    InstanceChange::SetFlexible(set) => {
                        edit("the opposite switch", InstanceChange::SetFlexible(!set));
                    }
                    InstanceChange::Rename(name) => {
                        edit("another name", InstanceChange::Rename(name + "2"));
                    }
                    InstanceChange::SetGrounded(set) => {
                        edit("the opposite switch", InstanceChange::SetGrounded(!set));
                    }
                    InstanceChange::SetExpression(number, set) => edit(
                        "a formula in place of a number",
                        InstanceChange::SetExpression(number, flipped(set)),
                    ),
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
            Tx::EditJoint {
                id,
                change: JointChange::SetExpression(number, set),
            } => add(
                "a formula in place of a number",
                Tx::EditJoint {
                    id,
                    change: JointChange::SetExpression(number, flipped(set)),
                },
            ),
            Tx::AddPattern(mut p) => {
                p.id = new;
                add("another ID", Tx::AddPattern(p));
            }
            Tx::EditPattern { id, change } => {
                let mut edit = |what, change| add(what, Tx::EditPattern { id, change });
                match change {
                    InstancePatternChange::Rename(name) => {
                        edit("another name", InstancePatternChange::Rename(name + "2"));
                    }
                    InstancePatternChange::SetSkipped(key, out) => edit(
                        "the opposite switch",
                        InstancePatternChange::SetSkipped(key, !out),
                    ),
                    InstancePatternChange::SetExpression(number, set) => {
                        // A plain number is what the command states.
                        let formula = set.is_none_or(|e| e.is_plain());
                        let read = formula.then(|| Expression::new(GUARD, Units::default()));
                        edit(
                            "a formula in place of a number",
                            InstancePatternChange::SetExpression(number, read),
                        );
                    }
                    _ => {}
                }
            }
            Tx::SetParameter(mut p) => {
                let mut other = p.clone();
                other.id = new;
                add("another ID", Tx::SetParameter(other));
                p.name.push('2');
                add("another name", Tx::SetParameter(p));
            }
            Tx::RenameParameter { from, to } => {
                add("another name", Tx::RenameParameter { from, to: to + "2" })
            }
            Tx::DeleteParameter { value, .. } => add(
                "another deleted parameter",
                Tx::DeleteParameter {
                    name: GUARD.into(),
                    value,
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

fn flipped(formula: Option<Expression>) -> Option<Expression> {
    match formula {
        Some(_) => None,
        None => Some(Expression::new("4", Units::default())),
    }
}

/// What no command names in the assembly `data`.
fn guards(f: &mut Fixture, data: DataId, part: DataId) {
    f.stand(data, POST, part, 1000., true);
    f.stand(data, FLAG, part, 1010., false);
    f.change(data, Tx::SetParameter(Parameter::new(GUARD, "3 mm")));
    f.change(
        data,
        Tx::AddPattern(InstancePattern {
            id: Uuid::from_u128(40),
            name: "Guard".into(),
            parts: vec![POST],
            kind: InstancePatternKind::Linear {
                direction: PatternAxis::world(WorldAxis::Z),
                count: 3,
                spacing: 50.,
            },
            skipped: Vec::new(),
            expressions: Default::default(),
        }),
    );
}

fn link(joint: Uuid) -> Value {
    json!({"action":"create_link","reversed":false,"sides":[
        {"joint":joint,"field":"angle_deg","per":360},{"joint":joint,"field":"offset_mm","per":2}]})
}

/// Makes a joint, a link and an exploded view of [`FLAG`], the first of each kind but for those of
/// the fixture, as a guard of the ones after it.
fn guard_items(b: &mut Bench, doc: DocumentId, base: Uuid) {
    let own = b.run(
        "assembly_edit",
        doc,
        json!({"action":"create_joint","first":FLAG,"second":base,"kind":"cylindrical","axis":"z","flip":false}),
    );
    b.run("assembly_edit", doc, link(own));
    b.run(
        "assembly_edit",
        doc,
        json!({"action":"create_explosion","name":"Guard","instances":[FLAG],"translation_mm":[0,0,9]}),
    );
}

/// The commands on flexible placements, gears, edge snaps and whole exploded views.
fn machine(b: &mut Bench, machine: &Machine) {
    let doc = machine.document;
    guard_items(b, doc, MACHINE_PLATE);
    for edit in [
        json!({"action":"edit_link","link":LINK,"side":"second","per":3}),
        json!({"action":"use_teeth","link":LINK}),
        json!({"action":"interlock_teeth","link":LINK}),
        json!({"action":"set_flexible","instance":DOOR,"flexible":true}),
        json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"angle_deg","value":75}),
        json!({"action":"reset_position","instance":DOOR,"joint":HINGE,"field":"angle_deg"}),
        json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"angle_deg","value":45}),
        json!({"action":"set_flexible","instance":DOOR,"flexible":false}),
        json!({"action":"other_face","joint":SEAT,"side":"first"}),
        json!({"action":"duplicate_explosion","explosion":APART}),
        json!({"action":"reorder_step","explosion":APART,"step":STEPS[1],"before":STEPS[0]}),
        json!({"action":"reorder_step","explosion":APART,"step":STEPS[1]}),
        json!({"action":"suggest_explosion","name":" Suggested "}),
        json!({"action":"place_inline","inline_part":machine.leg.uuid(),"translation_mm":[0,60,0],"rotation_deg":[0,0,90]}),
        json!({"action":"rename_inline","inline_part":machine.leg.uuid(),"name":" Foot "}),
    ] {
        b.run("assembly_edit", doc, edit);
    }
}

pub fn run() -> Bench {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    f.assembly();
    let moving = f.machine();
    guards(&mut f, moving.data, part);
    let (doc, data) = f.document::<AssemblyModule>();
    f.stand(data, BASE, part, 0., true);
    f.stand(data, ARM, part, 10., false);
    guards(&mut f, data, part);
    // One part in the Assembly reads its parameter, the other one is listed there but lives in
    // the first document, as a merge can leave it.
    let inside = f.inline_part(doc);
    let elsewhere = f.inline_part(source);
    for (data_inside, name) in [(inside, "Inside"), (elsewhere, "Elsewhere")] {
        f.change(
            data,
            Tx::AddInlinePart(InlinePart {
                data: data_inside,
                name: name.into(),
            }),
        );
    }
    f.modeling(
        inside,
        ModelingTransaction::SetParameter(Parameter::new("wall", "size / 2")),
    );
    f.modeling(
        inside,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(PartNumber::Depth),
            expression: Some(Expression::new("size / 4", Units::default())),
            settled: None,
        },
    );
    f.stand(data, INSIDE, inside, 100., false);
    // A pin in one of three holes.
    let (_, plate) = f.document::<ModelingModule>();
    f.bar(plate, [0., 6.], 1, ExtrudeMode::Add);
    f.drill(plate, &[(1., 0.5), (3., 0.5), (5., 0.5)], 3);
    f.place(data, PLATE.as_u128(), plate, 0.);
    f.place(data, PIN.as_u128(), part, 200.);
    let change = InstanceChange::SetGrounded(false);
    f.change(data, Tx::EditInstance { id: PIN, change });
    let held = f.joined_in_hole(30, PIN.as_u128(), (PLATE.as_u128(), plate), [1., 0.5, 1.]);
    f.change(data, held);
    let wall = {
        let view = f.view();
        let part = view.open_data_by_id::<ModelingModule>(inside).unwrap();
        let wall = part.persistent.parameters().iter().next().unwrap().id;
        wall
    };
    let mut bench = Bench::new(f.project());
    let b = &mut bench;
    machine(b, &moving);
    guard_items(b, doc, BASE);
    let mut run = |edit: Value| b.run("assembly_edit", doc, edit);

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

    let size = run(json!({"action":"add_parameter","name":"size","expression":"4 mm"}));
    for edit in [
        json!({"action":"add_parameter","name":"double","expression":"size * 2"}),
        json!({"action":"set_expression","item":loose,"field":"y_mm","expression":"size * 2"}),
        json!({"action":"set_override","instance":INSIDE,"parameter":wall,"expression":"size * 3"}),
        json!({"action":"edit_parameter","parameter":size,"expression":"5 mm"}),
        json!({"action":"rename_parameter","parameter":size,"name":"length"}),
        json!({"action":"clear_expression","item":loose,"field":"y_mm"}),
        json!({"action":"set_expression","item":loose,"field":"y_mm","expression":"length"}),
        json!({"action":"remove_parameter","parameter":size}),
    ] {
        run(edit);
    }
    let turn = run(json!({"action":"add_parameter","name":"turn","expression":"5 deg"}));
    run(json!({"action":"rename_inline","inline_part":inside.uuid(),"name":" Within "}));
    let made = run(
        json!({"action":"create_inline","name":" Made ","translation_mm":[0,90,0],"rotation_deg":[0,0,0]}),
    );
    run(json!({"action":"rename_inline","inline_part":made,"name":"Mine"}));

    let row = run(
        json!({"action":"create_linear_pattern","items":[loose],"axis":"x","count":4,"spacing_mm":8}),
    );
    for edit in [
        json!({"action":"rename_pattern","pattern":row,"name":" Row "}),
        json!({"action":"flip_pattern","pattern":row}),
        json!({"action":"edit_pattern","pattern":row,"items":[loose, INSIDE],"axis":"y","count":3,"spacing_mm":9}),
        json!({"action":"set_expression","item":row,"field":"spacing_mm","expression":"guard * 4"}),
        json!({"action":"clear_expression","item":row,"field":"spacing_mm"}),
    ] {
        run(edit);
    }
    let around = run(
        json!({"action":"create_circular_pattern","items":[row],"axis":"z","count":2,"angle_deg":180}),
    );
    let copy = |pattern: Uuid, index, of: Uuid| copy_id(pattern, &CopyKey::Index(index), of);
    for edit in [
        json!({"action":"leave_out_copies","pattern":row,"copies":[copy(row, 1, loose)]}),
        json!({"action":"restore_copies","pattern":row}),
        json!({"action":"take_out_copy","pattern":row,"copy":copy(row, 2, loose)}),
        json!({"action":"break_up_pattern","pattern":row}),
        json!({"action":"change_pattern_kind","pattern":around,"kind":"linear"}),
        json!({"action":"remove_pattern","pattern":around}),
    ] {
        run(edit);
    }
    let filling = run(json!({"action":"fill_holes","items":[PIN]}));
    run(json!({"action":"break_up_pattern","pattern":filling}));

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
        json!({"action":"set_expression","item":joint,"field":"angle_deg","expression":"turn"}),
        json!({"action":"edit_parameter","parameter":turn,"expression":"7 deg"}),
        json!({"action":"clear_expression","item":joint,"field":"angle_deg"}),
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
