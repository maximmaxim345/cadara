use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::joint::{Joint, Snap, Turn};
use assembly_module::references::insertable;
use assembly_module::{move_to_own_document, AssemblyModule};
use modeling_module::expression::{parameter_value, Expression, Parameter, Units};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use nalgebra::UnitQuaternion;
use project::{
    Change, ChangeBuilder, DataId, DocumentId, ModuleId, ModuleRegistry, Project, ProjectView,
};
use uuid::Uuid;

mod common;
use common::instance;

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

    fn document<M: module::Module>(&mut self, path: &str) -> (DocumentId, DataId) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        let document = view.create_document::<M>(&mut cb, path.try_into().unwrap());
        let ids = (document.id, document.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        ids
    }

    /// A table assembly in `/Furniture` with an inline part "Leg" placed once.
    fn table(&mut self) -> (DataId, DataId) {
        let (document, table) = self.document::<AssemblyModule>("/Furniture/Table");
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        let leg = view
            .open_document(document)
            .unwrap()
            .create_data::<ModelingModule>(&mut cb)
            .id;
        let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
        for change in [
            AssemblyTransaction::AddInlinePart(InlinePart {
                data: leg,
                name: "Leg".into(),
            }),
            AssemblyTransaction::AddInstance(instance(1, leg, 0.0, true)),
        ] {
            assembly.apply_persistent(change, &mut cb);
        }
        self.project.apply_changes(cb, &self.reg).unwrap();
        (table, leg)
    }

    fn own_document(&mut self, table: DataId, leg: DataId) -> DocumentId {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        let document = move_to_own_document(&view, &mut cb, table, leg).unwrap();
        self.project.apply_changes(cb, &self.reg).unwrap();
        document
    }
}

#[test]
fn an_inline_part_becomes_a_part_its_instances_still_place() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let document = f.own_document(table, leg);
    let view = f.view();
    let moved = view.open_document(document).unwrap();
    assert_eq!(moved.path().unwrap().as_str(), "/Furniture/Leg");
    assert_eq!(moved.primary(), leg);
    assert_eq!(
        moved.kind(),
        Some(ModuleId::from_module::<ModelingModule>())
    );
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    assert!(assembly.persistent.parts().is_empty());
    assert_eq!(assembly.persistent.instances()[0].source, leg);
    assert_eq!(insertable(&view, table, leg), Ok(()));
}

#[test]
fn a_taken_name_gets_a_number() {
    let mut f = Fixture::new();
    f.document::<ModelingModule>("/Furniture/Leg");
    let (table, leg) = f.table();
    let document = f.own_document(table, leg);
    let view = f.view();
    let path = view.open_document(document).unwrap().path().cloned();
    assert_eq!(path.unwrap().as_str(), "/Furniture/Leg (2)");
}

#[test]
fn one_undo_puts_the_part_back_into_its_assembly() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let host = f.view().owner_of(table);
    let document = f.own_document(table, leg);
    f.project.undo();
    let view = f.view();
    assert!(view.open_document(document).is_none());
    assert_eq!(view.owner_of(leg), host);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    let parts: Vec<DataId> = assembly.persistent.parts().iter().map(|p| p.data).collect();
    assert_eq!(parts, [leg]);
}

#[test]
fn undo_in_the_parts_own_history_puts_it_back() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let host = f.view().owner_of(table);
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let document = move_to_own_document(&view, &mut cb, table, leg).unwrap();
    f.project.apply_changes_in(cb, leg, &f.reg).unwrap();
    assert_eq!(f.view().owner_of(leg), Some(document));
    f.project.undo_in(leg);
    let view = f.view();
    assert_eq!(view.owner_of(leg), host);
    assert!(view.open_document(document).is_none());
}

#[test]
fn a_moved_part_keeps_the_assembly_parameters_it_reads() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    for (name, text) in [("gap", "10 mm"), ("wide", "gap * 3"), ("unused", "1 mm")] {
        assembly.apply_persistent(
            AssemblyTransaction::SetParameter(Parameter::new(name, text)),
            &mut cb,
        );
    }
    view.open_data_by_id::<ModelingModule>(leg)
        .unwrap()
        .apply_persistent(
            ModelingTransaction::SetParameter(Parameter::new("depth", "wide + 1 mm")),
            &mut cb,
        );
    f.project.apply_changes(cb, &f.reg).unwrap();
    f.own_document(table, leg);
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(leg).unwrap();
    let names: Vec<&str> = part
        .persistent
        .parameters()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(names, ["depth", "gap", "wide"]);
}

/// The value of the parameter `name` of `leg` in its only placement in `table`.
fn placed_value(view: &ProjectView, table: DataId, leg: DataId, name: &str) -> f64 {
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    let part = view.open_data_by_id::<ModelingModule>(leg).unwrap();
    let placed = part
        .persistent
        .overridden(&assembly.persistent.instances()[0].overrides);
    // An inline part reads the parameters of its assembly behind its own.
    let own = placed.parameters();
    let outer = assembly.persistent.parts().iter().any(|p| p.data == leg);
    let outer = outer.then(|| assembly.persistent.parameters().iter());
    let outer = outer.into_iter().flatten();
    let outer = outer.filter(|p| own.iter().all(|own| own.name != p.name));
    let all: Vec<Parameter> = own.iter().chain(outer).cloned().collect();
    parameter_value(name, &all).unwrap().value
}

#[test]
fn an_override_reading_the_assembly_keeps_its_value_and_its_expression() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let depth = Parameter::new("depth", "3 mm");
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    for (name, text) in [("gap", "4 mm"), ("wide", "gap * 2"), ("unused", "1 mm")] {
        let set = AssemblyTransaction::SetParameter(Parameter::new(name, text));
        assembly.apply_persistent(set, &mut cb);
    }
    let text = Expression::new("wide + 1 mm", Units::default());
    assembly.apply_persistent(
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(1),
            change: InstanceChange::SetOverrides([(depth.id, text.clone())].into()),
        },
        &mut cb,
    );
    view.open_data_by_id::<ModelingModule>(leg)
        .unwrap()
        .apply_persistent(ModelingTransaction::SetParameter(depth.clone()), &mut cb);
    f.project.apply_changes(cb, &f.reg).unwrap();
    let before = placed_value(&f.view(), table, leg, "depth");
    assert!((before - 9.0).abs() < 1e-9);

    f.own_document(table, leg);
    let view = f.view();
    let after = placed_value(&view, table, leg, "depth");
    assert!((after - before).abs() < 1e-9);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    assert_eq!(
        assembly.persistent.instances()[0].overrides[&depth.id],
        text
    );
    let part = view.open_data_by_id::<ModelingModule>(leg).unwrap();
    let names = part.persistent.parameters().iter().map(|p| p.name.as_str());
    assert_eq!(names.collect::<Vec<_>>(), ["depth", "gap", "wide"]);
}

#[test]
fn a_copied_parameter_keeps_its_value_beside_one_of_the_part() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    // The part has a `size` too, which the `wide` of the assembly does not read.
    for (name, text) in [("size", "10 mm"), ("wide", "size * 3")] {
        let set = AssemblyTransaction::SetParameter(Parameter::new(name, text));
        assembly.apply_persistent(set, &mut cb);
    }
    let part = view.open_data_by_id::<ModelingModule>(leg).unwrap();
    for (name, text) in [("size", "2 mm"), ("depth", "wide + size")] {
        let set = ModelingTransaction::SetParameter(Parameter::new(name, text));
        part.apply_persistent(set, &mut cb);
    }
    f.project.apply_changes(cb, &f.reg).unwrap();
    f.own_document(table, leg);
    let view = f.view();
    assert!((placed_value(&view, table, leg, "depth") - 32.0).abs() < 1e-9);
    assert!((placed_value(&view, table, leg, "size") - 2.0).abs() < 1e-9);
}

#[test]
fn a_copy_of_an_assembly_keeps_how_its_snaps_are_turned() {
    let mut f = Fixture::new();
    let (table, leg) = f.table();
    let on = |axis| Snap::new(Uuid::from_u128(1), SnapGeometry::Origin { axis }, None);
    let turned = UnitQuaternion::from_euler_angles(0.1, -0.2, 0.3);
    let joint = Joint {
        first: Some(Box::new(on(WorldAxis::X))),
        second: Some(Box::new(Snap {
            turned: Turn::of(&turned),
            ..on(WorldAxis::Z)
        })),
        ..Joint::default()
    };
    let view = f.view();
    let mut cb = ChangeBuilder::from(&view);
    let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    assembly.apply_persistent(AssemblyTransaction::AddJoint(joint.clone()), &mut cb);
    f.project.apply_changes(cb, &f.reg).unwrap();

    let view = f.view();
    let document = view.owner_of(table).unwrap();
    let copy = DataId::from_uuid(Uuid::new_v4());
    let mut cb = ChangeBuilder::from(&view);
    cb.push(Change::DuplicateDocument {
        source: document,
        branch: f.project.current_branch(),
        taken: f.project.heads(),
        document: DocumentId::from_uuid(Uuid::new_v4()),
        path: "/Furniture/Table 2".try_into().unwrap(),
        data: vec![(table, copy), (leg, DataId::from_uuid(Uuid::new_v4()))],
    });
    f.project.apply_changes(cb, &f.reg).unwrap();

    let bytes = f.project.to_bytes(&f.reg).unwrap();
    let project = Project::from_bytes(&bytes, &f.reg).unwrap();
    let view = project.create_view(&f.reg).unwrap();
    let copied = view.open_data_by_id::<AssemblyModule>(copy).unwrap();
    assert_eq!(copied.persistent.joints(), [joint]);
}
