//! A placement whose override reads another parameter of its inline part, once that name changes
//! (`docs/specs/assembly.md` section 11).
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::{Expression, ParameterOverrides, Units};
use modeling_module::ModelingModule;
use project::{Access, BranchId, DataId};
use std::sync::Arc;

/// The assembly `/Table` with `gap` of 4 mm. Its inline part `Leg` with `gap` and `own` of 1 mm is a
/// block of 20 x 10 mm as high as `own`, placed twice, the first one with `own` = `gap + 2 mm`.
struct Table {
    tabs: WorkspaceHarness,
    table: DataId,
    leg: DataId,
}

impl Table {
    /// The leg's own tab on screen, the assembly's behind it.
    fn new() -> Self {
        let mut tabs = WorkspaceHarness::assembly();
        let table = tabs.data();
        tabs.msg("addparam:gap=4 mm");
        tabs.msg("newpart");
        let leg = {
            let data = tabs.view().open_data_by_id::<AssemblyModule>(table);
            data.unwrap().persistent.parts()[0].data
        };
        if tabs.data() != leg {
            tabs.open_tab(leg);
        }
        tabs.msg("add:sketch");
        tabs.msg("plane:xy");
        tabs.msg("tool:rect");
        tabs.click_sketch(-10.0, -5.0);
        tabs.click_sketch(10.0, 5.0);
        tabs.msg("finish");
        tabs.msg("addparam:gap=1 mm");
        tabs.msg("addparam:own=1 mm");
        tabs.msg("add:extrude");
        tabs.msg("value:own");
        tabs.msg("accept");
        let mut table = Self { tabs, table, leg };
        let mut second = table.placed()[0].clone();
        second.id = uuid::Uuid::new_v4();
        second.number = 2;
        table.change([AssemblyTransaction::AddInstance(second)]);
        table.set("override:own=gap + 2 mm");
        assert_eq!(table.heights(), [3.0, 1.0]);
        table
    }

    fn placed(&self) -> Vec<assembly_module::assembly::Instance> {
        let data = self
            .tabs
            .view()
            .open_data_by_id::<AssemblyModule>(self.table);
        data.unwrap().persistent.instances().to_vec()
    }

    fn change(&mut self, changes: impl IntoIterator<Item = AssemblyTransaction>) {
        let table = self.table;
        self.tabs.change_elsewhere::<AssemblyModule>(table, changes);
    }

    /// Types `field` in the Parameters dialog of the first placement and goes back to the leg.
    fn set(&mut self, field: &str) {
        self.tabs.show_tab_of(self.table);
        self.tabs.msg("partparams:0");
        self.tabs.msg(field);
        self.tabs.msg("accept");
        self.tabs.show_tab_of(self.leg);
    }

    /// Types `name` over the row `from` of the leg's Parameters panel.
    fn rename(&mut self, from: &str, name: &str) {
        self.tabs.msg(&format!("editparam:{from}"));
        self.tabs.msg(&format!("paramname:{name}"));
        self.tabs.msg("paramcommit");
    }

    /// How high the placements build.
    fn heights(&self) -> Vec<f64> {
        let cache = Arc::new(model_cache::ModelCache::new(modules::kinds()));
        let built = cache.built(self.tabs.view(), self.table).unwrap();
        let height =
            |body: &modeling_module::body::Body| (body.shape.volume() / 200.0 * 1e6).round() / 1e6;
        let placed = built.occurrences.iter();
        placed.map(|o| height(&o.source.bodies[0])).collect()
    }

    /// The texts of the overrides of each placement.
    fn overrides(&self) -> Vec<Vec<String>> {
        let texts = |i: &assembly_module::assembly::Instance| {
            i.overrides.values().map(|e| e.text.clone()).collect()
        };
        self.placed().iter().map(texts).collect()
    }

    fn names(&self) -> Vec<String> {
        let data = self.tabs.view().open_data_by_id::<ModelingModule>(self.leg);
        let table = data.unwrap().persistent.parameters().clone();
        table.iter().map(|p| p.name.clone()).collect()
    }
}

#[test]
fn an_override_follows_a_rename_in_its_part_as_one_undo_step() {
    let mut table = Table::new();
    let entries = table.tabs.project().log_len();
    table.rename("gap", "mine");
    assert_eq!(table.overrides(), [vec!["mine + 2 mm"], vec![]]);
    assert_eq!(table.heights(), [3.0, 1.0]);
    assert_eq!(table.tabs.project().log_len(), entries + 1);
    table.tabs.undo_notice(false);
    assert_eq!(table.names(), ["gap", "own"]);
    assert_eq!(table.overrides(), [vec!["gap + 2 mm"], vec![]]);
    table.tabs.undo_notice(true);
    assert_eq!(table.overrides(), [vec!["mine + 2 mm"], vec![]]);
    assert_eq!(table.heights(), [3.0, 1.0]);
}

#[test]
fn deleting_what_an_override_reads_names_the_placement_and_keeps_its_value() {
    let mut table = Table::new();
    // This placement reads its own value of the parameter.
    table.set("override:gap=5 mm");
    assert_eq!(table.heights(), [7.0, 1.0]);
    table.tabs.msg("delparam:gap");
    assert_eq!(table.names(), ["gap", "own"], "it asks first");
    let name = assembly_module::names::instance_name(
        table.tabs.view(),
        &table.placed(),
        table.placed()[0].id,
    );
    let asks = format!(
        "Delete parameter \u{201c}gap\u{201d}? {name} uses it and keeps its current value."
    );
    assert!(table.tabs.ui_text(&asks).is_some(), "{asks}");
    table.tabs.ui_key("Enter");
    assert_eq!(table.names(), ["own"]);
    assert_eq!(table.heights(), [7.0, 1.0]);
    table.tabs.undo_notice(false);
    assert_eq!(table.names(), ["gap", "own"]);
    assert_eq!(table.heights(), [7.0, 1.0]);
}

#[test]
fn a_part_takes_no_name_of_the_assembly_that_an_override_reads() {
    let mut table = Table::new();
    table.rename("gap", "mine");
    table.set("override:own=gap + 2 mm");
    assert_eq!(table.heights(), [6.0, 1.0], "the assembly's");
    let name = assembly_module::names::instance_name(
        table.tabs.view(),
        &table.placed(),
        table.placed()[0].id,
    );
    let says = format!("{name} reads the parameter \u{201c}gap\u{201d} of the assembly.");
    table.tabs.msg("openparams");
    table.tabs.show_side_panels();
    table.rename("mine", "gap");
    assert!(table.tabs.ui_text(&says).is_some(), "{says}");
    table.tabs.msg("escape");
    table.tabs.msg("addparam:gap=10 mm");
    assert!(table.tabs.ui_text(&says).is_some(), "{says}");
    table.tabs.msg("escape");
    assert_eq!(table.names(), ["mine", "own"]);
    assert_eq!(table.heights(), [6.0, 1.0]);

    // Once no override reads it the part may have one of its own.
    table.set("override:own=2 mm");
    table.rename("mine", "gap");
    assert_eq!(table.names(), ["gap", "own"]);
}

#[test]
fn an_override_typed_in_an_open_dialog_follows_a_rename_and_a_delete() {
    for (change, text) in [(None, "(1 mm) + 5 mm"), (Some("mine"), "mine + 5 mm")] {
        let mut table = Table::new();
        let (host, leg) = (table.table, table.leg);
        table.tabs.show_tab_of(host);
        table.tabs.msg("partparams:0");
        table.tabs.msg("override:own=gap + 5 mm");
        table.tabs.show_tab_of(leg);
        if let Some(name) = change {
            table.rename("gap", name);
        } else {
            table.tabs.msg("delparam:gap");
            table.tabs.ui_key("Enter");
        }
        table.tabs.show_tab_of(host);
        table.tabs.msg("accept");
        assert_eq!(table.overrides(), [vec![text], vec![]]);
        assert_eq!(table.heights(), [6.0, 1.0]);
    }
}

#[test]
fn a_rename_leaves_what_another_window_sets_for_other_placements() {
    let mut table = Table::new();
    let mut other = table.tabs.another_window();
    table.rename("gap", "mine");
    let placed = table.placed();
    let own = *placed[0].overrides.keys().next().unwrap();
    let mut set = |id, text| {
        let overrides = ParameterOverrides::from([(own, Expression::new(text, Units::default()))]);
        let change = InstanceChange::SetOverrides(overrides);
        other.change_elsewhere::<AssemblyModule>(
            table.table,
            [AssemblyTransaction::EditInstance { id, change }],
        );
    };
    set(placed[1].id, "9 mm");
    // Made after the rename, it takes the place of what that wrote for the same placement.
    set(placed[0].id, "7 mm");
    table.tabs.take_in(&other);
    assert_eq!(table.names(), ["mine", "own"]);
    assert_eq!(table.overrides(), [["7 mm"], ["9 mm"]]);
}

#[test]
fn a_viewer_renames_nothing_and_a_guest_on_their_own_branch_renames_both() {
    let mut table = Table::new();
    table.tabs.set_access(Access::View);
    table.rename("gap", "mine");
    assert_eq!(table.names(), ["gap", "own"]);
    assert_eq!(table.overrides(), [vec!["gap + 2 mm"], vec![]]);
    table.tabs.set_access(Access::OwnBranch(BranchId::main()));
    table.rename("gap", "mine");
    assert_eq!(table.names(), ["mine", "own"]);
    assert_eq!(table.overrides(), [vec!["mine + 2 mm"], vec![]]);
}

#[test]
fn an_override_of_a_part_document_keeps_its_text_when_the_part_renames() {
    let mut table = Table::new();
    let part = table.tabs.create_tab(cadara_lib::workspaces::PART, "/Bolt");
    table.tabs.msg("addparam:gap=1 mm");
    table.tabs.msg("addparam:own=1 mm");
    let own = {
        let data = table.tabs.view().open_data_by_id::<ModelingModule>(part);
        data.unwrap().persistent.parameters()[1].id
    };
    let text = Expression::new("gap + 2 mm", Units::default());
    let bolt = assembly_module::assembly::Instance {
        id: uuid::Uuid::new_v4(),
        source: part,
        overrides: ParameterOverrides::from([(own, text)]),
        ..table.placed()[0].clone()
    };
    table.change([AssemblyTransaction::AddInstance(bolt)]);
    let entries = table.placed();
    table.rename("gap", "mine");
    assert_eq!(table.placed(), entries, "only its own document changes");
}
