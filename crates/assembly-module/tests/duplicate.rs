//! A copy of an Assembly with its own inline parts (`docs/specs/duplicate.md` sections 5 and 6).

use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::AssemblyModule;
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView, UserId};
use std::collections::BTreeSet;
use uuid::Uuid;

mod common;
use common::instance;

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    reg.register_remap::<AssemblyModule>();
    reg
}

fn origin_snap(instance: Uuid) -> Option<Box<Snap>> {
    Some(Box::new(Snap::new(
        instance,
        SnapGeometry::Origin { axis: WorldAxis::Z },
        None,
    )))
}

/// The Table of the spec: an inline Leg placed four times, an inline Brace placed nowhere and
/// a placed Bolt document, with a revolute joint, a grounded Leg and two Legs overridden apart.
struct Table {
    reg: ModuleRegistry,
    project: Project,
    table: DocumentId,
    assembly: DataId,
    leg: DataId,
    brace: DataId,
    bolt: DataId,
}

impl Table {
    fn new() -> Self {
        let reg = registry();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let bolt = view
            .create_document::<ModelingModule>(&mut cb, "/Bolt".try_into().unwrap())
            .primary;
        let table = view.create_document::<AssemblyModule>(&mut cb, "/Table".try_into().unwrap());
        let (table_id, table_primary) = (table.id, table.primary);
        project.apply_changes(cb, &reg).unwrap();
        let mut f = Self {
            reg,
            project,
            table: table_id,
            assembly: table_primary,
            leg: bolt,
            brace: bolt,
            bolt,
        };
        f.leg = f.inline_part("Leg");
        f.brace = f.inline_part("Brace");
        let (leg, assembly, bolt) = (f.leg, f.assembly, f.bolt);
        f.apply(|view, cb| {
            let table = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
            for n in 1..=4 {
                let mut placed =
                    instance(n, leg, 100.0 * f64::from(u8::try_from(n).unwrap()), n == 1);
                placed.number = u32::try_from(n).unwrap();
                table.apply_persistent(AssemblyTransaction::AddInstance(placed), cb);
            }
            table.apply_persistent(
                AssemblyTransaction::AddInstance(instance(5, bolt, 0.0, false)),
                cb,
            );
            for (id, height) in [(2, "30 mm"), (3, "45 mm")] {
                let mut overrides = ParameterOverrides::new();
                overrides.insert(
                    Uuid::from_u128(99),
                    Expression::new(height, Units::default()),
                );
                table.apply_persistent(
                    AssemblyTransaction::EditInstance {
                        id: Uuid::from_u128(id),
                        change: InstanceChange::SetOverrides(overrides),
                    },
                    cb,
                );
            }
            table.apply_persistent(
                AssemblyTransaction::AddJoint(Joint {
                    id: Uuid::from_u128(7),
                    kind: JointKind::Revolute,
                    first: origin_snap(Uuid::from_u128(2)),
                    second: origin_snap(Uuid::from_u128(1)),
                    ..Joint::default()
                }),
                cb,
            );
        });
        f
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&self.reg).unwrap()
    }

    fn apply(&mut self, record: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        record(&view, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn inline_part(&mut self, name: &str) -> DataId {
        let (document, assembly) = (self.table, self.assembly);
        let mut part = None;
        self.apply(|view, cb| {
            let data = view
                .open_document(document)
                .unwrap()
                .create_data::<ModelingModule>(cb)
                .id;
            view.open_data_by_id::<AssemblyModule>(assembly)
                .unwrap()
                .apply_persistent(
                    AssemblyTransaction::AddInlinePart(InlinePart {
                        data,
                        name: name.into(),
                    }),
                    cb,
                );
            part = Some(data);
        });
        part.unwrap()
    }

    fn duplicate(&mut self) -> DocumentId {
        self.project
            .duplicate_document(self.table, "/Table (2)".try_into().unwrap(), &self.reg)
            .unwrap()
    }
}

/// The data a document holds, in order.
fn data_of(view: &ProjectView, document: DocumentId) -> Vec<DataId> {
    view.open_document(document).unwrap().data().to_vec()
}

fn assembly(view: &ProjectView, data: DataId) -> assembly_module::assembly::Assembly {
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
        .clone()
}

/// Sets the parameter `name` of a part to 30 mm.
fn set_parameter(name: &str) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(name, "30 mm"))
}

#[test]
fn the_copy_of_the_table_has_its_own_leg_and_brace_and_shares_the_bolt() {
    let mut f = Table::new();
    let copy = f.duplicate();
    let view = f.view();

    let original = data_of(&view, f.table);
    let copied = data_of(&view, copy);
    assert_eq!(copied.len(), 3, "the assembly, the Leg and the Brace");
    assert!(copied.iter().all(|d| !original.contains(d)));
    let copy_assembly = assembly(&view, copied[0]);
    let parts: Vec<_> = copy_assembly
        .parts()
        .iter()
        .map(|p| (p.data, p.name.clone()))
        .collect();
    assert_eq!(
        parts,
        vec![
            (copied[1], "Leg".to_string()),
            (copied[2], "Brace".to_string())
        ]
    );
    let sources: Vec<_> = copy_assembly.instances().iter().map(|i| i.source).collect();
    assert_eq!(
        sources,
        vec![copied[1], copied[1], copied[1], copied[1], f.bolt]
    );
    for data in &copied[1..] {
        assert_eq!(view.owner_of(*data), Some(copy));
    }

    let mut kept = assembly(&view, f.assembly);
    kept.remap(
        &original
            .iter()
            .copied()
            .zip(copied.iter().copied())
            .collect(),
    );
    assert_eq!(
        copy_assembly, kept,
        "placements, numbers, grounding, overrides and joints stay as they were"
    );
}

#[test]
fn editing_the_leg_of_the_copy_leaves_the_table_and_the_bolt_changes_both() {
    let mut f = Table::new();
    let copy = f.duplicate();
    let copied_leg = data_of(&f.view(), copy)[1];
    let leg_before = serde_json::to_value(
        f.view()
            .open_data_by_id::<ModelingModule>(f.leg)
            .unwrap()
            .persistent,
    )
    .unwrap();

    f.apply(|view, cb| {
        let leg = view.open_data_by_id::<ModelingModule>(copied_leg).unwrap();
        leg.apply_persistent(set_parameter("length"), cb);
    });

    let view = f.view();
    let leg = serde_json::to_value(
        view.open_data_by_id::<ModelingModule>(f.leg)
            .unwrap()
            .persistent,
    )
    .unwrap();
    assert_eq!(leg, leg_before, "Table keeps its legs");
    assert_ne!(
        serde_json::to_value(
            view.open_data_by_id::<ModelingModule>(copied_leg)
                .unwrap()
                .persistent
        )
        .unwrap(),
        leg_before
    );
    let bolt_users: BTreeSet<_> = view.users(f.bolt).into_iter().collect();
    assert!(bolt_users.contains(&f.assembly));
    assert!(bolt_users.contains(&data_of(&view, copy)[0]));
}

#[test]
fn an_assembly_placing_the_table_still_places_it_after_the_copy() {
    let mut f = Table::new();
    let (table, mut room) = (f.assembly, None);
    f.apply(|view, cb| {
        let planned = view.create_document::<AssemblyModule>(cb, "/Room".try_into().unwrap());
        room = Some(planned.primary);
    });
    let room = room.unwrap();
    f.apply(|view, cb| {
        view.open_data_by_id::<AssemblyModule>(room)
            .unwrap()
            .apply_persistent(
                AssemblyTransaction::AddInstance(instance(1, table, 0.0, true)),
                cb,
            );
    });

    f.duplicate();

    let placed: Vec<_> = assembly(&f.view(), room)
        .instances()
        .iter()
        .map(|i| i.source)
        .collect();
    assert_eq!(placed, vec![table]);
}

#[test]
fn a_change_to_a_copy_taken_back_meanwhile_has_no_effect_until_redo_brings_it_back() {
    let mut maxim = Table::new();
    let copy = maxim.duplicate();
    let reg = registry();
    let mut robin = maxim.project.fork_replica(UserId::new());
    let copied = data_of(&robin.create_view(&reg).unwrap(), copy);

    let view = robin.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<ModelingModule>(copied[1])
        .unwrap()
        .apply_persistent(set_parameter("robins_leg"), &mut cb);
    robin.apply_changes_in(cb, copied[1], &reg).unwrap();
    maxim.project.undo();
    // Taking in a log ends the session whose Redo follows, so a third peer takes in Robin's.
    let mut mira = maxim.project.fork_replica(UserId::new());
    mira.merge_remote(&robin, &reg).unwrap();
    robin.merge_remote(&maxim.project, &reg).unwrap();

    for peer in [&mira, &robin] {
        let view = peer.create_view(&reg).unwrap();
        assert!(view.open_document(copy).is_none(), "no Table (2)");
        assert!(view.open_data_by_id::<ModelingModule>(copied[1]).is_none());
        assert!(
            peer.log().iter().any(|e| e.scope() == Some(copied[1])),
            "the history holds Robin's change"
        );
    }

    maxim.project.redo();
    mira.merge_remote(&maxim.project, &reg).unwrap();
    robin.merge_remote(&maxim.project, &reg).unwrap();
    maxim.project.merge_remote(&robin, &reg).unwrap();
    for peer in [&maxim.project, &mira, &robin] {
        let view = peer.create_view(&reg).unwrap();
        assert_eq!(data_of(&view, copy), copied, "the same ids come back");
        let leg = view.open_data_by_id::<ModelingModule>(copied[1]).unwrap();
        assert_eq!(
            serde_json::to_value(leg.persistent).unwrap(),
            serde_json::to_value(
                robin
                    .create_view(&reg)
                    .unwrap()
                    .open_data_by_id::<ModelingModule>(copied[1])
                    .unwrap()
                    .persistent
            )
            .unwrap()
        );
        assert!(
            serde_json::to_string(leg.persistent)
                .unwrap()
                .contains("robins_leg"),
            "Robin's change applies to the copy brought back"
        );
    }
}

#[test]
fn the_changes_of_an_assembly_user_state_make_it_again_from_none() {
    use assembly_module::user_data::AssemblyUserData;
    use modeling_module::operation::sketch::Plane;
    use modeling_module::persistent_user_data::SavedView;
    use modeling_module::section_view::{SectionPlane, SectionView};
    use module::DataSection;

    let mut state = AssemblyUserData {
        view: Some(SavedView {
            target: [1.0, 2.0, 3.0],
            yaw: 0.5,
            pitch: -0.25,
            roll: 0.0,
            distance: 120.0,
            orthographic: false,
            window: None,
            face_view: false,
        }),
        ..AssemblyUserData::default()
    };
    state.sections.push(SectionView {
        id: Uuid::from_u128(1),
        name: "Section 1".into(),
        plane: SectionPlane::World(Plane::YZ),
        offset: -2.0,
        eye: [10.0, 0.0, 0.0],
        flip: true,
        shown: false,
    });
    state.hidden.insert(Uuid::from_u128(4));
    state.hidden.insert(Uuid::from_u128(5));
    state
        .hidden_inside
        .insert(vec![Uuid::from_u128(4), Uuid::from_u128(6)]);

    let mut copy = AssemblyUserData::default();
    for change in state.changes() {
        copy.apply(change);
    }
    assert_eq!(copy, state);
}
