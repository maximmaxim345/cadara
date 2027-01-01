//! Tab through a dialog: the ring visits every control, Space presses the one it is on, Enter
//! accepts the dialog, and typing without looking at it works as it did.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use icara::focus::Role;
use iced::Point;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::hole::HoleKind;
use modeling_module::operation::pattern::Pattern;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use workspace_kit::kinds::Kind;

const PART: Kind = Kind::of_workspace::<part_workspace::PartWorkspace>();

/// A Part with a 40 x 25 x 10 mm box, seen from the top.
fn part_with_a_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part
}

/// The box with an open Hole on its top face.
fn hole() -> WorkspaceHarness {
    let mut part = part_with_a_box();
    part.ui_msg("add:hole");
    part.click_world([12.0, 12.0, 10.0]);
    part
}

/// A 40 x 25 mm rectangle with an open Extrude.
fn extrude() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.ui_msg("add:extrude");
    part
}

/// The recovery fixture's Assembly, a free box beside a grounded one.
fn assembly() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

/// The Assembly of one inline 20 mm block extruded by its parameter `knob_h`, placed once.
fn assembly_with_a_part_parameter() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

fn joint(kind: &str) -> WorkspaceHarness {
    let mut assembly = assembly();
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.ui_msg(&format!("jtype:{kind}"));
    assembly
}

fn drafted(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref();
    draft.expect("a dialog is open").item.operation.clone()
}

fn last_step(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let last = data.persistent.steps().last();
    last.expect("the part has steps").operation.clone()
}

/// The taper of the drafted Extrude in degrees.
fn taper(part: &WorkspaceHarness) -> f64 {
    match drafted(part) {
        ModelingOperation::Extrude(extrude) => extrude.taper.to_degrees(),
        other => panic!("expected an Extrude, got {other:?}"),
    }
}

/// The depth of the drafted Extrude, below 0 once it is flipped.
fn depth(part: &WorkspaceHarness) -> f64 {
    match drafted(part) {
        ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Blind { depth },
            ..
        }) => depth,
        other => panic!("expected a blind Extrude, got {other:?}"),
    }
}

fn flipped(part: &WorkspaceHarness) -> bool {
    depth(part) < 0.0
}

/// Presses `key` until the ring is on `name`.
fn ring_to(harness: &mut WorkspaceHarness, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        harness.ui_key("Tab");
        let ring = harness.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("Tab never reaches {name}, only {seen:?}");
}

/// Tabs once around the open dialog and compares what gets the ring with what is drawn.
fn walk(harness: &mut WorkspaceHarness, dialog: &str) -> Vec<String> {
    let controls = harness.ui_controls();
    assert!(!controls.is_empty(), "{dialog} has controls");
    for (name, role, bounds) in &controls {
        assert!(
            !name.is_empty() || *role == Role::Text,
            "{dialog}: the {role:?} at {bounds:?} has no name, so the keyboard can't reach it, \
             beside {controls:?}"
        );
    }
    for pair in controls.windows(2) {
        assert!(
            pair[1].2.y + pair[1].2.height > pair[0].2.y,
            "{dialog}: `{}` lies above `{}` and comes after it",
            pair[1].0,
            pair[0].0
        );
    }
    let mut visited = Vec::new();
    while visited.len() < controls.len() {
        harness.ui_key("Tab");
        let ring = harness.ui_ring();
        let role = ring.as_ref().and_then(|ring| {
            let control = controls.iter().find(|(name, ..)| name == ring);
            control.map(|(_, role, _)| *role)
        });
        let next = match role {
            Some(Role::Choice) => "ArrowRight",
            Some(Role::Row) => "ArrowDown",
            _ => {
                visited.push(ring.unwrap_or_default());
                continue;
            }
        };
        harness.ui_key("Home");
        let mut at = harness.ui_ring();
        loop {
            visited.push(at.clone().unwrap_or_default());
            harness.ui_key(next);
            let ring = harness.ui_ring();
            if ring == at {
                break;
            }
            at = ring;
        }
    }
    let first = visited
        .iter()
        .position(|name| *name == controls[0].0)
        .unwrap_or_else(|| {
            panic!(
                "{dialog}: `{}` is never reached: {visited:?}",
                controls[0].0
            )
        });
    visited.rotate_left(first);
    let drawn: Vec<String> = controls.into_iter().map(|(name, ..)| name).collect();
    assert_eq!(visited, drawn, "{dialog}");
    visited
}

#[test]
fn tab_visits_every_control_of_each_step_dialog_once_in_the_order_they_are_drawn() {
    for kind in [
        "fillet", "chamfer", "hole", "datum", "shell", "revolve", "sweep", "loft", "coil",
        "pattern", "move", "combine",
    ] {
        let mut part = part_with_a_box();
        part.ui_msg(&format!("add:{kind}"));
        let visited = walk(&mut part, kind);
        assert!(
            visited.contains(&"Cancel".to_owned()),
            "{kind}: {visited:?}"
        );
    }
}

#[test]
fn tab_visits_every_control_of_a_filled_in_dialog() {
    walk(&mut extrude(), "extrude");
    walk(&mut hole(), "hole on a face");
    let mut part = hole();
    for (message, dialog) in [
        ("htype:counterbore", "counterbore"),
        ("htype:countersink", "countersink"),
        ("htip:angle", "drill tip"),
        ("hextent:toface", "hole to a face"),
    ] {
        part.ui_msg(message);
        walk(&mut part, dialog);
    }
    for (kind, options) in [
        (
            "pattern",
            &["ptype:linear", "ptype:circular", "ptype:mirror"][..],
        ),
        ("datum", &["dtype:offset", "dtype:angle", "dtype:midway"]),
        (
            "coil",
            &[
                "coilsize:height",
                "coilsection:square",
                "coilsection:sketch",
            ],
        ),
        ("revolve", &["rextent:symmetric", "rextent:twosides"]),
        ("sweep", &["sweeptype:guide", "scaling:none"]),
    ] {
        let mut part = part_with_a_box();
        part.ui_msg(&format!("add:{kind}"));
        for option in options {
            part.ui_msg(option);
            walk(&mut part, option);
        }
    }
}

#[test]
fn tab_visits_every_control_of_a_sketch_dialog() {
    let mut part = WorkspaceHarness::part();
    part.ui_msg("add:sketch");
    walk(&mut part, "sketch without a plane");
    part.ui_msg("plane:xy");
    walk(&mut part, "sketch");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.ui_key("Escape");
    walk(&mut part, "sketch with a rectangle");
    for kind in ["mirror", "linear", "circular", "offset"] {
        part.ui_msg(&format!("spattern:{kind}"));
        walk(&mut part, &format!("sketch pattern {kind}"));
        part.ui_msg("cancel");
    }
    for kind in ["fillet", "chamfer"] {
        part.ui_msg(&format!("sfillet:{kind}"));
        walk(&mut part, &format!("sketch {kind}"));
    }
    for kind in ["two", "angle"] {
        part.ui_msg(&format!("sfkind:{kind}"));
        walk(&mut part, &format!("sketch chamfer {kind}"));
    }
}

#[test]
fn tab_visits_every_control_of_the_dialogs_that_look_and_export() {
    for name in ["section", "measure", "export", "print"] {
        let mut part = part_with_a_box();
        part.ui_msg(name);
        walk(&mut part, name);
    }
}

#[test]
fn up_and_down_step_through_the_formats_of_export() {
    let mut part = part_with_a_box();
    part.ui_msg("export");
    assert!(part.ui_text("Quality").is_none(), "STEP has no quality");
    ring_to(&mut part, "Format");
    part.ui_key("ArrowDown");
    assert!(part.ui_text("Quality").is_some(), "the next format has one");
    part.ui_key("ArrowUp");
    assert!(part.ui_text("Quality").is_none());
    part.ui_key("ArrowUp");
    assert_eq!(part.ui_ring().as_deref(), Some("Format"));
}

#[test]
fn up_and_down_step_through_the_slicers_of_print_and_never_ask_for_another() {
    let mut part = part_with_a_box();
    part.ui_msg("print");
    part.ui_msg("printslicer:/nowhere/Slic3r");
    ring_to(&mut part, "Slicer");
    // `Choose…` comes next, which would open the system's file picker.
    part.ui_key("ArrowDown");
    assert!(part.ui_text("Slic3r").is_some());
    part.ui_key("ArrowUp");
    assert!(part.ui_text("System default").is_some());
    part.ui_key("ArrowDown");
    assert!(part.ui_text("Slic3r").is_some(), "it is still listed");
}

#[test]
fn space_checks_and_unchecks_a_limit_and_keeps_the_ring() {
    let mut slider = joint("slider");
    slider.msg("limits");
    let mut before = Vec::new();
    while slider.ui_ring().as_deref() != Some("Minimum offset") {
        assert!(before.len() < 30, "Tab never reaches the limit: {before:?}");
        slider.ui_key("Tab");
        before.push(slider.ui_ring());
    }
    for shown in [2, 1, 2] {
        slider.ui_key("Space");
        let of_limit = |(name, _, _): &(String, Role, iced::Rectangle)| name == "Minimum offset";
        let controls = slider.ui_controls();
        assert_eq!(controls.iter().filter(|c| of_limit(c)).count(), shown);
        assert_eq!(slider.ui_ring().as_deref(), Some("Minimum offset"));
    }
    slider.ui_key("Tab");
    slider.ui_type("5");
    let texts = slider.ui_field_texts();
    assert!(texts.contains(&"5".to_owned()), "on the number: {texts:?}");
}

#[test]
fn a_digit_with_the_ring_on_an_unchecked_limit_checks_it_and_types_into_it() {
    for presses in [0, 2] {
        let mut slider = joint("slider");
        slider.msg("limits");
        ring_to(&mut slider, "Minimum offset");
        for _ in 0..presses {
            slider.ui_key("Space");
        }
        let row = slider.ui_text("Minimum offset").expect("the limit");

        slider.ui_key("-");
        slider.ui_key("7");

        let fields = slider.ui_fields().into_iter().zip(slider.ui_field_texts());
        let typed: Vec<_> = fields.filter(|(_, text)| text == "-7").collect();
        assert_eq!(typed.len(), 1, "after {presses} presses of Space");
        let off = typed[0].0.center_y() - row.center_y();
        assert!(off.abs() < 6.0, "typed {off} px beside the limit");
        assert_eq!(slider.ui_ring(), None);
    }
}

#[test]
fn export_and_insert_come_before_cancel() {
    let mut part = part_with_a_box();
    part.ui_msg("export");
    let visited = walk(&mut part, "export");
    assert!(visited.ends_with(&["Export 1 file".into(), "Cancel".into()]));
    let mut picker = assembly();
    picker.ui_msg("add:insert");
    let visited = walk(&mut picker, "insert with nothing chosen");
    assert!(visited.ends_with(&["Insert".into(), "Cancel".into()]));
}

#[test]
fn tab_visits_every_control_of_the_assembly_dialogs() {
    for kind in ["rigid", "revolute", "slider", "cylindrical"] {
        walk(&mut joint(kind), kind);
    }
    let mut limited = joint("slider");
    limited.msg("jlimit:minimum_offset");
    limited.ui_msg("jlimit:maximum_offset");
    walk(&mut limited, "a joint with limits");
    let mut moved = assembly();
    moved.ui_msg("move:1");
    walk(&mut moved, "move");
    for name in ["insertsrc:0", "interference", "export"] {
        let mut assembly = assembly();
        assembly.ui_msg(name);
        walk(&mut assembly, name);
    }
    let mut parameters = assembly_with_a_part_parameter();
    parameters.ui_msg("partparams:0");
    walk(&mut parameters, "part parameters");
    let mut picker = assembly();
    picker.ui_msg("add:insert");
    // Out of the filter onto a document, which lets Insert take a press.
    picker.ui_key("Tab");
    walk(&mut picker, "insert");
}

#[test]
fn the_documents_of_the_insert_picker_are_one_list() {
    let mut assembly = assembly_with_a_part_parameter();
    let data = assembly.data();
    for path in ["/Holders/Clamp", "/Bracket", "/Clamp"] {
        assembly.create_tab(PART, path);
    }
    assembly.show_tab_of(data);
    assembly.ui_msg("add:insert");
    let rows: Vec<String> = assembly
        .ui_controls()
        .into_iter()
        .filter(|(_, role, _)| *role == Role::Row)
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(
        rows.len(),
        5,
        "its part, a folder and three documents: {rows:?}"
    );
    ring_to(&mut assembly, &rows[0]);
    for row in &rows[1..] {
        assembly.ui_key("ArrowDown");
        assert_eq!(assembly.ui_ring().as_ref(), Some(row));
    }
    assembly.ui_key("Home");
    assert_eq!(assembly.ui_ring().as_ref(), Some(&rows[0]));
    assembly.ui_key("End");
    assert_eq!(assembly.ui_ring().as_ref(), rows.last());
    assembly.ui_key("Tab");
    let next = assembly.ui_ring().expect("a ring");
    assert!(!rows.contains(&next), "Tab leaves the list");
}

/// The state of the Insert picker, `picker=None` while it is closed.
fn picker_state(assembly: &WorkspaceHarness) -> String {
    let dump = assembly.dump();
    let line = dump.iter().find_map(|line| line.split_once(" picker="));
    let (_, rest) = line.expect("the dump tells the picker");
    rest.split(" hidden=").next().expect("its state").to_owned()
}

#[test]
fn typing_after_i_filters_the_documents_and_starts_no_tool() {
    let mut assembly = assembly();
    let data = assembly.data();
    assembly.create_tab(PART, "/Bushing");
    assembly.show_tab_of(data);

    assembly.ui_key("i");
    assembly.ui_type("bush");

    assert_eq!(picker_state(&assembly), r#"Some((None, "bush"))"#);
    let rows: Vec<String> = assembly
        .ui_controls()
        .into_iter()
        .filter(|(_, role, _)| *role == Role::Row)
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].contains("Bushing"), "{rows:?}");
}

#[test]
fn one_esc_closes_the_insert_picker_from_its_filter() {
    let mut assembly = assembly();
    assembly.ui_key("i");
    assembly.ui_type("b");
    assembly.ui_key("Escape");
    assert_eq!(picker_state(&assembly), "None");
}

#[test]
fn enter_on_a_row_of_the_insert_picker_places_it() {
    let mut assembly = assembly();
    assembly.ui_msg("add:insert");
    let controls = assembly.ui_controls();
    let row = controls.iter().find(|(_, role, _)| *role == Role::Row);
    let name = row.expect("the picker lists a document").0.clone();
    ring_to(&mut assembly, &name);
    let picker = |assembly: &WorkspaceHarness| {
        let dump = assembly.dump();
        dump.iter().any(|line| line.contains("picker=Some((Some("))
    };
    assert!(
        picker(&assembly),
        "the ring selects it: {:#?}",
        assembly.dump()
    );
    assembly.ui_key("Enter");
    assert!(!picker(&assembly));
    assert!(assembly.has_dialog(), "the Insert draft is open");
}

const BLIND: [&str; 6] = ["1", "0", "Tab", "5", "Enter", "Enter"];

/// Types [`BLIND`] into what `open` opens, key by key and all in one frame, and checks both.
fn type_blind(open: impl Fn() -> WorkspaceHarness, check: impl Fn(&WorkspaceHarness)) {
    let mut slow = open();
    for key in BLIND {
        slow.ui_key(key);
    }
    assert!(
        !slow.has_dialog(),
        "the second Enter accepts: {:#?}",
        slow.dump()
    );
    check(&slow);

    let mut fast = open();
    fast.ui_keys_at_once(&BLIND);
    assert!(
        !fast.has_dialog(),
        "also with all keys in one frame: {:#?}",
        fast.dump()
    );
    check(&fast);
}

#[test]
fn typing_10_tab_5_enter_enter_sets_the_size_of_a_hole_and_accepts_it() {
    type_blind(hole, |part| {
        let ModelingOperation::Hole(hole) = last_step(part) else {
            panic!("the Hole is accepted");
        };
        assert_eq!(hole.kind, HoleKind::Simple { diameter: 10.0 });
        assert_eq!(hole.extent, ExtrudeExtent::Blind { depth: 5.0 });
    });
}

#[test]
fn typing_10_tab_5_enter_enter_sets_the_numbers_of_a_linear_pattern_and_accepts_it() {
    let open = || {
        let mut part = part_with_a_box();
        part.click_world([12.0, 12.0, 10.0]);
        part.msg("add:pattern");
        part.msg("ptype:linear");
        part.ui_msg("axis:x");
        part
    };
    type_blind(open, |part| {
        let ModelingOperation::Pattern(Pattern::Linear { count, spacing, .. }) = last_step(part)
        else {
            panic!("the Pattern is accepted");
        };
        assert_eq!((count, spacing), (10, 5.0));
    });
}

#[test]
fn typing_10_tab_5_enter_enter_shifts_a_moved_body_and_accepts_it() {
    let open = || {
        let mut part = part_with_a_box();
        part.ui_msg("add:move");
        part
    };
    type_blind(open, |part| {
        let ModelingOperation::Move(moved) = last_step(part) else {
            panic!("the Move is accepted");
        };
        assert_eq!(moved.placement.translation, [10.0, 5.0, 0.0]);
    });
}

#[test]
fn typing_10_tab_5_enter_enter_sets_the_offset_and_angle_of_a_joint_and_accepts_it() {
    type_blind(
        || joint("cylindrical"),
        |assembly| {
            let dump = assembly.dump();
            let joint = dump
                .iter()
                .find(|line| line.starts_with("debug dump joint:"))
                .expect("the joint is accepted");
            assert!(joint.contains("offset=[0.0, 0.0, 10.0]"), "{joint}");
            assert!(joint.contains("angle=5"), "{joint}");
        },
    );
}

/// What `harness` holds of the open dialog and the model, without the ids drawn anew in each run.
fn model(harness: &WorkspaceHarness) -> Vec<String> {
    const TOLD: [&str; 9] = [
        "draft",
        "numbers",
        "step",
        "patterns",
        "fillets",
        "polygons",
        "sketch offset",
        "joint",
        "instance",
    ];
    let without_ids = |line: &str| {
        let mut words: Vec<String> = Vec::new();
        for word in line.split_inclusive(|c: char| !c.is_ascii_hexdigit() && c != '-') {
            let id = word.len() >= 36 && word.bytes().filter(|b| *b == b'-').count() >= 4;
            words.push(if id { "id ".into() } else { word.into() });
        }
        words.concat()
    };
    let mut lines: Vec<String> = harness
        .dump()
        .iter()
        .filter(|line| {
            TOLD.iter()
                .any(|name| line.starts_with(&format!("debug dump {name}:")))
        })
        .map(|line| without_ids(line))
        .collect();
    lines.push(format!("open: {}", harness.has_dialog()));
    lines
}

/// Types a number, Tab and Enter into what `open` opens, which must do what the number and two
/// Enters do: the first keeps the number and the second accepts, as Enter did before Tab had a ring.
fn number_tab_enter(dialog: &str, accepts: bool, open: impl Fn() -> WorkspaceHarness) {
    let mut typed = open();
    for key in ["2", "Enter", "Enter"] {
        typed.ui_key(key);
    }
    assert_eq!(
        typed.has_dialog(),
        !accepts,
        "{dialog}: {:#?}",
        typed.dump()
    );

    let mut tabbed = open();
    for key in ["2", "Tab", "Enter"] {
        tabbed.ui_key(key);
    }
    assert_eq!(model(&tabbed), model(&typed), "{dialog}");
}

#[test]
fn a_number_tab_and_enter_accept_every_step_dialog() {
    let picked = |kind: &'static str, at: [f64; 3]| {
        move || {
            let mut part = part_with_a_box();
            part.ui_msg(&format!("add:{kind}"));
            part.click_world(at);
            part
        }
    };
    number_tab_enter("extrude", true, extrude);
    number_tab_enter("hole", true, hole);
    number_tab_enter("fillet", true, picked("fillet", [20.0, 0.0, 10.0]));
    number_tab_enter("chamfer", true, picked("chamfer", [20.0, 0.0, 10.0]));
    number_tab_enter("shell", true, picked("shell", [20.0, 12.0, 10.0]));
    for (dialog, messages) in [
        ("move", &["add:move"][..]),
        ("datum", &["add:datum", "dtype:offset", "plane:xy"]),
        ("linear pattern", &["add:pattern", "ptype:linear", "axis:x"]),
        (
            "circular pattern",
            &["add:pattern", "ptype:circular", "axis:z"],
        ),
        ("coil", &["add:coil", "axis:z"]),
    ] {
        number_tab_enter(dialog, true, || {
            let mut part = part_with_a_box();
            if dialog.ends_with("pattern") {
                part.click_world([12.0, 12.0, 10.0]);
            }
            for message in messages {
                part.ui_msg(message);
            }
            part
        });
    }
}

#[test]
fn a_number_tab_and_enter_accept_nothing_while_accept_is_greyed() {
    for kind in ["fillet", "chamfer", "hole", "revolve", "sweep"] {
        number_tab_enter(kind, false, || {
            let mut part = part_with_a_box();
            part.ui_msg(&format!("add:{kind}"));
            part
        });
    }
}

#[test]
fn a_number_tab_and_enter_accept_the_dialogs_of_an_assembly() {
    for kind in ["revolute", "slider", "cylindrical"] {
        number_tab_enter(kind, true, || joint(kind));
    }
    number_tab_enter("move", true, || {
        let mut moved = assembly();
        moved.ui_msg("move:1");
        moved
    });
}

#[test]
fn a_number_tab_and_enter_accept_the_dialogs_inside_a_sketch() {
    let rectangle = |message: &str| {
        let mut part = WorkspaceHarness::part();
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(0.0, 0.0);
        part.click_sketch(40.0, 25.0);
        part.ui_key("Escape");
        part.click_sketch(20.0, 0.0);
        part.ui_msg(message);
        part
    };
    for message in ["spattern:linear", "spattern:offset", "sfillet:fillet"] {
        // The sketch's own dialog is open again behind the one these accept.
        number_tab_enter(message, false, || rectangle(message));
    }
}

#[test]
fn space_presses_the_control_with_the_ring_and_enter_accepts() {
    let mut part = extrude();
    ring_to(&mut part, "Flip");
    part.ui_key("Space");
    assert!(flipped(&part), "Space presses Flip");
    assert_eq!(part.ui_ring().as_deref(), Some("Flip"), "the ring stays");
    part.ui_key("Enter");
    assert!(!part.has_dialog(), "Enter accepts");
    let ModelingOperation::Extrude(Extrude {
        extent: ExtrudeExtent::Blind { depth },
        ..
    }) = last_step(&part)
    else {
        panic!("the Extrude is accepted");
    };
    assert!(depth < 0.0, "and doesn't flip it back");
}

/// Enter with the ring on each control Tab stops at does what Enter does without one.
fn enter_accepts_from_every_control(open: impl Fn() -> WorkspaceHarness) {
    let mut without = open();
    without.ui_key("Enter");
    assert!(!without.has_dialog(), "Enter accepts without a ring");
    for stops in 1.. {
        let mut harness = open();
        for _ in 0..stops {
            harness.ui_key("Tab");
        }
        let name = harness.ui_ring().unwrap_or_default();
        if name == "Cancel" {
            assert!(stops > 2, "the ring starts at the top");
            return;
        }
        harness.ui_key("Enter");
        assert_eq!(model(&harness), model(&without), "Enter on {name}");
    }
}

#[test]
fn enter_accepts_wherever_the_ring_is_but_on_cancel() {
    enter_accepts_from_every_control(extrude);
    enter_accepts_from_every_control(hole);
    enter_accepts_from_every_control(|| joint("cylindrical"));
}

#[test]
fn tab_reaches_accept_before_cancel_also_while_it_is_greyed() {
    let open = || {
        let mut part = part_with_a_box();
        part.ui_msg("add:fillet");
        part
    };
    let mut part = open();
    for (key, ring) in [("Tab", "Accept"), ("Tab", "Cancel")] {
        part.ui_key(key);
        assert_eq!(part.ui_ring().as_deref(), Some(ring));
    }
    let mut part = open();
    ring_to(&mut part, "Accept");
    for key in ["Space", "Enter"] {
        part.ui_key(key);
        assert!(part.has_dialog(), "{key} on the greyed Accept does nothing");
        assert_eq!(part.ui_ring().as_deref(), Some("Accept"));
    }
    part.click_world([20.0, 0.0, 10.0]);
    ring_to(&mut part, "Accept");
    part.ui_key("Space");
    assert!(!part.has_dialog(), "Space presses it once it is ready");
}

#[test]
fn enter_and_space_press_in_a_dialog_without_an_accept() {
    for key in ["Space", "Enter"] {
        let mut part = part_with_a_box();
        part.ui_msg("export");
        ring_to(&mut part, "Cancel");
        part.ui_key(key);
        assert!(!part.has_dialog(), "{key} closes Export");
    }
}

#[test]
fn a_digit_and_a_press_in_one_frame_type_into_the_next_number() {
    for (name, key) in [
        ("Flip", "Enter"),
        ("Flip", "Space"),
        ("Cancel", "Enter"),
        ("Cancel", "Space"),
        ("Accept", "Space"),
    ] {
        let mut slow = extrude();
        ring_to(&mut slow, name);
        slow.ui_key("5");
        slow.ui_key(key);
        let mut fast = extrude();
        ring_to(&mut fast, name);
        fast.ui_keys_at_once(&["5", key]);
        for part in [&slow, &fast] {
            assert!(part.has_dialog(), "{key} is part of the typing on {name}");
            // The next number after Flip is the Taper angle, from the end it is the Depth.
            let next = if name == "Flip" {
                taper(part)
            } else {
                depth(part)
            };
            assert!((next - 5.0).abs() < 1e-9, "5, {key} on {name}");
        }
    }
}

#[test]
fn a_digit_reaches_the_offset_of_section_and_of_a_sketch() {
    let mut section = part_with_a_box();
    section.ui_msg("section");
    let mut sketch = WorkspaceHarness::part();
    sketch.msg("add:sketch");
    sketch.ui_msg("plane:xy");
    let mut placed = assembly();
    placed.ui_msg("section");
    for (harness, name) in [
        (&mut section, "Cancel"),
        (&mut sketch, "Cancel"),
        (&mut placed, "Cancel"),
    ] {
        ring_to(harness, name);
        harness.ui_key("7");
        assert_eq!(harness.ui_ring(), None, "the caret takes over");
        assert!(
            harness.ui_field_texts().contains(&"7".to_owned()),
            "{:?}",
            harness.ui_field_texts()
        );
    }
}

#[test]
fn a_menu_over_a_dialog_keeps_enter_from_it_until_tab_closes_the_menu() {
    let mut part = extrude();
    part.ui_msg("parammenu:width");
    part.ui_key("Enter");
    assert_eq!(part.ui_ring(), None);
    assert!(
        part.has_dialog(),
        "Enter under an open menu accepts nothing"
    );
    part.ui_key("Tab");
    part.ui_key("Enter");
    assert!(!part.has_dialog(), "and accepts once the menu is closed");
}

#[test]
fn enter_and_digits_reach_no_dialog_under_the_view_menu() {
    for mut harness in [extrude(), joint("slider")] {
        let before = model(&harness);
        harness.ui_msg("viewmenu");
        for key in ["5", "Enter"] {
            harness.ui_key(key);
            assert_eq!(model(&harness), before, "{key}");
        }
        harness.ui_msg("viewmenu");
        harness.ui_key("5");
        assert_ne!(model(&harness), before, "without the menu a digit does");
        harness.ui_key("Enter");
        harness.ui_key("Enter");
        assert!(!harness.has_dialog(), "and Enter too");
    }
}

fn asks_to_delete(harness: &mut WorkspaceHarness) -> bool {
    let controls = harness.ui_controls();
    controls.iter().any(|control| control.0 == "Delete")
}

#[test]
fn enter_and_digits_reach_no_sketch_pattern_under_a_question() {
    let mut part = extrude();
    part.msg("addparam:w=10 mm");
    part.msg("value:w");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.ui_key("Escape");
    part.click_sketch(20.0, 0.0);
    part.ui_msg("spattern:linear");
    let before = model(&part);
    part.ui_msg("delparam:w");
    assert!(asks_to_delete(&mut part), "a step uses it");
    part.ui_key("5");
    assert_eq!(model(&part), before, "5");
    assert!(asks_to_delete(&mut part));
    part.ui_key("Enter");
    assert!(!asks_to_delete(&mut part), "Enter answers the question");
    assert_eq!(model(&part), before, "and leaves the pattern open");
    part.ui_key("Enter");
    assert_ne!(model(&part), before, "without the question Enter accepts");
}

#[test]
fn tab_stays_in_the_question_before_deleting_a_parameter_of_an_assembly() {
    let mut assembly = joint("slider");
    assembly.msg("addparam:gap=5");
    assembly.msg("value:gap");
    assembly.msg("accept");
    assembly.ui_msg("editjoint:0");
    assert!(assembly.has_dialog(), "a draft is open");
    assembly.ui_msg("delparam:gap");
    assert!(asks_to_delete(&mut assembly), "the joint uses it");
    for name in ["Cancel", "Delete", "Cancel"] {
        assembly.ui_key("Tab");
        assert_eq!(assembly.ui_ring().as_deref(), Some(name));
    }
    assembly.ui_key("Enter");
    assert!(!asks_to_delete(&mut assembly), "Cancel closes it");
    assembly.ui_msg("delparam:gap");
    assert!(asks_to_delete(&mut assembly), "and keeps the parameter");
}

#[test]
fn keys_and_undo_wait_for_the_question_before_deleting_a_parameter() {
    let mut part = part_with_a_box();
    part.msg("addparam:w=10 mm");
    part.msg("edit:1");
    part.msg("value:w");
    part.msg("accept");
    part.ui_msg("row:1");
    part.ui_msg("delparam:w");
    assert!(asks_to_delete(&mut part), "the extrude uses it");
    let before = part.dump();
    for key in ["v", "u", "F2", "Delete", "h", "ArrowUp"] {
        part.ui_key(key);
        assert_eq!(part.dump(), before, "{key}");
        assert!(asks_to_delete(&mut part), "{key}");
    }
    assert_eq!(part.undo_notice(false), None);
    assert_eq!(part.dump(), before, "Undo");
    part.ui_key("Escape");
    part.ui_key("v");
    assert_ne!(part.dump(), before, "without the question V opens Section");
}

#[test]
fn letters_start_no_sketch_tool_behind_the_question_before_deleting_a_parameter() {
    let mut part = extrude();
    part.msg("addparam:w=10 mm");
    part.msg("value:w");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.ui_msg("delparam:w");
    assert!(asks_to_delete(&mut part), "a step uses it");
    let before = part.dump();
    for key in ["l", "r", "d", "x"] {
        part.ui_key(key);
        assert_eq!(part.dump(), before, "{key}");
    }
    part.ui_key("Escape");
    part.ui_key("l");
    assert_ne!(part.dump(), before, "without the question L draws lines");
}

#[test]
fn shift_tab_goes_to_the_size_before_while_a_shape_is_drawn() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.ui_move(Point::new(1000.0, 300.0));
    let size = |part: &WorkspaceHarness| {
        let dump = part.dump();
        let line = dump.iter().find(|line| line.contains("dump drawsize:"));
        line.expect("the sizes are dumped").clone()
    };
    part.ui_type("40");
    part.ui_key("Tab");
    assert!(size(&part).contains("target=1"), "{}", size(&part));
    for _ in 0..2 {
        part.ui_key_with("Tab", &["shift"]);
        assert!(size(&part).contains("target=0"), "{}", size(&part));
        assert_eq!(part.ui_ring(), None, "never the footer of the sketch");
    }
    part.ui_type("45");
    let typed = size(&part);
    assert!(typed.contains("=45.000 typed"), "{typed}");
    part.ui_key_with("Tab", &["shift"]);
    assert_eq!(size(&part), typed, "the first size has none before it");
}

#[test]
fn enter_with_a_ring_in_section_opens_no_step_behind_it() {
    let drafts = |part: &WorkspaceHarness| {
        let none = "debug dump draft: None";
        !part.dump().iter().any(|line| line.starts_with(none))
    };
    let mut part = part_with_a_box();
    part.ui_msg("section");
    part.ui_msg("row:1");
    ring_to(&mut part, "Flip");
    part.ui_key("Enter");
    assert!(!drafts(&part), "Enter does nothing on Flip");
    part.ui_key("Escape");
    part.ui_key("Enter");
    assert!(drafts(&part), "without a ring it opens the clicked step");
}

#[test]
fn a_closed_dialog_forgets_where_the_ring_was() {
    let mut part = extrude();
    part.ui_key("Tab");
    let first = part.ui_ring();
    ring_to(&mut part, "Accept");
    part.ui_key("Enter");
    assert!(!part.has_dialog());
    assert_eq!(part.ui_ring(), None);
    part.ui_msg("edit:1");
    part.ui_key("Tab");
    assert_eq!(part.ui_ring(), first, "the same step opened again");
}

#[test]
fn esc_closes_the_question_before_deleting_a_parameter() {
    let mut part = extrude();
    part.msg("addparam:w=10 mm");
    part.msg("value:w");
    part.msg("accept");
    part.ui_msg("delparam:w");
    assert!(asks_to_delete(&mut part), "a step uses it");
    part.ui_key("Escape");
    assert!(!asks_to_delete(&mut part));
}

#[test]
fn a_held_space_presses_once() {
    let mut part = extrude();
    ring_to(&mut part, "Flip");
    part.ui_hold_key("Space", 4);
    assert!(flipped(&part));
}

#[test]
fn enter_on_cancel_cancels_and_accepts_nothing() {
    let mut part = extrude();
    ring_to(&mut part, "Cancel");
    part.ui_key("Enter");
    assert!(!part.has_dialog());
    assert!(
        matches!(last_step(&part), ModelingOperation::Sketch(_)),
        "no Extrude was added"
    );
}

#[test]
fn esc_takes_the_ring_away_first_and_then_backs_out() {
    let open = || {
        let mut part = part_with_a_box();
        part.ui_msg("add:hole");
        part
    };
    let mut without = open();
    let mut presses = 0;
    while without.has_dialog() {
        without.ui_key("Escape");
        presses += 1;
        assert!(presses < 5, "Esc closes the dialog");
    }

    let mut part = open();
    ring_to(&mut part, "Cancel");
    for _ in 0..presses {
        part.ui_key("Escape");
        assert_eq!(part.ui_ring(), None);
        assert!(part.has_dialog(), "the first Esc only takes the ring");
    }
    part.ui_key("Escape");
    assert!(!part.has_dialog(), "then Esc backs out as without a ring");
}

#[test]
fn the_ring_goes_with_its_control_and_never_onto_another() {
    let mut part = extrude();
    ring_to(&mut part, "Flip");
    part.ui_msg("extent:toface");
    let ring = part.ui_ring();
    assert!(
        ring.is_none() || ring.as_deref() == Some("Flip"),
        "the ring moved to {ring:?}"
    );
}

#[test]
fn a_click_a_tap_and_a_drag_take_the_ring_away_and_never_show_one() {
    let empty = Point::new(1000.0, 800.0);
    let mut part = extrude();
    let flip = part.ui_text("Flip").expect("the dialog has Flip").center();

    ring_to(&mut part, "Cancel");
    part.ui_click(flip);
    assert_eq!(part.ui_ring(), None, "a click on a button");
    assert!(flipped(&part));

    ring_to(&mut part, "Cancel");
    part.ui_tap(flip);
    assert_eq!(part.ui_ring(), None, "a tap on a button");
    assert!(!flipped(&part));

    ring_to(&mut part, "Cancel");
    part.ui_drag(empty, Point::new(900.0, 700.0));
    assert_eq!(part.ui_ring(), None, "a drag in the view");
}

#[test]
fn a_digit_with_the_ring_on_a_number_replaces_it() {
    let mut part = extrude();
    ring_to(&mut part, "Depth");
    part.ui_key("7");
    assert_eq!(part.ui_ring(), None, "the caret takes over");
    part.ui_type(".5");
    part.ui_key("Enter");
    assert!(part.has_dialog(), "Enter first ends the typing");
    assert!((depth(&part) - 7.5).abs() < 1e-9);
}

#[test]
fn space_with_the_ring_on_a_number_opens_it_for_typing() {
    let mut part = extrude();
    ring_to(&mut part, "Depth");
    part.ui_key("Space");
    assert_eq!(part.ui_ring(), None);
    part.ui_type("8");
    assert_eq!(part.ui_field_texts()[0], "8");
}

#[test]
fn shift_tab_goes_back_and_the_ring_goes_around_the_end() {
    let mut part = extrude();
    let first = part.ui_controls()[0].0.clone();
    ring_to(&mut part, &first);
    part.ui_key_with("Tab", &["shift"]);
    let last = part.ui_ring().expect("the ring goes around the start");
    part.ui_key("Tab");
    assert_eq!(part.ui_ring().as_ref(), Some(&first));
    assert_ne!(first, last);
}

#[test]
fn choosing_with_arrows_and_space_moves_nothing_until_space() {
    let mut part = extrude();
    let before = drafted(&part);
    ring_to(&mut part, "Distance");
    part.ui_key("ArrowRight");
    assert_ne!(part.ui_ring().as_deref(), Some("Distance"));
    assert_eq!(drafted(&part), before, "an arrow only moves the ring");
    part.ui_key("Space");
    assert_ne!(drafted(&part), before, "Space chooses");
}

#[test]
fn assembly_history_waits_for_the_parameter_delete_question() {
    for draft in [false, true] {
        let mut assembly = joint("slider");
        assembly.msg("addparam:gap=5");
        assembly.msg("value:gap");
        assembly.msg("accept");
        if draft {
            assembly.ui_msg("editjoint:0");
            assembly.ui_msg("value:12");
        } else {
            assembly.msg("addparam:spare=12");
        }
        for redo in [false, true] {
            assembly.ui_msg("delparam:gap");
            assert!(asks_to_delete(&mut assembly));
            let before = assembly.dump();
            assert_eq!(assembly.undo_notice(redo), None);
            assert_eq!(assembly.dump(), before);
            assembly.ui_key("Escape");
            assert!(!asks_to_delete(&mut assembly));
            assert!(assembly.undo_notice(redo).is_some());
        }
    }
}
