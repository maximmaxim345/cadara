//! The edits of an assembly's items, numbers and parameters through its tools, without a UI.

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::explosion::{Exploded, Extent};
use assembly_module::joint::{Joint, JointChange, JointKind, Snap};
use assembly_module::number::Number;
use assembly_module::session::{AssemblySession, DraftItem, SessionChange};
use assembly_module::tool::host::HostWrite;
use assembly_module::tool::insert::inserted_at;
use assembly_module::tool::joint::edit_joint;
use assembly_module::tool::numbers::{limit_refusal, with_limit, LimitEnd, LimitRefusal};
use assembly_module::tool::overrides::{OverrideRefusal, OverrideTool};
use assembly_module::tool::parameters::{written_into, ParameterTool, RenameRefusal};
use assembly_module::tool::part_parameters::{PartParameterTool, SaveRefusal};
use assembly_module::tool::{ItemId, ItemTool, Writes};
use assembly_module::{new_inline_part, AssemblyModule};
use modeling_module::expression::{
    Expression, ExpressionError, LengthUnit, Parameter, ParameterOverrides, Units,
};
use modeling_module::number::Unit;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::tool::parameters::{NameRefusal, Stays};
use modeling_module::ModelingModule;
use module::tool::Write;
use module::DataSection as _;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView, MAX_TEXT};
use uuid::Uuid;

mod common;
use common::{at, instance};

const SECOND: Uuid = Uuid::from_u128(2);
const JOINT: Uuid = Uuid::from_u128(3);

fn parameter(id: u128, name: &str, text: &str) -> Parameter {
    Parameter {
        id: Uuid::from_u128(id),
        name: name.to_owned(),
        expression: Expression::new(text, Units::default()),
    }
}

/// A table with one part made in it.
struct Table {
    reg: ModuleRegistry,
    project: Project,
    table: DataId,
    part: DataId,
}

impl Table {
    fn new() -> Self {
        let mut reg = ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register_references::<AssemblyModule>();
        // As the app registers them, which changes how a rename is replayed.
        reg.register_field_writes::<ModelingModule>();
        reg.register_edits_objects::<ModelingModule>();
        reg.register_solves_parts::<ModelingModule>();
        reg.register_field_writes::<AssemblyModule>();
        reg.register_edits_objects::<AssemblyModule>();
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let table = view
            .create_document::<AssemblyModule>(&mut cb, "/Table".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let part = new_inline_part(&view, &mut cb, table, Placement::default()).unwrap();
        project.apply_changes(cb, &reg).unwrap();
        Self {
            reg,
            project,
            table,
            part,
        }
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&self.reg).unwrap()
    }

    fn assembly(&self) -> Assembly {
        let view = self.view();
        let data = view.open_data_by_id::<AssemblyModule>(self.table).unwrap();
        data.persistent.clone()
    }

    fn first(&self) -> Uuid {
        self.assembly().instances()[0].id
    }

    fn edit(&mut self, change: AssemblyTransaction) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<AssemblyModule>(self.table)
            .unwrap()
            .apply_persistent(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn edit_part(&mut self, change: ModelingTransaction) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<ModelingModule>(self.part)
            .unwrap()
            .apply_persistent(change, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    /// The part placed again, joined onto the first placement.
    fn joined(mut self) -> Self {
        let origin = |instance| {
            let at = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(instance, at, None)))
        };
        let first = self.first();
        self.edit(AssemblyTransaction::AddInstance(instance(
            2, self.part, 50.0, false,
        )));
        self.edit(AssemblyTransaction::AddJoint(Joint {
            id: JOINT,
            name: "Hinge".to_owned(),
            kind: JointKind::Revolute,
            first: origin(SECOND),
            second: origin(first),
            ..Joint::default()
        }));
        self
    }

    /// The parameter `gap` of the table, read by the part's own `width` and by an override.
    fn reading_gap(mut self) -> Self {
        self.edit(AssemblyTransaction::SetParameter(parameter(20, "gap", "4")));
        self.edit_part(ModelingTransaction::SetParameter(parameter(
            21, "width", "gap * 2",
        )));
        self.edit_part(ModelingTransaction::SetParameter(parameter(
            22, "depth", "1",
        )));
        let read = [(
            Uuid::from_u128(22),
            Expression::new("gap + 1", Units::default()),
        )];
        self.edit(AssemblyTransaction::EditInstance {
            id: self.first(),
            change: InstanceChange::SetOverrides(read.into_iter().collect()),
        });
        self
    }
}

/// What `action` of the tool on `table` writes.
fn write(
    table: &Table,
    action: impl FnOnce(ItemTool<'_>, &ProjectView) -> Writes,
) -> Vec<Write<AssemblyTransaction, SessionChange>> {
    let view = table.view();
    let data = view.open_data_by_id::<AssemblyModule>(table.table).unwrap();
    action(ItemTool::of(&data), &view).into_iter().collect()
}

fn renamed(id: Uuid, name: &str) -> Write<AssemblyTransaction, SessionChange> {
    Write::Persistent(AssemblyTransaction::EditInstance {
        id,
        change: InstanceChange::Rename(name.to_owned()),
    })
}

#[test]
fn a_name_loses_the_spaces_around_it() {
    let table = Table::new().joined();
    let joint = table.assembly().joint(JOINT).unwrap().clone();
    assert_eq!(
        write(&table, |tool, view| tool.rename(
            view,
            ItemId::Joint(JOINT),
            " Door  "
        )),
        [Write::Persistent(edit_joint(
            &joint,
            JointChange::Rename("Door".to_owned())
        ))]
    );
    assert_eq!(
        write(&table, |tool, view| tool.rename(
            view,
            ItemId::Instance(SECOND),
            " Lid "
        )),
        [renamed(SECOND, "Lid")]
    );
}

#[test]
fn new_items_have_free_names_even_when_the_largest_number_is_taken() {
    use assembly_module::motion_link::MotionLink;
    use assembly_module::pattern::{InstancePattern, InstancePatternKind};
    use assembly_module::tool::{explode, joint, motion_link, pattern};

    let mut assembly = Assembly::default();
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        name: "Rigid 4294967295".into(),
        ..Joint::default()
    }));
    assembly.apply(AssemblyTransaction::AddMotionLink(MotionLink {
        name: "Motion link 4294967295".into(),
        ..MotionLink::default()
    }));
    assembly.apply(AssemblyTransaction::AddPattern(InstancePattern {
        id: Uuid::new_v4(),
        name: "Pattern 4294967295".into(),
        kind: InstancePatternKind::Holes { joint: None },
        parts: Vec::new(),
        skipped: Vec::new(),
        expressions: assembly_module::number::Expressions::default(),
    }));
    let mut view = common::exploded::explosion(Vec::new());
    view.name = "Exploded 4294967295".into();
    assembly.apply(AssemblyTransaction::AddExplosion(view));

    assert_eq!(
        joint::next_joint_name(&assembly, JointKind::Rigid),
        "Rigid 1"
    );
    assert_eq!(motion_link::next_link_name(&assembly), "Motion link 1");
    assert_eq!(pattern::next_pattern_name(&assembly), "Pattern 1");
    assert_eq!(explode::next_explosion_name(&assembly), "Exploded 1");
}

#[test]
fn an_empty_or_kept_name_and_a_missing_item_write_nothing() {
    let table = Table::new().joined();
    for (item, name) in [
        (ItemId::Joint(JOINT), "  "),
        (ItemId::Joint(JOINT), " Hinge "),
        (ItemId::Instance(SECOND), ""),
        (ItemId::Instance(JOINT), "Lid"),
        (ItemId::Joint(SECOND), "Lid"),
        (ItemId::Pattern(SECOND), "Lid"),
        (ItemId::MotionLink(SECOND), "Lid"),
        (ItemId::Explosion(SECOND), "Lid"),
    ] {
        assert_eq!(
            write(&table, |tool, view| tool.rename(view, item, name)),
            [],
            "{item:?}"
        );
    }
}

#[test]
fn the_only_placement_of_an_inline_part_names_the_part() {
    let table = Table::new();
    let part = table.part;
    let first = table.first();
    let name_part = Write::Persistent(AssemblyTransaction::RenameInlinePart {
        data: part,
        name: "Top".to_owned(),
    });
    assert_eq!(
        write(&table, |tool, view| tool
            .rename_with_part(view, first, "Top")),
        [name_part]
    );
    assert_eq!(
        write(&table, |tool, view| tool.rename(
            view,
            ItemId::Instance(first),
            "Top"
        )),
        [renamed(first, "Top")],
        "the source keeps its name"
    );

    let table = table.joined();
    assert_eq!(
        write(&table, |tool, view| tool
            .rename_with_part(view, first, "Top")),
        [renamed(first, "Top")],
        "a part placed twice keeps its name"
    );
}

#[test]
fn deleting_a_placement_takes_its_joint() {
    let table = Table::new().joined();
    let writes = write(&table, |tool, _| {
        tool.remove(ItemId::Instance(SECOND), None)
    });
    let [Write::Persistent(change)] = writes.as_slice() else {
        panic!("one change: {writes:?}");
    };
    let mut assembly = table.assembly();
    assembly.apply(change.clone());
    assert!(assembly.instance(SECOND).is_none());
    assert!(assembly.joints().is_empty());

    let joint = DraftItem::Joint(table.assembly().joint(JOINT).unwrap().clone());
    let open = |change| joint.goes_with(&change);
    assert!(open(AssemblyTransaction::RemoveInstance(SECOND)));
    assert!(open(AssemblyTransaction::RemoveJoint(JOINT)));
    assert!(!open(AssemblyTransaction::RemoveJoint(SECOND)));
    assert!(!open(AssemblyTransaction::RemovePattern(SECOND)));
}

#[test]
fn deleting_the_shown_exploded_view_puts_the_parts_together() {
    let table = Table::new();
    let assembly = table.assembly();
    let id = Uuid::from_u128(30);
    let remove = |shown: Option<Uuid>| {
        let session = AssemblySession {
            exploded: shown.map(|explosion| Exploded {
                explosion,
                extent: Extent::UpTo(explosion),
            }),
            ..AssemblySession::default()
        };
        let tool = ItemTool::new(&assembly, &session);
        let writes = tool.remove(ItemId::Explosion(id), None);
        writes.into_iter().collect::<Vec<_>>()
    };
    let removed = Write::Persistent(AssemblyTransaction::RemoveExplosion(id));
    for shown in [None, Some(SECOND)] {
        assert_eq!(remove(shown), std::slice::from_ref(&removed));
    }
    assert_eq!(
        remove(Some(id)),
        [removed, Write::Session(SessionChange::Explode(None))]
    );
}

#[test]
fn a_limit_stays_on_its_side_of_the_other_one() {
    let mut joint = Joint {
        id: JOINT,
        kind: JointKind::Revolute,
        ..Joint::default()
    };
    joint.limits.angle.min = Some(10.0);
    joint.limits.angle.max = Some(60.0);
    let refusal = |number, end, value| limit_refusal(&joint, number, end, value);
    let angle = Number::Angle;
    assert_eq!(refusal(angle, LimitEnd::Min, 60.0), None);
    assert_eq!(
        refusal(angle, LimitEnd::Min, 61.0),
        Some(LimitRefusal::PastMaximum(60.0))
    );
    assert_eq!(
        refusal(angle, LimitEnd::Max, 9.0),
        Some(LimitRefusal::PastMinimum(10.0))
    );
    assert_eq!(refusal(Number::Offset, LimitEnd::Max, -5.0), None);
    assert_eq!(
        refusal(Number::Tilt, LimitEnd::Max, 181.0),
        Some(LimitRefusal::Tilt)
    );

    let mut limits = joint.limits;
    limits.angle.max = None;
    assert_eq!(
        with_limit(&joint, angle, LimitEnd::Max, None),
        [edit_joint(&joint, JointChange::SetLimits(limits))]
    );
    assert_eq!(
        with_limit(&joint, Number::Tilt, LimitEnd::Min, Some(1.0)),
        []
    );
    assert_eq!(
        with_limit(&joint, Number::Count, LimitEnd::Max, Some(1.0)),
        []
    );
}

#[test]
fn an_accepted_insert_can_land_elsewhere() {
    let table = Table::new();
    let placed = instance(2, table.part, 5.0, false);
    let writes = inserted_at(
        vec![AssemblyTransaction::AddInstance(placed.clone())],
        at(80.0),
    );
    let mut moved = placed;
    moved.placement = at(80.0);
    assert_eq!(
        writes.into_iter().collect::<Vec<_>>(),
        [Write::Persistent(AssemblyTransaction::AddInstance(moved))]
    );
}

#[test]
fn renaming_a_parameter_reaches_the_part_and_the_override_reading_it() {
    let mut table = Table::new().reading_gap();
    let view = table.view();
    let data = view.open_data_by_id::<AssemblyModule>(table.table).unwrap();
    let tool = ParameterTool::of(&view, &data);
    assert_eq!(tool.uses("gap"), [table.first()]);
    assert_eq!(tool.reading_parts("gap"), [table.part]);

    let writes = tool
        .save(None, Some(("gap".to_owned(), "play".to_owned())))
        .unwrap();
    assert!(writes.iter().any(
        |write| matches!(write, HostWrite::Part(part, Write::Persistent(_)) if *part == table.part)
    ));
    let entries = table.project.log_len();
    let mut cb = ChangeBuilder::from(&view);
    writes.record(&view, &data, &mut cb);
    drop(view);
    table.project.apply_changes(cb, &table.reg).unwrap();
    assert_eq!(table.project.log_len(), entries + 1, "one undo step");

    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let width = part
        .persistent
        .parameters()
        .iter()
        .find(|p| p.name == "width");
    assert_eq!(width.unwrap().expression.text, "play * 2");
    let assembly = table.assembly();
    let set = assembly.instances()[0].overrides.values().next().unwrap();
    assert_eq!(set.text, "play + 1");
    assert_eq!(assembly.parameters().iter().next().unwrap().name, "play");
}

#[test]
fn a_parameter_keeps_out_of_a_name_its_readers_have() {
    let table = Table::new().reading_gap();
    let view = table.view();
    let data = view.open_data_by_id::<AssemblyModule>(table.table).unwrap();
    let tool = ParameterTool::of(&view, &data);
    let refusal = tool
        .save(None, Some(("gap".to_owned(), "width".to_owned())))
        .unwrap_err();
    assert!(
        matches!(&refusal, RenameRefusal::PartsOwn { name, .. } if name == "width"),
        "{refusal}"
    );
    assert_eq!(tool.rename_refusal("gap", "gap"), None);

    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let writes = |from, to| written_into(part.persistent, from, to).map(|writes| writes.len());
    assert_eq!(writes("gap", "width"), None);
    assert_eq!(writes("gap", "space"), Some(1));
    assert_eq!(
        writes("other", "width"),
        Some(0),
        "the part does not read it"
    );
}

#[test]
fn a_deleted_parameter_leaves_its_value() {
    let mut table = Table::new().reading_gap();
    let view = table.view();
    let data = view.open_data_by_id::<AssemblyModule>(table.table).unwrap();
    let writes = ParameterTool::of(&view, &data).delete("gap").unwrap();
    let mut cb = ChangeBuilder::from(&view);
    writes.record(&view, &data, &mut cb);
    drop(view);
    table.project.apply_changes(cb, &table.reg).unwrap();

    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let width = part
        .persistent
        .parameters()
        .iter()
        .find(|p| p.name == "width");
    let width = width.unwrap().expression.text.clone();
    assert!(!width.contains("gap") && width.contains('4'), "{width}");
    let assembly = table.assembly();
    let set = assembly.instances()[0].overrides.values().next().unwrap();
    assert!(
        !set.text.contains("gap") && set.text.contains('4'),
        "{}",
        set.text
    );
}

/// The value of the parameter `name` as a length, an angle or a plain number.
fn value_of(assembly: &Assembly, name: &str) -> (Unit, f64) {
    let parameters = assembly.parameters();
    let read = parameters.iter().find(|p| p.name == name).unwrap();
    let units = [Unit::Factor, Unit::Millimeter, Unit::Degree].into_iter();
    let mut values = units.filter_map(|unit| {
        let value = read.expression.evaluate(unit, parameters);
        Some((unit, value.ok()?))
    });
    let shown = &read.expression.text;
    let value = values.next();
    value.unwrap_or_else(|| panic!("{name} = {shown} has no value"))
}

#[test]
fn a_deleted_parameter_leaves_its_value_in_the_parameters_reading_it() {
    let mut table = Table::new();
    let inches = Units {
        length: LengthUnit::Inch,
        ..Units::default()
    };
    let read = [
        ("gap", "4 mm"),
        ("n", "3"),
        // A name with the other one in it.
        ("gap_2", "1 mm"),
        ("twice", "gap * 2 + gap_2"),
        // Reads it through another one alone.
        ("chain", "twice + 1 mm"),
        ("ratio", "gap / 2 mm"),
        ("lean", "gap / 1 mm * 5 deg"),
        ("turn", "n * 10 deg"),
        ("area", "gap * n"),
        ("sum", "gap + n"),
    ];
    for (id, (name, text)) in (30..).zip(read) {
        table.edit(AssemblyTransaction::SetParameter(parameter(id, name, text)));
    }
    for (id, name, text) in [(50, "wide", "gap + n"), (51, "tall", "gap + 1")] {
        let mut read = parameter(id, name, text);
        read.expression.units = inches;
        table.edit(AssemblyTransaction::SetParameter(read));
    }

    for (gone, reading) in [
        (
            "gap",
            &["twice", "ratio", "lean", "area", "sum", "wide", "tall"][..],
        ),
        ("n", &["turn", "area", "sum", "wide"]),
    ] {
        let before = table.assembly();
        let entries = table.project.log_len();
        let view = table.view();
        let data = view.open_data_by_id::<AssemblyModule>(table.table).unwrap();
        let writes = ParameterTool::of(&view, &data).delete(gone).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        writes.record(&view, &data, &mut cb);
        drop(view);
        let applied = table.project.apply_changes_in(cb, table.table, &table.reg);
        applied.unwrap();
        assert_eq!(table.project.log_len(), entries + 1, "one undo step");

        let after = table.assembly();
        assert_eq!(after.parameters().len(), before.parameters().len() - 1);
        for old in before.parameters().iter().filter(|p| p.name != gone) {
            let name = old.name.as_str();
            let new = after.parameters().iter().find(|p| p.id == old.id).unwrap();
            assert_eq!(new.name, name);
            assert_eq!(new.expression != old.expression, reading.contains(&name));
            assert_eq!(new.expression.units, old.expression.units);
            let ((unit, value), (was_unit, was)) =
                (value_of(&after, name), value_of(&before, name));
            assert_eq!(unit, was_unit, "{name}");
            assert!((value - was).abs() < 1e-9, "{name}: {value} was {was}");
        }

        table.project.undo_in(table.table);
        assert_eq!(table.assembly(), before);
        table.project.redo_in(table.table);
        assert_eq!(table.assembly(), after);
    }
}

/// What an override of `width` and `depth` of the part reads, `depth` being `width` by itself.
fn overridden_part(set: &[(u128, &str)]) -> (Table, Instance) {
    let mut table = Table::new();
    for p in [
        parameter(21, "width", "10"),
        parameter(22, "depth", "width"),
    ] {
        table.edit_part(ModelingTransaction::SetParameter(p));
    }
    let overrides = set.iter().map(|(id, text)| {
        (
            Uuid::from_u128(*id),
            Expression::new(*text, Units::default()),
        )
    });
    let mut instance = table.assembly().instances()[0].clone();
    instance.overrides = overrides.collect();
    (table, instance)
}

#[test]
fn the_formula_of_the_part_is_no_override() {
    let (table, instance) = overridden_part(&[(21, "12"), (22, "7")]);
    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let tool = OverrideTool::new(part.persistent, &[], &instance);
    let depth = Uuid::from_u128(22);
    let kept = [Uuid::from_u128(21)];
    let left = |set: &ParameterOverrides| set.keys().copied().collect::<Vec<_>>();
    let own = Expression::new("width", Units::default());
    assert_eq!(left(&tool.with(depth, own)), kept);
    for text in ["", "width", " width "] {
        let set = tool.typed(depth, text, Units::default()).unwrap();
        assert_eq!(left(&set), kept, "{text:?}");
    }
    let set = tool.typed(depth, "width * 1", Units::default()).unwrap();
    assert_eq!(set[&depth].text, "width * 1", "another formula is one");
}

#[test]
fn a_reset_that_closes_a_circle_is_refused() {
    let (table, instance) = overridden_part(&[(21, "depth"), (22, "7")]);
    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let tool = OverrideTool::new(part.persistent, &[], &instance);
    let (width, depth) = (Uuid::from_u128(21), Uuid::from_u128(22));
    let circle = |refused: &Result<_, OverrideRefusal>| {
        matches!(
            refused,
            Err(OverrideRefusal::Value(ExpressionError::Cycle(_)))
        )
    };
    assert!(circle(&tool.reset(depth)));
    assert!(circle(&tool.typed(depth, "", Units::default())));
    let own = tool.own_text(depth, Units::default()).unwrap();
    assert!(circle(&tool.typed(depth, &own, Units::default())));
    assert_eq!(tool.reset(width).unwrap().len(), 1);
}

#[test]
fn a_reset_ignores_other_faults_of_the_part() {
    let (mut table, instance) = overridden_part(&[(22, "7")]);
    table.edit_part(ModelingTransaction::SetParameter(parameter(
        22, "depth", "missing",
    )));
    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let tool = OverrideTool::new(part.persistent, &[], &instance);
    assert!(tool.reset(Uuid::from_u128(22)).unwrap().is_empty());
}

#[test]
fn an_override_goes_when_its_parameter_is_gone() {
    let (table, instance) = overridden_part(&[(21, "12"), (99, "gone")]);
    let view = table.view();
    let part = view.open_data_by_id::<ModelingModule>(table.part).unwrap();
    let tool = OverrideTool::new(part.persistent, &[], &instance);
    let gone = Uuid::from_u128(99);
    let set = Expression::new("3", Units::default());
    assert_eq!(tool.reset(gone).unwrap().len(), 1);
    assert_eq!(tool.with(gone, set).len(), 1);
    assert_eq!(tool.typed(gone, "3", Units::default()).unwrap().len(), 1);
}

/// The table with `gap` of 4 mm around a part with `gap` of 1 mm and `own`, whose one instance has
/// `gap` of 5 mm and sets `own` to `formula`.
fn overridden(formula: &str) -> Table {
    let mut table = Table::new();
    table.edit(AssemblyTransaction::SetParameter(parameter(
        20, "gap", "4 mm",
    )));
    for own in [parameter(21, "gap", "1 mm"), parameter(22, "own", "1 mm")] {
        table.edit_part(ModelingTransaction::SetParameter(own));
    }
    let value = |text| Expression::new(text, Units::default());
    let overrides = ParameterOverrides::from([
        (Uuid::from_u128(21), value("5 mm")),
        (Uuid::from_u128(22), value(formula)),
    ]);
    let change = InstanceChange::SetOverrides(overrides);
    let id = table.first();
    table.edit(AssemblyTransaction::EditInstance { id, change });
    table
}

impl Table {
    /// What `edit` returns for the parameters of the part.
    fn with_part<T>(&self, edit: impl FnOnce(&PartParameterTool<'_>) -> T) -> T {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(self.part).unwrap();
        let outer = self.assembly().parameters().to_vec();
        let part = data.persistent;
        edit(&PartParameterTool::new(
            &view, self.part, part, &outer, None,
        ))
    }

    /// Writes what an edit of the part's parameters returned.
    fn record(&mut self, writes: assembly_module::tool::host::HostWrites) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        writes.record_for_part(&view, self.part, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn value_set(&self) -> String {
        let assembly = self.assembly();
        let set = &assembly.instances()[0].overrides;
        set[&Uuid::from_u128(22)].text.clone()
    }
}

#[test]
fn a_value_of_an_instance_follows_the_parameters_of_its_part() {
    let mut table = overridden("gap * 2");
    let readers = table.with_part(|tool| tool.readers("gap"));
    assert_eq!(readers.len(), 1, "{readers:?}");
    let renamed = Some(("gap".to_owned(), "mine".to_owned()));
    let writes = table.with_part(|tool| tool.save(None, renamed)).unwrap();
    table.record(writes);
    assert_eq!(table.value_set(), "mine * 2");

    // The value the instance has, not the one of the part.
    let writes = table.with_part(|tool| tool.delete("mine")).unwrap();
    table.record(writes);
    assert_eq!(table.value_set(), "(5 mm) * 2");
}

#[test]
fn a_part_takes_no_name_that_an_instance_reads_from_the_assembly() {
    let mut table = overridden("gap * 2");
    // The instance reads the assembly's from here on.
    table.edit_part(ModelingTransaction::RenameParameter {
        from: "gap".into(),
        to: "mine".into(),
    });
    let added = parameter(23, "gap", "9 mm");
    let renamed = ("mine".to_owned(), "gap".to_owned());
    for (set, renamed) in [(Some(added), None), (None, Some(renamed))] {
        let refusal = table.with_part(|tool| tool.save(set, renamed));
        let Err(SaveRefusal::Read(read)) = refusal else {
            panic!("{refusal:?}");
        };
        assert_eq!(read.name, "gap");
        let says = format!(
            "{} reads the parameter \u{201c}gap\u{201d} of the assembly.",
            read.instance
        );
        assert_eq!(read.to_string(), says);
    }
    // Any other name of the part is as before.
    let taken = table.with_part(|tool| tool.save(Some(parameter(24, "own", "1 mm")), None));
    let own = NameRefusal::Taken("own".into());
    assert_eq!(taken, Err(SaveRefusal::Name(own)));
    let free = parameter(25, "depth", "1 mm");
    let writes = table.with_part(|tool| tool.save(Some(free), None));
    assert!(matches!(
        writes.unwrap().iter().as_slice(),
        [HostWrite::Part(..)]
    ));
}

/// A formula of an instance that would get too long keeps the parameter, as one of the part does.
#[test]
fn a_value_of_an_instance_that_would_get_too_long_keeps_the_parameter() {
    let long = vec!["gap"; MAX_TEXT / 6].join(" + ");
    let table = overridden(&long);
    let renamed = Some(("gap".to_owned(), "a_longer_name".to_owned()));
    let refusal = table.with_part(|tool| tool.save(None, renamed));
    let too_long = NameRefusal::TooLong("gap".into());
    assert_eq!(refusal, Err(SaveRefusal::Name(too_long)));
    // Its value there is "(5 mm)".
    let stays = table.with_part(|tool| tool.delete("gap"));
    assert_eq!(stays, Err(Stays("gap".into())));
}
