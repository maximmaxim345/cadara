//! The goals of the tool search and their card (`docs/specs/goals.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const DESKTOP: (f32, f32) = (1280.0, 800.0);
const PHONE: (f32, f32) = (390.0, 844.0);

/// A window with a new, empty document that `msg` creates.
fn open((width, height): (f32, f32), msg: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    shell.msg(msg);
    shell.settle_page();
    shell
}

/// Sends each of `msgs` to the document and draws the page after it.
fn play(shell: &mut ShellHarness, msgs: &[&str]) {
    for msg in msgs {
        shell.workspace_msg(msg);
        shell.settle_page();
    }
}

/// Sends each of `msgs` to the shell and draws the page after it.
fn ask(shell: &mut ShellHarness, msgs: &[&str]) {
    for msg in msgs {
        shell.msg(msg);
        shell.settle_page();
    }
}

/// Makes a box in the part on screen.
fn add_box(shell: &mut ShellHarness) {
    play(shell, &["add:sketch", "plane:xy", "tool:rect"]);
    for (x, y) in [(0.0, 0.0), (60.0, 40.0)] {
        let corner = shell.sketch_point(x, y);
        shell.page_click(corner);
    }
    play(shell, &["finish", "add:extrude", "value:20", "accept"]);
    shell.settle_builds();
    shell.settle_page();
}

fn titles(found: &[String]) -> Vec<&str> {
    found.iter().map(String::as_str).collect()
}

#[test]
fn every_goal_names_tools_of_its_kind_of_document() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    let kind = part.tab_kind();
    let mut part_tools: BTreeSet<_> = part.tool_names().into_iter().collect();
    play(&mut part, &["add:sketch", "plane:xy"]);
    part_tools.extend(part.tool_names());
    let assembly = open(DESKTOP, "newassembly");
    // `New part` and `Edit in place` open the tools of a Part inside the Assembly.
    let own: BTreeSet<_> = assembly.tool_names().into_iter().collect();
    let assembly_tools: BTreeSet<_> = own.union(&part_tools).cloned().collect();
    for goal in ShellHarness::goals() {
        let known = |name: &String| match goal.kind {
            Some(of) if Some(of.label()) == kind => part_tools.contains(name),
            Some(_) if goal.tools.iter().any(|tool| tool == "New part") => {
                assembly_tools.contains(name)
            }
            Some(_) => own.contains(name),
            None => part_tools.contains(name) && own.contains(name),
        };
        let unknown: Vec<_> = goal.tools.iter().filter(|name| !known(name)).collect();
        assert!(unknown.is_empty(), "`{}` names {unknown:?}", goal.title);
        let named = goal.tools.len() + goal.others.len();
        assert!(named > 0, "`{}` names nothing to press", goal.title);
    }
}

#[test]
fn every_goal_has_a_title_of_its_own_and_two_to_five_steps() {
    let mut titles = BTreeSet::new();
    for goal in ShellHarness::goals() {
        assert!((2..=5).contains(&goal.steps), "`{}`", goal.title);
        assert!(titles.insert(goal.title.to_lowercase()), "`{}`", goal.title);
    }
}

#[test]
fn a_newcomers_words_find_the_goal_first() {
    let _serial = serial();
    let part = open(DESKTOP, "newdoc");
    for (words, title) in [
        ("make a lid", "Make a lid for a box"),
        ("nut", "Sink a nut into a part"),
        ("print", "Print a part"),
        ("collide", "Check whether parts collide"),
        ("round corner", "Round an edge or a corner"),
        ("make two parts fit", "Make two parts fit into each other"),
        ("change a size later", "Change a size later"),
        ("How do I make a spring?", "Make a spring"),
        ("holes in a circle", "Repeat a hole around a circle"),
        ("engrave", "Put text on a part"),
        ("raised letters", "Put text on a part"),
        ("blueprint sheet", "Make a drawing with sizes on paper"),
        ("save a file", "Save a file for another program"),
        ("laser cutter", "Save a file for another program"),
    ] {
        let found = part.found_goals(words);
        assert_eq!(titles(&found).first(), Some(&title), "{words}: {found:?}");
    }
    let assembly = open(DESKTOP, "newassembly");
    let found = assembly.found_goals("sheet");
    assert_eq!(
        titles(&found).first(),
        Some(&"Make a drawing with sizes on paper")
    );
    let found = part.found_goals("drawing");
    assert!(titles(&found).contains(&"Turn a sketch into a solid"));
    let found = part.found_goals("planar");
    assert!(!titles(&found).contains(&"Make a drawing with sizes on paper"));
    assert_eq!(part.found_goals("xyzzy"), Vec::<String>::new());
    assert_eq!(part.found_goals(""), Vec::<String>::new());
}

/// A tool made for a goal saves the sketch or the numbers it took before.
#[test]
fn a_goal_teaches_the_tool_made_for_it() {
    let goals = ShellHarness::goals();
    for (title, tool, button) in [
        ("Make a lid for a box", "Lid", "Snap fit"),
        ("Drill a hole for a screw", "Hole", "Countersink"),
        ("Sink a nut into a part", "Hole", "Hexagon"),
        ("Make two parts fit into each other", "Combine", "Subtract"),
        ("Make a tube or a bent rod", "Sweep", "Round"),
    ] {
        let goal = goals.iter().find(|goal| goal.title == title);
        let goal = goal.unwrap_or_else(|| panic!("no goal `{title}`"));
        assert!(goal.tools.iter().any(|name| name == tool), "{goal:?}");
        assert!(goal.others.iter().any(|name| name == button), "{goal:?}");
        let sketches = goal.tools.iter().any(|name| name == "Sketch");
        assert_eq!(sketches, tool == "Sweep", "{goal:?}");
    }
}

#[test]
fn small_words_alone_find_no_goal() {
    let _serial = serial();
    let part = open(DESKTOP, "newdoc");
    for words in ["a", "how do I", "make two"] {
        assert_eq!(part.found_goals(words), Vec::<String>::new(), "{words}");
    }
}

#[test]
fn enter_runs_the_tool_with_the_typed_name_above_the_goals() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(&mut part, &["toolsearch", "toolsearch:type:hole"]);
    let rows = part.search_rows();
    let goal = |row: &(String, bool, bool)| row.1;
    assert_eq!(rows[0].0, "Hole", "{rows:?}");
    let place = |name: &str| rows.iter().position(|(row, ..)| row == name).unwrap();
    assert!(goal(&rows[1]), "{rows:?}");
    assert!(place("Drill a hole for a screw") < place("Offset face"));
    // Without a solid no Hole can run, so Enter opens the first goal.
    ask(&mut part, &["toolsearch:run"]);
    assert!(part.goal().contains("hole"), "{}", part.goal());
    ask(&mut part, &["goal:close"]);
    add_box(&mut part);
    ask(&mut part, &["toolsearch", "toolsearch:type:hole"]);
    let rows = part.search_rows();
    assert_eq!(rows[0], ("Hole".to_owned(), false, true), "{rows:?}");
    ask(&mut part, &["toolsearch:run"]);
    assert_eq!(part.goal(), "none");
    assert!(part.shows_text("Countersink"));
}

#[test]
fn a_tool_or_guide_called_like_the_text_comes_before_tools_with_the_text_in_a_search_word() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    let type_text = |part: &mut ShellHarness, text: &str| {
        part.page_key("Space");
        part.page_type(text);
        part.search_rows()
    };
    let rows = type_text(&mut part, "text");
    assert_eq!(rows[0].0, "Put text on a part", "{rows:?}");
    assert!(rows[0].2, "{rows:?}");
    assert!(rows.iter().any(|row| row.0 == "App settings"), "{rows:?}");
    assert!(part.shows_text("Other tools"));
    part.page_key("Enter");
    let open = part.goal();
    assert!(open.starts_with("\"Put text on a part\""), "{open}");
    ask(&mut part, &["goal:close"]);

    // People who know the tools find them by the name another program has.
    add_box(&mut part);
    ask(&mut part, &["escape"]);
    for (typed, tool) in [("round", "Fillet"), ("rou", "Fillet"), ("drill", "Hole")] {
        let rows = type_text(&mut part, typed);
        assert_eq!(rows[0], (tool.to_owned(), false, true), "{typed}: {rows:?}");
        part.page_key("Escape");
    }

    play(&mut part, &["add:sketch", "plane:xy"]);
    let rows = type_text(&mut part, "text");
    let names: Vec<&str> = rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(names[..2], ["Text", "Put text on a part"], "{rows:?}");
    assert!(rows[0].2, "{rows:?}");
}

/// Takes the names out of `wanted` that get a ring on the page.
fn ring(shell: &mut ShellHarness, wanted: &mut BTreeSet<String>) {
    let shown = shell.texts();
    wanted.retain(|name| {
        if !shown.contains(name) {
            return true;
        }
        ask(shell, &[&format!("goal:show:{name}")]);
        shell.goal_ring().is_none()
    });
}

/// Every name a goal of `kind` or of either kind puts in brackets.
fn names_of(kind: Option<&str>) -> BTreeSet<String> {
    let goals = ShellHarness::goals().into_iter();
    goals
        .filter(|goal| goal.kind.is_none_or(|of| Some(of.label()) == kind))
        .flat_map(|goal| goal.tools.into_iter().chain(goal.others))
        .collect()
}

#[test]
fn every_name_in_the_goals_gets_a_ring_where_it_is_used() {
    let _serial = serial();
    every_name_gets_a_ring(DESKTOP);
}

#[test]
fn every_name_in_the_goals_gets_a_ring_on_a_phone() {
    let _serial = serial();
    every_name_gets_a_ring(PHONE);
}

/// Asks for the names in the tool gallery and in the drawer, where a phone shows most of them.
fn ring_put_away(shell: &mut ShellHarness, wanted: &mut BTreeSet<String>) {
    // Asking for a name before may have opened either.
    ask(shell, &["gallery:close", "gallery"]);
    ring(shell, wanted);
    ask(shell, &["gallery:close"]);
    if !shell.panels_shown() {
        ask(shell, &["drawer"]);
    }
    ring(shell, wanted);
    ask(shell, &["drawer"]);
}

/// Opens what the goals tell the user to open in a window of `size` and asks for each name there.
fn every_name_gets_a_ring(size: (f32, f32)) {
    let mut first: BTreeSet<_> = ShellHarness::first_names().into_iter().collect();
    let any = "goal:open:Measure a distance";

    let mut part = open(size, "newdoc");
    let mut wanted = names_of(part.tab_kind());
    wanted.append(&mut first);
    if size == PHONE {
        // The steps of a phone call the page by its name alone.
        wanted.remove("Projects");
    }
    ask(&mut part, &[any]);
    ring(&mut part, &mut wanted);
    if size == PHONE {
        ring_put_away(&mut part, &mut wanted);
    } else {
        // It lists the tools the row has no room for.
        ask(&mut part, &["gallery"]);
        ring(&mut part, &mut wanted);
        ask(&mut part, &["gallery:close"]);
    }
    play(&mut part, &["measure"]);
    ring(&mut part, &mut wanted);
    play(&mut part, &["measure"]);
    play(&mut part, &["add:sketch", "plane:xy"]);
    ring(&mut part, &mut wanted);
    ask(&mut part, &["gallery"]);
    // The gallery shows the variants of a tool.
    ring(&mut part, &mut wanted);
    ask(&mut part, &["gallery:close"]);
    for tool in ["tool:project", "tool:circle"] {
        play(&mut part, &[tool]);
        ring(&mut part, &mut wanted);
    }
    for (x, y) in [(0.0, 0.0), (5.0, 0.0)] {
        let at = part.sketch_point(x, y);
        part.page_click(at);
    }
    // A closed shape brings Finish and extrude.
    ring(&mut part, &mut wanted);
    play(&mut part, &["cancel"]);
    add_box(&mut part);
    ask(&mut part, &["title_menu"]);
    ring(&mut part, &mut wanted);
    ask(&mut part, &["escape"]);
    // A second body, so Combine opens.
    play(
        &mut part,
        &["add:coil", "axis:z", "emode:newbody", "accept"],
    );
    part.settle_builds();
    for dialog in [
        "extrude", "hole", "pattern", "combine", "datum", "lid", "sweep",
    ] {
        play(&mut part, &[&format!("add:{dialog}")]);
        ring(&mut part, &mut wanted);
        if dialog == "sweep" {
            play(&mut part, &["sweepprofile:round"]);
            ring(&mut part, &mut wanted);
        }
        if dialog == "pattern" {
            play(&mut part, &["ptype:mirror"]);
            ring(&mut part, &mut wanted);
        }
        play(&mut part, &["cancel"]);
    }
    for dialog in ["export", "print"] {
        play(&mut part, &[dialog]);
        ring(&mut part, &mut wanted);
        play(&mut part, &["cancel"]);
    }
    // The Part's names a later Assembly has to show.
    let of_assembly = ["Insert"].map(String::from);
    wanted.retain(|name| !of_assembly.contains(name));
    assert_eq!(wanted, BTreeSet::new(), "the page of a Part shows none");

    let mut assembly = part;
    ask(&mut assembly, &["newassembly"]);
    let mut wanted = names_of(assembly.tab_kind());
    // The tools of the part it edits in place, which the Part above has shown.
    wanted.retain(|name| !["Sketch", "Finish and extrude"].contains(&name.as_str()));
    wanted.extend(of_assembly);
    ring(&mut assembly, &mut wanted);
    for _ in 0..2 {
        play(&mut assembly, &["insertsrc:0"]);
        ring(&mut assembly, &mut wanted);
        play(&mut assembly, &["accept"]);
    }
    assembly.settle_builds();
    if size == PHONE {
        ring_put_away(&mut assembly, &mut wanted);
    }
    play(&mut assembly, &["part:1"]);
    ring(&mut assembly, &mut wanted);
    ask(&mut assembly, &["gallery:more"]);
    ring(&mut assembly, &mut wanted);
    ask(&mut assembly, &["gallery:close"]);
    ask(&mut assembly, &["title_menu"]);
    ring(&mut assembly, &mut wanted);
    ask(&mut assembly, &["escape"]);
    for dialog in ["add:joint", "section", "export", "print"] {
        play(&mut assembly, &[dialog]);
        ring(&mut assembly, &mut wanted);
        play(&mut assembly, &["cancel"]);
    }
    assert_eq!(
        wanted,
        BTreeSet::new(),
        "the page of an Assembly shows none"
    );
}

#[test]
fn printing_leads_to_3d_print_and_without_a_printer_to_export() {
    let goals = ShellHarness::goals();
    let print = goals.iter().find(|goal| goal.title == "Print a part");
    let tools = &print.expect("the goal is there").tools;
    assert_eq!(tools[0], "3D print", "{tools:?}");
    assert!(tools.iter().any(|tool| tool == "Export"), "{tools:?}");
}

#[test]
fn a_goal_says_what_comes_before_its_first_step() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(&mut part, &["goal:open:Make a hollow box"]);
    assert_eq!(part.goal(), "\"Make a hollow box\", first MakeSolid");
    play(&mut part, &["add:sketch", "plane:xy"]);
    assert!(
        part.goal().ends_with("first LeaveSketch"),
        "{}",
        part.goal()
    );
    play(&mut part, &["cancel"]);
    add_box(&mut part);
    assert_eq!(part.goal(), "\"Make a hollow box\"");
    // Its own dialog doesn't bring the line back.
    play(&mut part, &["add:shell"]);
    assert_eq!(part.goal(), "\"Make a hollow box\"");
}

#[test]
fn a_sketch_that_waits_for_its_plane_is_no_dialog_to_accept() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut part = open(size, "newdoc");
        play(&mut part, &["add:sketch"]);
        // The first step of this goal is under way.
        ask(&mut part, &["goal:open:Turn a sketch into a solid"]);
        assert_eq!(part.goal(), "\"Turn a sketch into a solid\"");
        ask(&mut part, &["goal:open:Set an exact length in a sketch"]);
        assert!(part.goal().ends_with("first PickPlane"), "{}", part.goal());
        ask(&mut part, &["goal:open:Make a spring", "goal:show:Done"]);
        assert!(part.goal().contains("first EndSketch"), "{}", part.goal());
        let done = part.goal_ring().expect("a ring around Done");
        part.page_click(done.center());
        assert_eq!(part.goal(), "\"Make a spring\"");
    }
}

#[test]
fn the_fit_guide_closes_move_before_combine() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    add_box(&mut part);
    play(
        &mut part,
        &["add:coil", "axis:z", "emode:newbody", "accept"],
    );
    part.settle_builds();
    ask(&mut part, &["goal:open:Make two parts fit into each other"]);
    play(&mut part, &["view:top", "fit", "add:move"]);
    part.page_click(part.world_point([40.0, 25.0, 20.0]));
    play(&mut part, &["value:x=5", "accept"]);
    part.settle_builds();
    ask(&mut part, &["goal:show:Combine"]);
    let combine = part.goal_ring().expect("the Combine tool");
    part.page_click(combine.center());
    assert!(part.shows_text("Subtract"));
}

#[test]
fn a_goal_for_two_bodies_or_two_parts_says_what_is_missing() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    let title = "\"Join two bodies into one\"";
    ask(&mut part, &["goal:open:Join two bodies into one"]);
    assert_eq!(part.goal(), format!("{title}, first MakeSolid"));
    add_box(&mut part);
    assert_eq!(part.goal(), format!("{title}, first SecondBody"));
    play(
        &mut part,
        &["add:coil", "axis:z", "emode:newbody", "accept"],
    );
    part.settle_builds();
    part.settle_page();
    assert_eq!(part.goal(), title);

    let title = "\"Make a hinge that turns\"";
    ask(
        &mut part,
        &["newassembly", "goal:open:Make a hinge that turns"],
    );
    for _ in 0..2 {
        assert_eq!(part.goal(), format!("{title}, first PlaceParts"));
        play(&mut part, &["insertsrc:0", "accept"]);
        part.settle_builds();
        part.settle_page();
    }
    assert_eq!(part.goal(), title);
}

#[test]
fn a_goal_of_an_assembly_is_found_in_a_part_and_sends_there() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    let found = part.found_goals("hinge");
    assert_eq!(titles(&found), ["Make a hinge that turns"]);
    ask(&mut part, &["goal:open:Make a hinge that turns"]);
    assert!(part.goal().ends_with("first OpenAssembly"));
}

#[test]
fn a_tool_in_the_card_gets_the_ring_and_a_press_ends_it() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    add_box(&mut part);
    ask(
        &mut part,
        &["goal:open:Make a hollow box", "goal:show:Shell"],
    );
    let ring = part.goal_ring().expect("a ring around Shell");
    assert!(ring.contains(part.text_bounds("Shell").expect("the tool").center()));
    part.page_click(ring.center());
    assert_eq!(part.goal(), "\"Make a hollow box\"");
    assert!(part.shows_text("Thickness"));
}

#[test]
fn a_tool_is_not_taken_for_a_field_of_the_same_name() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(
        &mut part,
        &["goal:open:Draw at another height or on a slope"],
    );
    play(&mut part, &["add:datum"]);
    // The dialog has a title `Datum`, the toolbar the tool.
    ask(&mut part, &["goal:show:Datum"]);
    let ring = part.goal_ring().expect("a ring around the tool");
    assert!(ring.y < 90.0, "{ring:?}");
}

#[test]
fn a_name_that_is_not_on_the_page_says_so() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(
        &mut part,
        &["goal:open:Turn a sketch into a solid", "goal:show:Accept"],
    );
    let goal = part.goal();
    assert!(goal.ends_with("Accept is not on the page"), "{goal}");
    // The line goes once Accept comes up.
    play(&mut part, &["add:coil"]);
    assert_eq!(part.goal(), "\"Turn a sketch into a solid\"");
}

#[test]
fn the_other_kind_of_document_brings_the_line_about_it_back() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    add_box(&mut part);
    let title = "\"Drill a hole for a screw\"";
    ask(&mut part, &["goal:open:Drill a hole for a screw"]);
    assert_eq!(part.goal(), title);
    ask(&mut part, &["newassembly", "goal:show:Hole"]);
    assert_eq!(part.goal(), format!("{title}, first OpenPart"));
    // Back in the part it goes, also while a dialog is open.
    ask(&mut part, &["tab:1"]);
    play(&mut part, &["add:hole"]);
    assert_eq!(part.goal(), title);
}

#[test]
fn the_projects_tab_gets_the_ring() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(
        &mut part,
        &["goal:open:Make a hinge that turns", "goal:show:Projects"],
    );
    let ring = part.goal_ring().expect("a ring around the tab");
    assert!(ring.x < 100.0 && ring.y < 40.0, "{ring:?}");
}

#[test]
fn a_button_comes_before_the_field_of_the_same_name() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(
        &mut part,
        &["goal:open:Draw at another height or on a slope"],
    );
    play(&mut part, &["add:datum"]);
    ask(&mut part, &["goal:show:Angle"]);
    let button = part.goal_ring().expect("a ring around the button");
    part.page_click(button.center());
    ask(&mut part, &["goal:show:Angle"]);
    assert_eq!(part.goal_ring(), Some(button));
}

#[test]
fn a_variant_of_a_tool_gets_its_ring_in_the_gallery() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut part = open(size, "newdoc");
        play(&mut part, &["add:sketch", "plane:xy"]);
        ask(
            &mut part,
            &[
                "goal:open:Center something or keep lines equal",
                "goal:show:Center rectangle",
            ],
        );
        part.settle_page();
        assert!(part.goal_ring().is_some(), "{}", part.goal());
        // Closing the gallery ends the ring.
        ask(&mut part, &["gallery:close"]);
        part.settle_page();
        assert!(!part.shows_text("Box select"));
        assert_eq!(part.goal_ring(), None);
        assert!(!part.goal().contains("not on the page"), "{}", part.goal());
        ask(&mut part, &["goal:show:Center rectangle"]);
        part.settle_page();
        let ring = part.goal_ring().expect("a ring in the gallery");
        part.page_click(ring.center());
        let armed = part.dump();
        assert!(
            armed.iter().any(|line| line.contains("CenterRectangle")),
            "{armed:?}"
        );
    }
}

#[test]
fn the_ring_leads_to_history_one_press_after_the_other() {
    let _serial = serial();
    let title = "Undo a mistake or see an older version";
    let compact = (820.0, 1180.0);
    // Whether `text` shows inside of `ring`, apart from the card.
    let beside = |shell: &mut ShellHarness, text: &str, ring: iced::Rectangle| {
        let texts = shell.texts_beside_card();
        let mut texts = texts.iter();
        texts.any(|(shown, at)| shown == text && ring.contains(at.center()))
    };
    for (size, panels) in [
        (DESKTOP, true),
        (DESKTOP, false),
        ((1100.0, 800.0), true),
        (compact, false),
        (PHONE, false),
    ] {
        let mut part = open(size, "newdoc");
        add_box(&mut part);
        if part.panels_shown() != panels {
            ask(&mut part, &["drawer"]);
        }
        ask(
            &mut part,
            &[&format!("goal:open:{title}"), "goal:show:History"],
        );
        if size != DESKTOP {
            if !panels {
                let button = part.goal_ring().expect("a ring around the panels button");
                assert!(
                    button.width < 60.0 && button.x < 40.0,
                    "{size:?} {button:?}"
                );
                part.page_tap(button.center());
                assert!(part.panels_shown());
            }
            let name = part.goal_ring().expect("a ring around the name");
            assert!(beside(&mut part, "Untitled 1", name), "{size:?} {name:?}");
            part.page_tap(name.center());
        }
        let entry = part.goal_ring().expect("a ring around the entry");
        assert!(beside(&mut part, "History", entry), "{size:?} {entry:?}");
        part.page_tap(entry.center());
        assert_eq!(part.goal_ring(), None);
        assert!(part.shows_text("Close History"), "{size:?}");
    }
}

#[test]
fn a_press_beside_the_way_ends_the_ring() {
    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    let title = "Undo a mistake or see an older version";
    ask(
        &mut part,
        &[&format!("goal:open:{title}"), "goal:show:History"],
    );
    assert!(part.goal_ring().is_some());
    part.page_tap(iced::Point::new(200.0, 500.0));
    assert_eq!(part.goal(), format!("{title:?}"));
}

#[test]
fn undo_on_a_phone_gets_the_ring_around_its_arrow() {
    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    add_box(&mut part);
    let title = "Undo a mistake or see an older version";
    ask(
        &mut part,
        &[&format!("goal:open:{title}"), "goal:show:Undo"],
    );
    let arrow = part.goal_ring().expect("a ring around the arrow");
    assert!(arrow.x > 260.0 && arrow.y > 770.0, "{arrow:?}");
    part.page_tap(arrow.center());
    assert_eq!(part.goal(), format!("{title:?}"));
}

#[test]
fn a_step_picked_in_the_drawer_goes_into_the_tool_of_the_next_line() {
    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    add_box(&mut part);
    ask(
        &mut part,
        &["goal:open:Repeat a hole in a row", "goal:show:Design"],
    );
    part.settle_page();
    assert!(part.panels_shown());
    let row = part.text_bounds("Extrude 1").expect("the row");
    part.page_tap(row.center());
    ask(&mut part, &["drawer"]);
    play(&mut part, &["add:pattern"]);
    assert!(part.shows_text("1 step"));
}

#[test]
fn a_phone_opens_what_the_named_control_lies_in() {
    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    add_box(&mut part);
    ask(
        &mut part,
        &["goal:open:Make a hollow box", "goal:show:Shell"],
    );
    part.settle_page();
    let ring = part.goal_ring().expect("a ring in the gallery");
    part.page_tap(ring.center());
    assert!(part.shows_text("Thickness"));
    play(&mut part, &["cancel"]);
    ask(
        &mut part,
        &[
            "goal:open:Use one size in many places",
            "goal:show:+_Parameter",
        ],
    );
    part.settle_page();
    assert!(part.panels_shown());
    assert!(part.goal_ring().is_some(), "{}", part.goal());
}

#[test]
fn the_card_never_covers_the_dialog() {
    let _serial = serial();
    let open_card = [DESKTOP, (1000.0, 700.0), (820.0, 1180.0)].map(|size| (size, false));
    for (size, folded) in open_card.into_iter().chain([(PHONE, true)]) {
        let mut part = open(size, "newdoc");
        add_box(&mut part);
        ask(&mut part, &["goal:open:Make a hollow box"]);
        play(&mut part, &["add:shell"]);
        let card = part.lesson_card().expect("the card stays");
        for text in ["Thickness", "Accept"] {
            let beside = part.texts_beside_card();
            let (_, at) = (beside.iter().find(|(shown, _)| shown == text))
                .unwrap_or_else(|| panic!("no `{text}` in the dialog"));
            assert!(!card.intersects(at), "{size:?} {text}: {card:?} {at:?}");
        }
        assert_eq!(card.height < 60.0, folded, "{size:?} {card:?}");
        let window = iced::Rectangle::with_size(size.into());
        assert_eq!(card.intersection(&window), Some(card), "{size:?}");
    }
}

/// Asserts that the card covers no text of the page and stays inside the window.
fn assert_card_is_clear(shell: &mut ShellHarness, size: (f32, f32), when: &str) {
    let card = shell.lesson_card().expect("the card shows");
    for (text, at) in shell.texts_beside_card() {
        assert!(
            !card.intersects(&at),
            "{when} at {size:?} the card at {card:?} covers `{text}` at {at:?}"
        );
    }
    let window = iced::Rectangle::with_size(size.into());
    let shown = card.intersection(&window).unwrap_or_default();
    assert!(
        (shown.area() - card.area()).abs() < 1.0,
        "{when} at {size:?} the card at {card:?} leaves the window"
    );
}

#[test]
fn the_card_leaves_the_hints_of_a_phone_readable() {
    let _serial = serial();
    for size in [PHONE, (844.0, 390.0), (667.0, 375.0)] {
        let mut part = open(size, "newdoc");
        ask(&mut part, &["goal:open:Make a lid for a box"]);
        play(&mut part, &["add:sketch"]);
        for form in ["goal:fold", "goal:unfold"] {
            ask(&mut part, &[form]);
            assert!(part.shows_text("Pick a plane or a flat face in the view."));
            assert_card_is_clear(&mut part, size, form);
        }
        let mut assembly = open(size, "newassembly");
        ask(&mut assembly, &["goal:open:Make a hinge that turns"]);
        assert!(assembly.shows_text("New part"));
        assert_card_is_clear(&mut assembly, size, "in an empty Assembly");
    }
}

#[test]
fn the_card_stays_until_closed() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    ask(&mut part, &["goal:open:Turn a sketch into a solid"]);
    add_box(&mut part);
    assert_eq!(part.goal(), "\"Turn a sketch into a solid\"");
    ask(&mut part, &["goal:close"]);
    assert_eq!(part.goal(), "none");
    assert!(part.lesson_card().is_none());
}

#[test]
fn empty_search_lists_every_guide_and_typing_still_finds_tools() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut part = open(size, "newdoc");
        for made in [false, true] {
            if made {
                add_box(&mut part);
                ask(&mut part, &["escape"]);
            }
            if size == PHONE {
                let more = part.text_bounds("More").unwrap();
                part.page_tap(more.center());
                part.settle_page();
                let guides = part.text_bounds("Guides").unwrap();
                part.page_tap(guides.center());
            } else {
                part.page_key("Space");
            }
            part.settle_page();
            assert_eq!(part.focused_tool_search(), size == DESKTOP, "{size:?}");
            let rows = part.search_rows();
            assert_eq!(rows.len(), ShellHarness::goals().len(), "{size:?}");
            assert!(rows.iter().all(|(_, goal, _)| *goal), "{rows:?}");
            assert_eq!(rows[0].0, "Turn a sketch into a solid");
            assert!(rows[0].2);
            part.page_type("lid");
            assert_eq!(part.search_rows()[0].0, "Lid", "typing searches as ever");
            part.page_key("Escape");
        }
    }
}

#[test]
fn the_keyboard_can_reach_and_open_the_last_guide() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    part.page_key("Space");
    let rows = part.search_rows();
    let title = &rows.last().unwrap().0;
    for _ in 1..rows.len() {
        part.page_key("ArrowDown");
    }
    assert!(part.search_rows().last().unwrap().2);
    let (_, at) = part
        .texts_beside_card()
        .into_iter()
        .find(|(text, _)| text == title)
        .expect("the last guide has scrolled into view");
    assert!(at.y >= 0.0 && at.y + at.height <= DESKTOP.1, "{at:?}");
    part.page_key("Enter");
    assert!(part.goal().starts_with(&format!("{title:?}")));
}

#[test]
fn a_tap_opens_a_guide_from_the_gallery_without_typing() {
    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    ask(&mut part, &["gallery:more"]);
    for name in ["Guides", "Make a lid for a box"] {
        let at = part.text_bounds(name).unwrap();
        part.page_tap(at.center());
        part.settle_page();
    }
    assert_eq!(part.goal(), r#""Make a lid for a box", first MakeSolid"#);
    assert!(part.search_rows().is_empty());
}

#[test]
fn scrolling_the_guides_keeps_the_keyboard_down() {
    use iced::touch::{Event, Finger};

    let _serial = serial();
    let mut part = open(PHONE, "newdoc");
    ask(&mut part, &["gallery:more"]);
    let guides = part.text_bounds("Guides").unwrap();
    part.page_tap(guides.center());
    part.settle_page();
    let start = part
        .text_bounds("Cut an opening or a pocket")
        .unwrap()
        .center();
    let end = part.text_bounds("Make a lid for a box").unwrap().center();
    let id = Finger(1);
    for event in [
        Event::FingerPressed {
            id,
            position: start,
        },
        Event::FingerMoved {
            id,
            position: start - iced::Vector::new(0.0, 20.0),
        },
        Event::FingerMoved { id, position: end },
        Event::FingerLifted { id, position: end },
    ] {
        part.page_event(&iced::Event::Touch(event));
        part.settle_page();
        assert!(!part.focused_tool_search());
    }
    assert_eq!(part.goal(), "none");
    assert!(part.texts_beside_card().iter().any(|(text, at)| {
        text == "Cut an opening or a pocket" && at.center_y() < start.y - 100.0
    }));
}

#[test]
fn empty_search_puts_the_current_document_first_and_leaves_history_alone() {
    let _serial = serial();
    let mut assembly = open(DESKTOP, "newassembly");
    assembly.page_key("Space");
    let rows = assembly.search_rows();
    let index = |name| rows.iter().position(|(title, _, _)| title == name).unwrap();
    assert!(index("Make a hinge that turns") < index("Make a lid for a box"));
    assembly.page_key("Escape");
    ask(&mut assembly, &["history", "toolsearch"]);
    assert!(assembly.search_rows().is_empty());
    assert!(!assembly.shows_text("How do I"));
}

#[test]
fn a_name_in_the_card_stays_where_it_was_pressed() {
    let _serial = serial();
    for size in [DESKTOP, PHONE] {
        let mut part = open(size, "newdoc");
        ask(&mut part, &["goal:open:Put text on a part"]);
        let names = ["Text", "Finish and extrude"];
        let places = |part: &ShellHarness| names.map(|name| part.text_bounds(name));
        let before = places(&part);
        assert!(before.iter().all(Option::is_some), "{before:?}");

        for (name, at) in names.into_iter().zip(before) {
            let at = at.expect("checked above").center();
            if size == PHONE {
                part.page_tap(at);
            } else {
                part.page_click(at);
            }
            let goal = part.goal();
            assert!(
                goal.contains(&format!("{name} is not on the page")),
                "{goal}"
            );
            assert_eq!(places(&part), before, "in {size:?}");
        }
    }
}

#[test]
fn the_steps_scroll_beside_a_missing_name_in_a_tiny_window() {
    let _serial = serial();
    let mut part = open(DESKTOP, "newdoc");
    add_box(&mut part);
    ask(&mut part, &["goal:open:Put text on a part"]);
    let text = part.text_bounds("Text").expect("the step names it");
    part.page_click(text.center());
    assert!(part.goal().contains("Text is not on the page"));

    part.resize(320.0, 308.0);
    part.settle_page();
    ask(&mut part, &["goal:unfold"]);
    let card = part.lesson_card().expect("the card shows");
    let steps = part
        .scrollers()
        .into_iter()
        .find(|at| card.intersects(at) && card.contains(at.position()))
        .expect("the steps scroll");
    assert!(steps.height >= 24.0, "a line shows in {steps:?}");

    let flip = part.text_bounds("Flip").expect("a later step names it");
    let down = flip.center_y() - steps.center_y();
    part.page_event(&iced::Event::Mouse(iced::mouse::Event::CursorMoved {
        position: steps.center(),
    }));
    part.page_event(&iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
        delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -down },
    }));
    part.settle_page();
    part.page_click(iced::Point::new(flip.center_x(), steps.center_y()));
    assert!(
        part.goal().contains("Flip is not on the page"),
        "{}",
        part.goal()
    );
}
