//! What an Assembly says about a placed part that fails (`docs/specs/assembly.md`, section 7).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::{ASSEMBLY, PART};
use project::DataId;

/// The documents of a project whose Assembly `Main` places `Base` and `Arm`, blocks extruded
/// by their parameter `thick` of 8 mm, `Base` with a 1 mm fillet.
struct Placed {
    tabs: WorkspaceHarness,
    base: DataId,
    main: DataId,
}

fn block(tabs: &mut WorkspaceHarness, name: &str) -> DataId {
    let part = tabs.create_tab(PART, name);
    tabs.msg("addparam:thick=8");
    tabs.msg("add:sketch");
    tabs.msg("plane:xy");
    tabs.msg("tool:rect");
    tabs.click_sketch(0.0, 0.0);
    tabs.click_sketch(40.0, 25.0);
    tabs.msg("finish");
    tabs.msg("add:extrude");
    tabs.msg("value:thick");
    tabs.msg("accept");
    part
}

/// Places the `n`-th document by name in the Assembly on screen.
fn insert(tabs: &mut WorkspaceHarness, n: usize) {
    tabs.msg(&format!("insertsrc:{n}"));
    tabs.msg("accept");
}

fn placed() -> Placed {
    let mut tabs = WorkspaceHarness::create(cadara_lib::harness::Kinds::default(), PART, "/Zero");
    let base = block(&mut tabs, "/Base");
    tabs.msg("addparam:round=1");
    tabs.msg("view:iso");
    tabs.msg("fit");
    tabs.msg("add:fillet");
    tabs.click_world([20.0, 0.0, 8.0]);
    tabs.msg("value:round");
    tabs.msg("accept");
    block(&mut tabs, "/Arm");
    let main = tabs.create_tab(ASSEMBLY, "/Main");
    // By name: Arm, Base, Main, Zero.
    insert(&mut tabs, 1);
    insert(&mut tabs, 0);
    // Export starts with what is selected, here the last one placed.
    tabs.msg("escape");
    let errors = errors(&tabs);
    assert_eq!(errors, ["errors=[]", "errors=[]"]);
    Placed { tabs, base, main }
}

impl Placed {
    /// Sets parameter `name` of `Base` in its own tab, then shows `Main` again.
    fn set_base(&mut self, name: &str, value: &str) {
        self.tabs.show_tab_of(self.base);
        self.tabs.msg(&format!("editparamvalue:{name}"));
        self.tabs.msg(&format!("paramexpr:{value}"));
        self.tabs.msg("paramcommit");
        self.tabs.show_tab_of(self.main);
    }
}

/// What the badges of the Parts rows say, in the order of the rows.
fn errors(tabs: &WorkspaceHarness) -> Vec<String> {
    let dump = tabs.dump();
    let rows = dump
        .iter()
        .filter(|l| l.starts_with("debug dump instance:"));
    rows.map(|line| {
        let from = line.find("errors=").expect("a row logs its errors");
        let to = line.find(" expressions=").expect("a row logs expressions");
        line[from..to].to_owned()
    })
    .collect()
}

fn assert_says(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "{text} lacks {part:?}");
    }
}

#[test]
fn a_part_that_no_longer_builds_says_so_on_its_row_until_it_builds() {
    let mut placed = placed();
    placed.set_base("thick", "0");
    let rows = errors(&placed.tabs);
    assert_says(
        &rows[0],
        &[
            "Base doesn't build, Extrude 1 fails.",
            "Open Base to fix it.",
        ],
    );
    assert_eq!(rows[1], "errors=[]", "Arm builds");

    placed.set_base("thick", "8");
    assert_eq!(errors(&placed.tabs), ["errors=[]", "errors=[]"]);
}

#[test]
fn a_part_placed_without_a_failing_step_says_which() {
    let mut placed = placed();
    placed.set_base("round", "50");
    let rows = errors(&placed.tabs);
    assert_says(
        &rows[0],
        &["Fillet 1 of Base fails.", "Open Base to fix it."],
    );
    assert_eq!(rows[1], "errors=[]");
}

#[test]
fn a_part_failing_inside_a_placed_assembly_says_so_on_the_outer_row() {
    let mut placed = placed();
    let top = placed.tabs.create_tab(ASSEMBLY, "/Top");
    insert(&mut placed.tabs, 2);
    insert(&mut placed.tabs, 0);
    assert_eq!(errors(&placed.tabs), ["errors=[]", "errors=[]"]);
    for (name, value, says) in [
        ("thick", "0", "Base in Main doesn't build, Extrude 1 fails."),
        ("round", "50", "Fillet 1 of Base in Main fails."),
    ] {
        placed.set_base(name, value);
        placed.tabs.show_tab_of(top);
        let rows = errors(&placed.tabs);
        assert_says(&rows[0], &[says, "Open Base to fix it."]);
        assert_eq!(rows[1], "errors=[]");
        placed.set_base("thick", "8");
    }
}

#[test]
fn a_joint_names_its_part_that_does_not_build() {
    let mut placed = placed();
    placed.tabs.msg("boxselect");
    placed.tabs.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    placed.tabs.msg("joint");
    placed.tabs.msg("accept");
    assert_eq!(errors(&placed.tabs), ["errors=[]", "errors=[]"]);

    placed.set_base("thick", "0");

    let says = "Base doesn't build, so this joint can't hold it. Open it to fix it.";
    let rows = errors(&placed.tabs);
    assert_says(&rows[1], &["failed: ", says]);
    let dump = placed.tabs.dump();
    let joint = dump.iter().find(|l| l.starts_with("debug dump joint:"));
    assert_says(joint.expect("the joint stays"), &[says]);
}

#[test]
fn a_joined_part_without_a_body_says_so_before_its_joint_fails() {
    let mut placed = placed();
    placed.tabs.msg("boxselect");
    placed.tabs.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    placed.tabs.msg("joint");
    placed.tabs.msg("accept");
    placed.tabs.show_tab_of(placed.base);
    for step in [2, 1, 0] {
        placed.tabs.msg(&format!("suppress:{step}"));
    }
    placed.tabs.show_tab_of(placed.main);
    let rows = errors(&placed.tabs);
    let says = "This part has no body. Open it to model one or to bring back a suppressed step.";
    assert_says(&rows[0], &[says]);
    assert!(!rows[0].contains("failed"), "{}", rows[0]);
    assert_says(
        &rows[1],
        &["failed: Base has no body, so this joint can't hold it."],
    );
}

#[test]
fn an_inline_part_with_a_suppressed_sketch_says_so_on_its_row() {
    let mut tabs = WorkspaceHarness::assembly();
    let main = tabs.data();
    tabs.msg("newpart");
    let inline = {
        let view = tabs.view();
        let data = view
            .open_data_by_id::<assembly_module::AssemblyModule>(main)
            .expect("the assembly is open");
        data.persistent.parts()[0].data
    };
    assert_says(&errors(&tabs)[0], &["This part has no body."]);
    tabs.open_tab(inline);
    tabs.msg("add:sketch");
    tabs.msg("plane:xy");
    tabs.msg("tool:rect");
    tabs.click_sketch(0.0, 0.0);
    tabs.click_sketch(40.0, 25.0);
    tabs.msg("finish");
    tabs.msg("add:extrude");
    tabs.msg("value:8");
    tabs.msg("accept");
    tabs.msg("suppress:0");
    tabs.show_tab_of(main);
    assert_says(
        &errors(&tabs)[0],
        &[
            "Part 1 doesn't build, Extrude 1 fails. Sketch 1 is suppressed.",
            "Open Part 1 to fix it.",
        ],
    );
}

/// What the open Export dialog says the file will lack.
fn gaps(tabs: &WorkspaceHarness) -> Vec<String> {
    let lines = tabs.dump().into_iter();
    lines
        .filter_map(|l| l.strip_prefix("debug dump export gap: ").map(str::to_owned))
        .collect()
}

#[test]
fn export_names_each_part_the_file_will_lack_before_it_writes() {
    let mut placed = placed();
    placed.tabs.msg("export");
    assert_eq!(gaps(&placed.tabs), Vec::<String>::new());
    placed.tabs.msg("cancel");

    for (name, value, says) in [
        (
            "thick",
            "0",
            "Base will be missing from the file. Base doesn't build, Extrude 1 fails.",
        ),
        (
            "round",
            "50",
            "Base will be incomplete in the file. Fillet 1 of Base fails.",
        ),
    ] {
        placed.set_base(name, value);
        placed.tabs.msg("export");
        let said = gaps(&placed.tabs);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_says(&said[0], &[says]);
        assert!(
            placed.tabs.ui_text(&said[0]).is_some(),
            "the dialog shows it"
        );
        placed.tabs.msg("cancel");
        placed.set_base("thick", "8");
    }

    placed.tabs.msg("parthide:0");
    placed.tabs.msg("export");
    assert_eq!(
        gaps(&placed.tabs),
        Vec::<String>::new(),
        "a hidden part is left out anyway"
    );
}
