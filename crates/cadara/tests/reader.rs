//! What a screen reader on Linux is told of the window, and pressing its controls
//! (`docs/specs/ux-core.md` 6.6).
#![cfg(all(debug_driver, target_os = "linux"))]

use accesskit::{Action, Live, Node, NodeId, Role, Toggled, TreeUpdate};
use cadara_lib::harness::ShellHarness;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the Part or the Assembly placing it twice, with a screen reader.
fn read(kind: &str) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg(if kind == "Part" {
        "opendoc:0"
    } else {
        "opendoc:1"
    });
    shell.settle();
    assert_eq!(shell.tab_kind(), Some(kind));
    shell.ask_as_reader();
    shell
}

/// The tree a screen reader holds.
struct Told {
    nodes: HashMap<NodeId, Node>,
    root: NodeId,
    focus: NodeId,
}

impl Told {
    /// Takes `update` and checks what every tree has to keep.
    fn of(update: TreeUpdate) -> Self {
        let count = update.nodes.len();
        let nodes: HashMap<NodeId, Node> = update.nodes.into_iter().collect();
        assert_eq!(nodes.len(), count, "every id is told once");
        let root = update.tree.expect("the whole tree is told").root;
        let mut reached = HashSet::new();
        let mut open = vec![root];
        while let Some(id) = open.pop() {
            assert!(reached.insert(id), "{id:?} has one parent");
            open.extend(nodes[&id].children());
        }
        assert_eq!(reached.len(), count, "every node hangs in the tree");
        assert!(reached.contains(&update.focus), "the focus is in the tree");
        let told = Self {
            nodes,
            root,
            focus: update.focus,
        };
        for node in told.nodes.values() {
            let named = node.label().is_some_and(|label| !label.trim().is_empty());
            assert!(
                named || matches!(node.role(), Role::Label | Role::TextRun | Role::Group),
                "{node:?} has a name"
            );
        }
        told
    }

    /// Every node in the order it is read, below what it is in.
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut open = vec![(self.root, 0)];
        while let Some((id, depth)) = open.pop() {
            let node = &self.nodes[&id];
            lines.push(format!(
                "{:depth$}{:?} {:?} {:?}",
                "",
                node.role(),
                node.label().unwrap_or_default(),
                node.value()
                    .or_else(|| node.description())
                    .unwrap_or_default()
            ));
            open.extend(node.children().iter().rev().map(|id| (*id, depth + 2)));
        }
        lines
    }

    fn all(&self, role: Role, name: &str) -> Vec<(NodeId, &Node)> {
        self.nodes
            .iter()
            .filter(|(_, node)| node.role() == role && node.label() == Some(name))
            .map(|(id, node)| (*id, node))
            .collect()
    }

    /// The one `role` called `name`.
    #[track_caller]
    fn one(&self, role: Role, name: &str) -> (NodeId, &Node) {
        let all = self.all(role, name);
        assert_eq!(all.len(), 1, "one {role:?} {name} in {:#?}", self.lines());
        all[0]
    }

    /// The names in the area `role` called `name`.
    #[track_caller]
    fn inside(&self, role: Role, name: &str) -> Vec<&str> {
        let (_, area) = self.one(role, name);
        area.children()
            .iter()
            .filter_map(|id| self.nodes[id].label())
            .collect()
    }

    fn take(self, role: Role, name: &str) -> (NodeId, Node) {
        let (id, node) = self.one(role, name);
        (id, node.clone())
    }

    /// What the row `name` of a list says beside its name.
    #[track_caller]
    fn row(&self, name: &str) -> &str {
        let (_, row) = self.one(Role::ListItem, name);
        row.description().unwrap_or_default()
    }

    fn focused(&self) -> (Role, &str) {
        let node = &self.nodes[&self.focus];
        (node.role(), node.label().unwrap_or_default())
    }
}

fn told(shell: &mut ShellHarness) -> Told {
    Told::of(shell.told())
}

#[test]
fn nothing_is_told_until_a_screen_reader_asks() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    assert_eq!(shell.told().nodes.len(), 1);
    shell.ask_as_reader();
    assert!(told(&mut shell).nodes.len() > 20);
}

#[test]
fn a_document_is_told_by_its_areas() {
    let _serial = serial();
    let mut shell = read("Part");
    let told = told(&mut shell);
    let tools = told.inside(Role::Toolbar, "Tools");
    for tool in ["Undo", "Select", "Sketch", "Extrude"] {
        assert!(tools.contains(&tool), "{tool} in {tools:?}");
    }
    let (_, undo) = told.one(Role::Button, "Undo");
    assert!(undo.is_disabled() && !undo.supports_action(Action::Click));
    let (_, select) = told.one(Role::Button, "Select");
    assert_eq!(select.toggled(), Some(Toggled::True));
    let (_, revolve) = told.one(Role::Button, "Revolve");
    assert_eq!(revolve.toggled(), None);
    assert!(revolve.supports_action(Action::Click));
    // The title of a panel is its name and isn't told again beside the arrow folding it.
    assert_eq!(told.inside(Role::Group, "Parts"), ["Parts", "Part 1"]);
    let design = told.inside(Role::Group, "Design");
    assert_eq!(design, ["Design", "Sketch 1", "Extrude 1"]);
    let (_, redo) = told.one(Role::Button, "Redo");
    assert_eq!(redo.description(), Some("Nothing to redo"));
    assert_eq!(told.row("thickness"), "8 mm");
    let tabs = told.inside(Role::TabList, "Documents");
    assert_eq!(tabs[0], "Projects");
    assert_eq!(told.focused(), (Role::Window, "Hinagata"));
}

#[test]
fn a_tab_can_be_closed() {
    let _serial = serial();
    let mut shell = read("Part");
    let before = told(&mut shell);
    let close: Vec<_> = before
        .nodes
        .iter()
        .filter(|(_, node)| node.label().is_some_and(|name| name.starts_with("Close ")))
        .collect();
    assert_eq!(close.len(), 1, "{:#?}", before.lines());
    let (id, node) = close[0];
    let name = node.label().expect("found by its name")["Close ".len()..].to_owned();
    assert_eq!(node.role(), Role::Button);
    assert_eq!(before.one(Role::Tab, &name).1.is_selected(), Some(true));
    shell.act(*id, true);
    assert_eq!(shell.tab_kind(), None);
    assert!(told(&mut shell).all(Role::Tab, &name).is_empty());
}

#[test]
fn a_dialog_is_told_with_its_values() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("add:extrude");
    let told = told(&mut shell);
    assert_eq!(told.focused(), (Role::Dialog, "Extrude 2"));
    let (_, depth) = told.one(Role::NumberInput, "Depth");
    assert_eq!(depth.value(), Some("20 mm"));
    let run = &told.nodes[&depth.children()[0]];
    assert_eq!((run.role(), run.value()), (Role::TextRun, Some("20 mm")));
    assert_eq!(run.character_lengths(), [1; 5]);
    assert_eq!(run.word_starts(), [0, 3]);
    let (_, distance) = told.one(Role::RadioButton, "Distance");
    assert_eq!(distance.toggled(), Some(Toggled::True));
    let (_, all) = told.one(Role::RadioButton, "All");
    assert_eq!(all.toggled(), Some(Toggled::False));
}

#[test]
fn a_pressed_control_acts_and_gets_the_ring() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("add:combine");
    let (keep, node) = told(&mut shell).take(Role::CheckBox, "Keep the other bodies too");
    assert_eq!(node.toggled(), Some(Toggled::False));
    shell.act(keep, true);
    let after = told(&mut shell);
    assert_eq!(after.nodes[&keep].toggled(), Some(Toggled::True));
    assert_eq!(after.focus, keep);
    assert_eq!(
        shell.ui_ring().as_deref(),
        Some("Keep the other bodies too")
    );
    let (cancel, _) = after.one(Role::Button, "Cancel");
    shell.act(cancel, false);
    assert_eq!(told(&mut shell).focused(), (Role::Button, "Cancel"));
    shell.act(cancel, true);
    let closed = told(&mut shell);
    assert!(closed
        .nodes
        .values()
        .all(|node| node.role() != Role::Dialog));
}

#[test]
fn a_pressed_number_opens_with_its_text_selected() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("add:extrude");
    let (depth, _) = told(&mut shell).take(Role::NumberInput, "Depth");
    shell.act(depth, true);
    let open = told(&mut shell);
    assert_eq!(open.focus, depth, "its id stays the same");
    assert_eq!(shell.ui_ring(), None, "it has the caret");
    shell.ui_key("7");
    let typed = told(&mut shell);
    assert_eq!(typed.focus, depth);
    assert_eq!(typed.nodes[&depth].value(), Some("7 mm"));
}

#[test]
fn only_the_question_over_a_page_is_told() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("row:0");
    shell.ui_key("Delete");
    let asked = told(&mut shell);
    let modal = asked
        .nodes
        .values()
        .filter(|node| node.role() == Role::Dialog)
        .collect::<Vec<_>>();
    assert!(matches!(modal[..], [dialog] if dialog.is_modal()));
    assert_eq!(asked.focused().0, Role::Dialog);
    assert!(asked.all(Role::Button, "Select").is_empty());
    let (cancel, _) = asked.one(Role::Button, "Cancel");
    shell.act(cancel, true);
    let after = told(&mut shell);
    assert!(after.all(Role::Button, "Cancel").is_empty());
    after.one(Role::Button, "Select");
}

#[test]
fn every_dialog_and_page_is_told_whole() {
    let _serial = serial();
    let mut part = read("Part");
    for kind in [
        "sketch", "extrude", "fillet", "chamfer", "hole", "datum", "shell", "revolve", "sweep",
        "loft", "coil", "pattern", "move", "combine",
    ] {
        part.workspace_msg(&format!("add:{kind}"));
        let told = told(&mut part);
        assert_eq!(told.focused().0, Role::Dialog, "{kind}");
        part.workspace_msg("cancel");
    }
    let mut assembly = read("Assembly");
    let page = told(&mut assembly);
    // Its tip follows, which says the name and the material.
    let row = page.row("Untitled 1");
    assert!(row.starts_with("from Untitled 1, grounded, "), "{row}");
    assert_eq!(page.row("Revolute 1"), "Untitled 1 (2) turns on Untitled 1");
    let (_, ground) = page.one(Role::Button, "Ground");
    let told_of_ground = ground.description().expect("a greyed tool says why");
    assert!(
        told_of_ground.starts_with("Select a part to ground it. Ground (G). "),
        "{told_of_ground}"
    );
    assembly.workspace_msg("add:insert");
    let insert = told(&mut assembly);
    assert_eq!(insert.focused(), (Role::TextInput, "Filter documents"));
    let refused = "An assembly can't be placed in itself";
    assert_eq!(insert.row("Untitled 2"), refused);
    assembly.msg("home");
    let home = told(&mut assembly);
    home.one(Role::TextInput, "Search");
    home.one(Role::Button, "+ New document");
    let document = home.row("Untitled 1");
    assert!(document.starts_with("edited "), "{document}");
}

#[test]
fn a_menu_is_told_alone_with_what_is_on() {
    let _serial = serial();
    let mut shell = read("Part");
    let (view, _) = told(&mut shell).take(Role::Button, "View");
    shell.act(view, true);
    let menu = told(&mut shell);
    assert_eq!(menu.focused(), (Role::MenuItem, "Home view"));
    assert!(menu.all(Role::Toolbar, "Tools").is_empty());
    let (orthographic, node) = menu.one(Role::MenuItemCheckBox, "Orthographic");
    assert_eq!(node.toggled(), Some(Toggled::False));
    menu.one(Role::MenuItem, "Fit");
    shell.act(orthographic, true);
    shell.settle();
    let after = told(&mut shell);
    after.one(Role::Toolbar, "Tools");
}

/// The alerts of `told`, each with whether it is said as it appears.
fn alerts(told: &Told, text: &str) -> Vec<(NodeId, bool)> {
    let texts = told.nodes.iter().filter(|(_, node)| {
        node.role() == Role::Label && node.value().is_some_and(|value| value.contains(text))
    });
    texts
        .map(|(id, node)| (*id, node.live() == Some(Live::Polite)))
        .collect()
}

#[test]
fn a_notice_is_said_once_while_it_stays() {
    let _serial = serial();
    let mut shell = read("Part");
    let text = "Nothing to undo";
    assert!(alerts(&told(&mut shell), text).is_empty());
    shell.show_notice(text);
    let said = alerts(&told(&mut shell), text);
    assert!(matches!(said[..], [(_, true)]), "{said:?}");
    assert_eq!(alerts(&told(&mut shell), text), said, "the same node stays");

    // A menu over the page hides it, and it comes back without a word.
    let (view, _) = told(&mut shell).take(Role::Button, "View");
    shell.act(view, true);
    assert!(alerts(&told(&mut shell), text).is_empty());
    shell.ui_key("Escape");
    let back = alerts(&told(&mut shell), text);
    assert!(matches!(back[..], [(_, false)]), "{back:?}");

    shell.end_notice();
    assert!(alerts(&told(&mut shell), text).is_empty());
    shell.show_notice(text);
    let again = alerts(&told(&mut shell), text);
    assert!(matches!(again[..], [(_, true)]), "{again:?}");
}

#[test]
fn an_error_in_a_dialog_is_said_once_typing_ends() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("add:extrude");
    let (depth, _) = told(&mut shell).take(Role::NumberInput, "Depth");
    shell.act(depth, true);
    let error = "Enter a length other than 0";
    shell.ui_key("0");
    let typing = told(&mut shell);
    assert_eq!(typing.nodes[&depth].value(), Some("0 mm"));
    assert!(alerts(&typing, error).is_empty(), "typing may go on");
    shell.ui_key("Tab");
    let said = alerts(&told(&mut shell), error);
    assert!(matches!(said[..], [(_, true)]), "{said:?}");
    assert_eq!(alerts(&told(&mut shell), error), said);
}

#[test]
fn a_row_being_renamed_is_told_as_its_field() {
    let _serial = serial();
    for (kind, start, name) in [
        ("Part", "rename:0", "Sketch 1"),
        ("Part", "partrename:0", "Part 1"),
        ("Assembly", "partrename:0", "Untitled 1"),
        ("Assembly", "jointrename:0", "Revolute 1"),
    ] {
        let mut shell = read(kind);
        shell.ui_frame();
        shell.workspace_msg(start);
        let before = told(&mut shell);
        assert_eq!(before.focused(), (Role::TextInput, "Name"), "{start}");
        assert_eq!(before.nodes[&before.focus].value(), Some(name));
        shell.ui_key("7");
        let typed = told(&mut shell);
        assert_eq!(typed.focus, before.focus, "its id stays the same");
        let value = typed.nodes[&typed.focus].value().expect("a field has one");
        assert!(value.contains('7'), "{value}");
        shell.ui_key("Enter");
        assert!(told(&mut shell).all(Role::TextInput, "Name").is_empty());
    }
}

#[test]
fn a_row_tells_its_state() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("parthide:0");
    assert_eq!(told(&mut shell).row("Part 1"), "hidden, No material");
    shell.workspace_msg("edit:0");
    shell.settle_builds();
    let behind = told(&mut shell).row("Extrude 1").to_owned();
    assert_eq!(behind, "rolled back, Finish or cancel Sketch 1 first");
    shell.workspace_msg("cancel");
    shell.workspace_msg("suppress:0");
    shell.settle_builds();
    let failed = told(&mut shell);
    assert_eq!(failed.row("Sketch 1"), "suppressed");
    assert_eq!(failed.row("Extrude 1"), "failed, Sketch 1 is suppressed.");
}

#[test]
fn the_overlaps_and_the_parameters_around_a_part_are_told() {
    let _serial = serial();
    let mut shell = read("Assembly");
    shell.workspace_msg("addparam:gap=5");
    shell.ui_key("Escape");
    // Over the first one.
    shell.workspace_msg("insertsrc:0");
    shell.settle();
    let (position, _) = told(&mut shell).take(Role::Button, "Position");
    shell.act(position, true);
    let (x, _) = told(&mut shell).take(Role::NumberInput, "X");
    shell.act(x, true);
    shell.ui_key("5");
    shell.ui_key("Tab");
    shell.workspace_msg("accept");
    shell.settle();
    let row = told(&mut shell).row("Untitled 1 (3)").to_owned();
    assert!(row.starts_with("from Untitled 1, free, "), "{row}");
    shell.workspace_msg("interference");
    shell.settle();
    let overlap = told(&mut shell);
    let volume = overlap.row("Untitled 1 and Untitled 1 (3)");
    assert!(volume.ends_with(" mm\u{b3}"), "{volume}");
    shell.workspace_msg("interference");
    // Only a part made in the Assembly reads its parameters.
    shell.workspace_msg("newpart");
    shell.settle();
    let inside = told(&mut shell);
    assert_eq!(inside.row("gap"), "5 mm");
}

#[test]
fn the_scale_of_another_screen_and_of_the_interface_is_told() {
    let _serial = serial();
    let mut shell = read("Part");
    let before = shell.told();
    shell.event(&iced::Event::Window(iced::window::Event::Rescaled(2.0)));
    let after = shell.told();
    let scale = |update: &TreeUpdate| update.nodes[0].1.transform().map(|t| t.as_coeffs()[0]);
    assert_eq!((scale(&before), scale(&after)), (Some(1.0), Some(2.0)));

    // Places are pixels of the page, which the size of the interface draws larger too.
    shell.msg("interfacesize:150");
    assert_eq!(scale(&shell.told()), Some(3.0));
}

#[test]
fn a_change_of_history_is_told() {
    let _serial = serial();
    let mut shell = read("Part");
    shell.workspace_msg("suppress:0");
    shell.settle();
    shell.msg("history");
    let lines = told(&mut shell).lines();
    let tells = |text: &str| lines.iter().any(|line| line.contains(text));
    assert!(
        tells("Suppressed Sketch 1") && tells("Read only · Present"),
        "{lines:#?}"
    );
}
