//! The Pattern dialog driven through its tool, without a UI: seeding from a selection, picking
//! parts and the axis with their refusals, the type and the spacing it suggests, what blocks
//! Accept, Accept, Cancel and Undo inside the draft.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::number::{Number, Numbered};
use assembly_module::pattern::{
    CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
};
use assembly_module::session::DraftItem;
use assembly_module::tool::pattern::{
    selected_pattern, PatternBlocker, PatternDialog, PatternRefusal, PatternType,
};
use assembly_module::tool::{self, ItemTool, Writes};
use assembly_module::AssemblyModule;
use common::{instance, source_cube, Fixed};
use modeling_module::expression::{Expression, Parameter, Units, Values};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::ModelingModule;
use module::tool::Batches;
use uuid::Uuid;

const FIRST: Uuid = Uuid::from_u128(1);
const SECOND: Uuid = Uuid::from_u128(2);

/// An assembly placing a unit cube at x 0 and one at x 5, as a dialog's caller holds it.
struct Assy {
    reg: project::ModuleRegistry,
    project: project::Project,
    data: project::DataId,
    sources: Fixed,
    batches: Batches<u8>,
    dialog: Option<PatternDialog>,
}

impl Assy {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register::<AssemblyModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let cube = view
            .create_document::<ModelingModule>(&mut cb, "/Cube".try_into().unwrap())
            .primary;
        let data = view
            .create_document::<AssemblyModule>(&mut cb, "/Assembly".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut assy = Self {
            reg,
            project,
            data,
            sources: Fixed::of(&[(cube, source_cube())]),
            batches: Batches::default(),
            dialog: None,
        };
        let mut writes = Writes::new();
        for (id, x) in [(1, 0.0), (2, 5.0)] {
            writes.persistent(AssemblyTransaction::AddInstance(instance(
                id,
                cube,
                x,
                id == 1,
            )));
        }
        assy.record(writes);
        assy
    }

    fn record(&mut self, writes: Writes) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        tool::record(writes, &data, &mut cb);
        self.project
            .apply_changes_in(cb, self.data, &self.reg)
            .unwrap();
    }

    fn read<R>(&self, read: impl FnOnce(&ItemTool, &BuiltAssembly) -> R) -> R {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        let built = data
            .persistent
            .build(Some(data.session_data), &self.sources);
        read(&ItemTool::of(&data), &built)
    }

    fn assembly(&self) -> Assembly {
        self.read(|tool, _| tool.assembly().clone())
    }

    fn pattern(&self) -> InstancePattern {
        self.read(|tool, _| tool.pattern().cloned())
            .expect("a Pattern dialog is open")
    }

    fn spacing(&self) -> Option<f64> {
        self.pattern().value(Number::Spacing)
    }

    /// The copies the view shows now.
    fn copies(&self) -> Vec<Uuid> {
        self.read(|_, built| built.copies.iter().map(|c| c.id).collect())
    }

    /// Opens a new pattern with the parts `selected` selected.
    fn open(&mut self, selected: &[Uuid]) {
        self.dialog = None;
        let pattern = self
            .read(|tool, built| tool.new_pattern(selected, built))
            .expect("a pattern can be added");
        self.record(ItemTool::open(DraftItem::Pattern(pattern), true, false));
    }

    fn edit(&mut self, edits: Vec<AssemblyTransaction>) {
        let mut batches = std::mem::take(&mut self.batches);
        let writes = self.read(|tool, _| tool.edit(&mut batches, None, edits, None));
        self.batches = batches;
        self.record(writes);
    }

    fn toggle(&mut self, parts: &[Uuid]) -> Result<(), PatternRefusal> {
        let dialog = self.kept_dialog();
        let edits = self.read(|tool, built| tool.toggle_parts(&dialog, parts, built))?;
        self.edit(edits);
        Ok(())
    }

    fn axis(&mut self, axis: PatternAxis) -> Result<(), PatternRefusal> {
        let dialog = self.kept_dialog();
        let edits = self.read(|tool, built| tool.with_pattern_axis(&dialog, axis, built))?;
        self.edit(edits);
        Ok(())
    }

    fn type_number(&mut self, number: Number, text: &str) {
        let mut dialog = self.dialog.take();
        let expression = Expression::new(text, Units::default());
        let edits = self.read(|tool, _| tool.with_pattern_number(&mut dialog, number, expression));
        self.dialog = dialog;
        self.edit(edits);
    }

    /// What the dialog kept, read off its draft when nothing was kept.
    fn kept_dialog(&mut self) -> PatternDialog {
        let kept = self.dialog.take();
        let kept = kept.unwrap_or_else(|| self.read(|tool, built| tool.kept_pattern_dialog(built)));
        self.dialog.insert(kept).clone()
    }

    fn switch(&mut self, ty: PatternType) {
        let dialog = self.kept_dialog();
        let edits = self.read(|tool, built| tool.with_pattern_type(&dialog, ty, built));
        self.edit(edits);
    }

    /// Opens the committed pattern `index` in the dialog.
    fn reopen(&mut self, index: usize) {
        self.dialog = None;
        let id = self.assembly().patterns()[index].id;
        let pattern = self
            .read(|tool, _| tool.pattern_to_edit(id))
            .expect("no dialog is open");
        self.record(ItemTool::open(DraftItem::Pattern(pattern), false, false));
    }

    fn parameter(&mut self, name: &str, text: &str) {
        let mut writes = Writes::new();
        writes.persistent(AssemblyTransaction::SetParameter(Parameter::new(
            name, text,
        )));
        self.record(writes);
    }

    /// A copy of the project somebody else changes apart from this one.
    fn fork(&self) -> Self {
        Self {
            reg: self.reg.clone(),
            project: self.project.fork_replica(project::UserId::new()),
            data: self.data,
            sources: self.sources.clone(),
            batches: Batches::default(),
            dialog: None,
        }
    }

    fn blocker(&self) -> Option<PatternBlocker> {
        self.read(|tool, built| tool.pattern_blocker(Some(built)))
    }

    fn accept(&mut self) {
        let writes = self.read(|tool, _| tool.accept(None));
        self.record(writes);
    }
}

#[test]
fn a_new_pattern_copies_the_selected_parts_in_a_line() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    let pattern = assy.pattern();
    assert_eq!(pattern.name, "Pattern 1");
    assert_eq!(pattern.parts, [SECOND]);
    assert_eq!(pattern.kind.count(), Some(3));
    assert_eq!(pattern.kind.axis(), Some(&PatternAxis::world(WorldAxis::X)));
    assert_eq!(assy.copies().len(), 2, "the copies show before Accept");
    assert_eq!(assy.assembly().patterns(), []);

    assy.accept();
    assert_eq!(assy.assembly().patterns(), [pattern]);
    assy.open(&[]);
    assert_eq!(assy.pattern().name, "Pattern 2");
}

#[test]
fn a_pattern_without_parts_waits_for_one() {
    let mut assy = Assy::new();
    assy.open(&[]);
    assert_eq!(assy.blocker(), Some(PatternBlocker::NoParts));
    assy.toggle(&[SECOND]).unwrap();
    assert_eq!(assy.blocker(), None);
    assy.toggle(&[FIRST, SECOND]).unwrap();
    assert_eq!(assy.pattern().parts, [FIRST]);
}

#[test]
fn the_suggested_spacing_follows_the_parts_until_one_is_typed() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assert_eq!(assy.spacing(), Some(2.0), "one and a half cubes, rounded");
    assy.toggle(&[FIRST]).unwrap();
    assert_eq!(assy.spacing(), Some(9.0), "from x 0 to 6");
    assy.axis(PatternAxis::world(WorldAxis::Z)).unwrap();
    assert_eq!(assy.spacing(), Some(2.0));

    assy.type_number(Number::Spacing, "4");
    assy.axis(PatternAxis::world(WorldAxis::X)).unwrap();
    assert_eq!(assy.spacing(), Some(4.0));
}

#[test]
fn the_type_keeps_a_picked_axis_and_a_changed_count() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assy.switch(PatternType::Circular);
    let InstancePatternKind::Circular {
        axis,
        count,
        angle_deg,
    } = assy.pattern().kind
    else {
        panic!("the pattern is circular");
    };
    assert_eq!(axis, PatternAxis::world(WorldAxis::Z));
    assert_eq!((count, angle_deg), (6, 360.0));

    assy.axis(PatternAxis::world(WorldAxis::Y)).unwrap();
    assy.type_number(Number::Count, "8");
    assy.switch(PatternType::Linear);
    let kind = assy.pattern().kind;
    assert_eq!(kind.axis(), Some(&PatternAxis::world(WorldAxis::Y)));
    assert_eq!(kind.count(), Some(8));
}

#[test]
fn a_copy_stands_for_its_whole_pattern() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assy.accept();
    let earlier = assy.assembly().patterns()[0].id;
    let copies = assy.copies();
    let selected = |ids: &[Uuid]| assy.read(|_, built| selected_pattern(ids, built));
    assert_eq!(selected(&copies), Some(earlier));
    assert_eq!(selected(&copies[..1]), None);

    assy.open(&copies);
    assert_eq!(assy.pattern().parts, [earlier]);
    assy.toggle(&copies[..1]).unwrap();
    assert!(assy.pattern().parts.is_empty());
}

#[test]
fn the_highest_count_reads_the_places_left_out_too() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assy.type_number(Number::Count, "100");
    let row = assy.pattern().id;
    let skipped = (1..=50).map(|index| AssemblyTransaction::EditPattern {
        id: row,
        change: InstancePatternChange::SetSkipped(CopyKey::Index(index), true),
    });
    assy.edit(skipped.collect());
    assert_eq!(assy.copies().len(), 49);
    assy.accept();
    let copies = assy.copies();
    assy.open(&copies);
    let most = assy.read(|tool, built| tool.most_places(built));
    assert_eq!(most, 6);
    assy.type_number(Number::Count, &most.to_string());
    assert_eq!(assy.blocker(), None);
    assy.type_number(Number::Count, &(most + 1).to_string());
    assert_eq!(assy.blocker(), Some(PatternBlocker::Failed));
    assert_eq!(assy.read(|tool, built| tool.most_places(built)), most);
}

#[test]
fn own_copies_and_later_patterns_are_refused() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    let own = assy.copies();
    assert_eq!(assy.toggle(&own[..1]), Err(PatternRefusal::OwnCopy));
    // A box around parts and copies takes the parts.
    assy.toggle(&[FIRST, own[0]]).unwrap();
    assert_eq!(assy.pattern().parts, [SECOND, FIRST]);
    assy.toggle(&[FIRST]).unwrap();
    let on_copy = PatternAxis {
        on: Some(own[0]),
        ..PatternAxis::world(WorldAxis::X)
    };
    assert_eq!(assy.axis(on_copy), Err(PatternRefusal::AxisOnCopy));
    assy.accept();

    assy.open(&[FIRST]);
    assy.accept();
    let assembly = assy.assembly();
    let [_, later] = assembly.patterns() else {
        panic!("two patterns");
    };
    let copy_of_later = assy
        .read(|_, built| built.copies.iter().find(|c| c.pattern == later.id).cloned())
        .expect("the later pattern places copies")
        .id;
    assy.reopen(0);
    assert_eq!(
        assy.toggle(&[copy_of_later]),
        Err(PatternRefusal::LaterPattern)
    );
}

#[test]
fn an_accepted_edit_and_a_cancelled_one() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assy.accept();
    assy.reopen(0);
    assy.type_number(Number::Count, "7");
    assert_eq!(assy.copies().len(), 6);
    let writes = assy.read(|tool, _| tool.cancel());
    assy.record(writes);
    assert_eq!(assy.copies().len(), 2);

    assy.reopen(0);
    assy.type_number(Number::Count, "7");
    let mut batches = std::mem::take(&mut assy.batches);
    assy.record(ItemTool::undo(&mut batches, false));
    assert_eq!(assy.copies().len(), 2, "Undo in the dialog");
    assy.record(ItemTool::undo(&mut batches, true));
    assy.accept();
    assert_eq!(assy.assembly().patterns()[0].kind.count(), Some(7));
}

#[test]
fn a_typed_spacing_comes_back_with_the_type_and_follows_nothing() {
    let mut assy = Assy::new();
    assy.open(&[SECOND]);
    assy.type_number(Number::Spacing, "4");
    assy.switch(PatternType::Circular);
    assert_eq!(assy.spacing(), None);
    assy.switch(PatternType::Linear);
    assert_eq!(assy.spacing(), Some(4.0));
    assy.toggle(&[FIRST]).unwrap();
    assert_eq!(assy.spacing(), Some(4.0));
}

#[test]
fn a_draft_that_came_back_alone_shows_whether_its_spacing_was_typed() {
    let mut assy = Assy::new();
    assy.parameter("gap", "3 mm");
    assy.open(&[SECOND]);
    assert_eq!(assy.kept_dialog(), PatternDialog::default());
    for (text, spacing) in [("4.5", 4.5), ("gap", 3.0)] {
        assy.type_number(Number::Spacing, text);
        assy.dialog = None;
        assy.toggle(&[FIRST]).unwrap();
        let view = assy.read(|tool, _| {
            let parameters = tool.assembly().parameters();
            let pattern = tool.pattern().expect("a Pattern dialog is open");
            pattern
                .resolved(&Values::new(parameters))
                .0
                .value(Number::Spacing)
        });
        assert_eq!(view, Some(spacing));
    }
}

/// Steps through the other type in an edit of a pattern whose own number reads `size`, then
/// accepts, and gives what the dialog showed and what the assembly holds.
fn through_the_other_type(
    own: PatternType,
    commit: impl FnOnce(&mut Assy),
    in_dialog: impl FnOnce(&mut Assy, PatternType),
) -> Assy {
    let mut assy = Assy::new();
    assy.parameter("size", "100");
    assy.open(&[SECOND]);
    assy.switch(own);
    commit(&mut assy);
    assy.accept();
    assy.reopen(0);
    let other = match own {
        PatternType::Linear => PatternType::Circular,
        PatternType::Circular | PatternType::Holes => PatternType::Linear,
    };
    in_dialog(&mut assy, other);
    assy
}

#[test]
fn accept_commits_what_the_dialog_shows_after_a_step_through_the_other_type() {
    let numbers = [
        (PatternType::Linear, Number::Spacing, 2.0),
        (PatternType::Circular, Number::Angle, 360.0),
    ];
    for (own, number, at_first) in numbers {
        let mut assy = through_the_other_type(
            own,
            |assy| assy.type_number(number, "size"),
            |assy, other| {
                assy.switch(other);
                assy.switch(own);
            },
        );
        let shown = assy.pattern();
        assert_eq!(shown.value(number), Some(at_first));
        assert!(shown.expressions.is_empty());
        assy.accept();
        assert_eq!(assy.assembly().patterns(), [shown]);
        assert!(assy.assembly().parameter_uses("size").is_empty());
    }
}

#[test]
fn a_number_typed_for_the_other_type_goes_when_that_type_is_left_and_picked_again() {
    let mut assy = through_the_other_type(
        PatternType::Linear,
        |_| {},
        |assy, _| {
            assy.switch(PatternType::Circular);
            assy.type_number(Number::Angle, "size");
            assy.switch(PatternType::Linear);
            assy.switch(PatternType::Circular);
        },
    );
    let shown = assy.pattern();
    assert_eq!(shown.value(Number::Angle), Some(360.0));
    assy.accept();
    assert_eq!(assy.assembly().patterns(), [shown]);
}

#[test]
fn a_kept_draft_reads_the_same_on_the_committed_pattern() {
    for (own, number) in [
        (PatternType::Linear, Number::Spacing),
        (PatternType::Circular, Number::Angle),
    ] {
        let assy = through_the_other_type(
            own,
            |assy| {
                assy.type_number(Number::Count, "size / 10");
                assy.type_number(number, "size");
            },
            |assy, other| {
                assy.switch(other);
                assy.axis(PatternAxis::world(WorldAxis::Y)).unwrap();
                assy.switch(own);
            },
        );
        assy.read(|tool, _| {
            let draft = tool.draft().expect("the dialog is open");
            let (rebased, fits) = draft.clone().rebased(tool.assembly(), None);
            assert!(fits);
            assert_eq!(rebased.draft.item, draft.draft.item);
        });
    }
}

/// Merges what `a` and `b` do to one committed Linear pattern of three places with a typed count,
/// once with each of them sorting later, and gives the pattern of both orders, `a` first.
fn merged(a: impl Fn(&mut Assy), b: impl Fn(&mut Assy)) -> [InstancePattern; 2] {
    let mut base = Assy::new();
    base.parameter("size", "100");
    base.open(&[SECOND]);
    base.type_number(Number::Count, "5");
    base.accept();
    let both: [&dyn Fn(&mut Assy); 2] = [&a, &b];
    [[0, 1], [1, 0]].map(|[first, later]| {
        let (mut one, mut two) = (base.fork(), base.fork());
        both[first](&mut one);
        for _ in 0..20 {
            two.parameter("size", "100");
        }
        both[later](&mut two);
        let copy = one.fork();
        one.project.merge_remote(&two.project, &one.reg).unwrap();
        two.project.merge_remote(&copy.project, &two.reg).unwrap();
        assert_eq!(one.assembly(), two.assembly(), "both peers show the same");
        one.assembly().patterns()[0].clone()
    })
}

/// Edits the pattern in its dialog and accepts.
fn edited(edit: impl Fn(&mut Assy)) -> impl Fn(&mut Assy) {
    move |assy| {
        assy.reopen(0);
        edit(assy);
        assy.accept();
    }
}

#[test]
fn a_type_switched_while_somebody_types_the_spacing_leaves_no_spacing() {
    let patterns = merged(
        edited(|a| a.switch(PatternType::Circular)),
        edited(|b| b.type_number(Number::Spacing, "size")),
    );
    for pattern in patterns {
        assert_eq!(pattern.value(Number::Angle), Some(360.0));
        assert_eq!(pattern.value(Number::Spacing), None);
        assert!(pattern.expressions.is_empty(), "{:?}", pattern.expressions);
    }
}

#[test]
fn a_type_switched_while_somebody_changes_the_count_keeps_the_new_count() {
    let patterns = merged(
        edited(|a| a.switch(PatternType::Circular)),
        edited(|b| b.type_number(Number::Count, "8")),
    );
    for pattern in patterns {
        assert_eq!(PatternType::of(&pattern.kind), PatternType::Circular);
        assert_eq!(pattern.kind.count(), Some(8));
    }
}

#[test]
fn a_look_at_holes_leaves_no_count_and_axis_of_before() {
    let assy = through_the_other_type(
        PatternType::Linear,
        |assy| {
            assy.axis(PatternAxis::world(WorldAxis::Y)).unwrap();
            assy.type_number(Number::Count, "size / 10");
        },
        |assy, _| {
            assy.switch(PatternType::Holes);
            assert!(assy.pattern().expressions.is_empty());
            assy.switch(PatternType::Linear);
        },
    );
    let shown = assy.pattern();
    assert_eq!(shown.kind.count(), Some(3));
    assert_eq!(shown.kind.axis(), Some(&PatternAxis::world(WorldAxis::X)));
    let rebased = assy.read(|tool, _| {
        let draft = tool.draft().expect("the dialog is open").clone();
        draft.rebased(tool.assembly(), None).0.draft.item
    });
    assert_eq!(rebased, DraftItem::Pattern(shown.clone()));
    let mut assy = assy;
    assy.accept();
    assert_eq!(assy.assembly().patterns(), [shown]);
}

#[test]
fn a_switch_to_holes_while_somebody_types_the_count_leaves_no_count() {
    let patterns = merged(
        edited(|a| a.switch(PatternType::Holes)),
        edited(|b| b.type_number(Number::Count, "size / 10")),
    );
    for pattern in patterns {
        assert_eq!(pattern.kind.count(), None);
        assert!(pattern.expressions.is_empty(), "{:?}", pattern.expressions);
    }
}
