use assembly_module::assembly::AssemblyTransaction;
use assembly_module::joint::{Joint, Snap};
use assembly_module::{delete_inline_part, new_inline_part, AssemblyModule};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use uuid::Uuid;

mod common;
use common::instance;

fn origin_snap(instance: Uuid) -> Option<Box<Snap>> {
    Some(Box::new(Snap::new(
        instance,
        SnapGeometry::Origin { axis: WorldAxis::Z },
        None,
    )))
}

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
}

impl Fixture {
    fn new() -> Self {
        let mut reg = ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register_references::<AssemblyModule>();
        Self {
            reg,
            project: Project::new(),
        }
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

    /// A table assembly with a new part placed twice, the second joined onto the first.
    fn table(&mut self) -> (DataId, DataId) {
        let mut table = None;
        self.apply(|view, cb| {
            table = Some(
                view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap())
                    .primary,
            );
        });
        let table = table.unwrap();
        let mut part = None;
        self.apply(|view, cb| {
            part = Some(new_inline_part(view, cb, table, Placement::default()).unwrap())
        });
        let part = part.unwrap();
        self.apply(|view, cb| {
            let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
            let first = assembly.persistent.instances()[0].id;
            let second = instance(2, part, 50.0, false);
            let joint = Joint {
                id: Uuid::from_u128(3),
                first: origin_snap(second.id),
                second: origin_snap(first),
                ..Joint::default()
            };
            assembly.apply_persistent(AssemblyTransaction::AddInstance(second), cb);
            assembly.apply_persistent(AssemblyTransaction::AddJoint(joint), cb);
        });
        (table, part)
    }
}

#[test]
fn deleting_an_inline_part_takes_its_instances_and_joints() {
    let mut f = Fixture::new();
    let (table, part) = f.table();
    f.apply(|view, cb| delete_inline_part(view, cb, table, part, None).unwrap());
    let view = f.view();
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    assert!(assembly.persistent.instances().is_empty());
    assert!(assembly.persistent.joints().is_empty());
    assert!(assembly.persistent.parts().is_empty());
    assert_eq!(view.module_of(part), None);
}

#[test]
fn one_undo_brings_a_deleted_inline_part_back_with_its_joints() {
    let mut f = Fixture::new();
    let (table, part) = f.table();
    let before = f.view();
    f.apply(|view, cb| delete_inline_part(view, cb, table, part, None).unwrap());
    f.project.undo();
    let view = f.view();
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    let kept = before.open_data_by_id::<AssemblyModule>(table).unwrap();
    assert_eq!(assembly.persistent, kept.persistent);
    assert_eq!(view.owner_of(part), before.owner_of(part));
}

fn part_names(f: &Fixture, assembly: DataId) -> Vec<String> {
    let view = f.view();
    let host = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    host.persistent
        .parts()
        .iter()
        .map(|p| p.name.clone())
        .collect()
}

#[test]
fn a_new_part_is_numbered_past_a_part_moved_to_its_own_document() {
    let mut f = Fixture::new();
    let (table, part) = f.table();
    f.apply(|view, cb| {
        assembly_module::move_to_own_document(view, cb, table, part).unwrap();
    });

    f.apply(|view, cb| {
        new_inline_part(view, cb, table, Placement::default()).unwrap();
    });

    assert_eq!(part_names(&f, table), ["Part 2"]);
}

#[test]
fn a_new_part_skips_taken_numbers_when_a_neighbor_has_the_largest_number() {
    let mut f = Fixture::new();
    let (table, _) = f.table();
    f.apply(|view, cb| {
        let _part =
            view.create_document::<ModelingModule>(cb, "/Part 4294967295".try_into().unwrap());
    });
    f.apply(|view, cb| {
        new_inline_part(view, cb, table, Placement::default()).unwrap();
    });
    assert_eq!(part_names(&f, table), ["Part 1", "Part 2"]);
}

#[test]
fn a_new_part_is_numbered_past_a_document_beside_the_assembly() {
    let mut f = Fixture::new();
    let mut table = None;
    f.apply(|view, cb| {
        let _part = view.create_document::<ModelingModule>(cb, "/Part 1".try_into().unwrap());
        table = Some(
            view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap())
                .primary,
        );
    });
    let table = table.unwrap();

    f.apply(|view, cb| {
        new_inline_part(view, cb, table, Placement::default()).unwrap();
    });

    assert_eq!(part_names(&f, table), ["Part 2"]);
}
