//! Every option of a dialog is explained by its card or stands on the list of the plain ones.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use icara::focus::{Role, Shows};
use std::collections::{BTreeMap, BTreeSet};

/// The options whose label says it all, so a card would only repeat it. A new option gets its
/// words in the `option_help.rs` of its workspace, or a place here.
const PLAIN: &[&str] = &[
    "Angle",
    "Axis",
    "Bodies",
    "Body center",
    "Chamfer",
    "Circular",
    "Count",
    "Counterbore depth",
    "Counterbore diameter",
    "Countersink angle",
    "Countersink diameter",
    "Depth",
    "Diameter",
    "Direction",
    "Distance",
    "Distance 2",
    "Equal",
    "Fillet",
    "Flip",
    "Height",
    "Hollow",
    "Inside",
    "Inside radius",
    "Keep the other bodies too",
    "Length",
    "Linear",
    "Lip height",
    "Lip thickness",
    "Loose 0.4 mm",
    "Maximum X offset",
    "Maximum Y offset",
    "Maximum angle",
    "Maximum offset",
    "Maximum tilt",
    "Minimum X offset",
    "Minimum Y offset",
    "Minimum angle",
    "Minimum offset",
    "Mirror",
    "Move",
    "Offset",
    "One side",
    "Origin",
    "Other side",
    "Outer diameter",
    "Outside",
    "Percent",
    "Plane",
    "Point",
    "Radius",
    "Revolutions",
    "Rotate X",
    "Rotate Y",
    "Rotate Z",
    "Round",
    "Scale factor",
    "Second angle",
    "Section size",
    "Size + angle",
    "Sketch",
    "Sliding 0.2 mm",
    "Snap size",
    "Spacing",
    "Steps",
    "Symmetric",
    "Teeth",
    "Thickness",
    "Tight 0.1 mm",
    "Tilt",
    "Tip angle",
    "Turn",
    "Two sides",
    "Two sizes",
    "Vertex",
    "Whole face",
    "Width",
    "X",
    "X offset",
    "XY",
    "XZ",
    "Y",
    "Y offset",
    "YZ",
    "Z",
];

fn add_box(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:newbody");
    part.msg("accept");
}

/// The steps whose dialogs have options.
const STEPS: &[&str] = &[
    "extrude",
    "revolve",
    "sweep",
    "loft",
    "coil",
    "rib",
    "hole",
    "gear",
    "fillet",
    "chamfer",
    "shell",
    "draft",
    "lid",
    "combine",
    "pattern",
    "move",
    "datum",
    "deleteface",
    "offsetface",
    "thicken",
    "thread",
    "split",
    "scale",
    "moveface",
    "contourflange",
    "flange",
    "converttosheet",
];

/// Opens the dialog of a new `step` with all of its rows.
fn open(step: &str, part: &mut WorkspaceHarness) {
    part.msg(&format!("add:{step}"));
    if ["sweep", "coil", "hole"].contains(&step) {
        part.msg("moreoptions");
    }
    if step == "pattern" {
        part.msg("psecond:on");
    }
}

fn is_option(control: &Shows) -> bool {
    // The blank box beside an unchecked limit only holds the place of its number.
    matches!(control.role, Role::Choice | Role::Check | Role::Number) && !control.name.is_empty()
}

/// Checks that each `?` of the open dialog has free room after its label.
fn check_room(at: &str, app: &mut WorkspaceHarness) {
    let controls = app.ui_controls();
    let texts = app.ui_texts();
    let ends = controls
        .iter()
        .map(|(_, _, bounds)| bounds.x + bounds.width);
    let right = ends.fold(0.0, f32::max);
    for mark in app.ui_help_marks() {
        // The footer's buttons end inside the outline of the dialog.
        let inside = mark.x + mark.width <= right + 1.0;
        assert!(inside, "{at}: {mark:?} leaves the dialog");
        for (name, role, bounds) in &controls {
            // A check box has its `?` on itself.
            let own = *role == Role::Check && bounds.contains(mark.center());
            assert!(
                own || !bounds.intersects(&mark),
                "{at}: {mark:?} on {name} at {bounds:?}"
            );
        }
        for (text, bounds) in &texts {
            // A text may be as wide as its row, its letters end before the `?`.
            let end = bounds.x + icara::text_width(text, icara::theme::TEXT_SMALL);
            let apart = !bounds.intersects(&mark) || end <= mark.x || bounds.x > mark.x;
            assert!(apart, "{at}: a `?` on the text {text}");
        }
    }
}

/// Clicks each `?` of the open dialog twice and checks that its card, where it lists the choices
/// of the row, leaves none out.
fn check_cards(at: &str, app: &mut WorkspaceHarness) {
    let controls = app.ui_controls();
    let texts = app.ui_texts();
    let labels: Vec<_> = texts
        .iter()
        .map(|(_, bounds)| bounds)
        .filter(|text| {
            let mut all = controls.iter();
            !all.any(|(_, _, control)| control.contains(text.center()))
        })
        .collect();
    for mark in app.ui_help_marks() {
        let below = labels.iter().map(|label| label.y);
        let end = below
            .filter(|y| *y >= mark.y + mark.height - 2.0)
            .fold(f32::INFINITY, f32::min);
        let choices = controls.iter().filter(|(_, role, bounds)| {
            *role == Role::Choice && (mark.y..end).contains(&bounds.center_y())
        });
        let choices: Vec<_> = choices.map(|(name, ..)| name).collect();
        app.ui_click(mark.center());
        let open = app.ui_texts();
        let card: Vec<_> = open
            .iter()
            .skip(texts.len())
            .map(|(text, _)| text)
            .collect();
        assert!(card.len() > 1, "{at}: the `?` at {mark:?} opens no card");
        if choices.contains(&card[1]) {
            for name in choices {
                assert!(card.contains(&name), "{at}: {} leaves out {name}", card[0]);
            }
        }
        app.ui_click(mark.center());
        assert_eq!(app.ui_texts().len(), texts.len(), "{at}: the card stays");
    }
}

/// Presses every choice of the open dialog once and notes in `plain` the options without a card
/// on the way, with the dialogs that have them.
fn walk<'a>(at: &'a str, app: &mut WorkspaceHarness, plain: &mut BTreeMap<String, Vec<&'a str>>) {
    let mut pressed = BTreeSet::new();
    let mut checked = Vec::new();
    loop {
        let marks = app.ui_help_marks();
        if !checked.contains(&marks) {
            check_room(at, app);
            check_cards(at, app);
            checked.push(marks);
        }
        for control in app.ui_shows_controls().into_iter().filter(is_option) {
            // A greyed one says why or shows it in its field.
            if control.help.is_none() {
                assert!(
                    !control.greyed || control.role == Role::Number,
                    "{at}: the greyed {} doesn't say why",
                    control.name
                );
                let dialogs = plain.entry(control.name).or_default();
                if !dialogs.contains(&at) {
                    dialogs.push(at);
                }
            }
        }
        let next = app.ui_shows_controls().into_iter().find(|c| {
            matches!(c.role, Role::Choice | Role::Check)
                && !c.greyed
                && pressed.insert(c.name.clone())
        });
        let Some(next) = next else {
            break;
        };
        let place = app
            .ui_controls()
            .into_iter()
            .find(|(name, ..)| *name == next.name);
        app.ui_click(place.expect("the dialog shows it").2.center());
    }
}

#[test]
fn every_option_has_a_card_or_a_plain_label() {
    let mut plain = BTreeMap::new();
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (-40.0, -25.0), (0.0, 25.0));
    add_box(&mut part, (10.0, -25.0), (40.0, 25.0));
    for step in STEPS {
        open(step, &mut part);
        walk(step, &mut part, &mut plain);
        part.msg("cancel");
    }
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("joint");
    assembly.msg("limits");
    walk("joint", &mut assembly, &mut plain);

    let left: Vec<_> = plain
        .iter()
        .filter(|(name, _)| !PLAIN.contains(&name.as_str()))
        .collect();
    assert!(left.is_empty(), "neither explained nor plain: {left:#?}");
    let gone: Vec<_> = PLAIN
        .iter()
        .filter(|name| !plain.contains_key(**name))
        .collect();
    assert!(gone.is_empty(), "no dialog has them plain: {gone:?}");
}

#[test]
fn a_card_says_what_an_option_does_and_why_it_is_greyed() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (-40.0, -25.0), (0.0, 25.0));
    let help = |part: &mut WorkspaceHarness, name: &str| {
        let controls = part.ui_shows_controls();
        let control = controls.into_iter().find(|control| control.name == name);
        control.expect("the dialog shows it").help
    };
    part.msg("add:draft");
    let flip = help(&mut part, "Flip");
    assert_eq!(flip.as_deref(), Some("Pick a plane first"));
    part.msg("plane:xy");
    assert_eq!(help(&mut part, "Flip"), None, "it takes a press");
    part.msg("cancel");

    part.msg("add:hole");
    let sink = help(&mut part, "Countersink").expect("a card");
    assert!(sink.starts_with("A cone on top."), "{sink}");
    part.msg("moreoptions");
    part.msg("hextent:all");
    let bottom = help(&mut part, "Flat").expect("a reason");
    assert_eq!(
        bottom,
        "A hole through everything has no bottom. Ends in a flat floor."
    );
}

#[test]
fn tab_passes_the_question_marks() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (-40.0, -25.0), (0.0, 25.0));
    part.msg("add:extrude");
    assert_eq!(
        part.ui_help_marks().len(),
        3,
        "Extent, Taper angle, Operation"
    );
    let stops: Vec<_> = (0..9)
        .map(|_| {
            part.ui_key("Tab");
            part.ui_ring().expect("Tab puts the ring on a control")
        })
        .collect();
    assert_eq!(
        stops,
        [
            "Flip",
            "Taper angle",
            "Add",
            "Accept",
            "Cancel",
            "Profiles",
            "Distance",
            "Depth",
            "Flip"
        ]
    );
}

#[test]
fn the_question_marks_have_room_on_a_phone() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (-40.0, -25.0), (0.0, 25.0));
    add_box(&mut part, (10.0, -25.0), (40.0, 25.0));
    let mut found = 0;
    for (width, touch) in [(390.0, true), (320.0, false)] {
        part.resize(width, 844.0, touch);
        for step in STEPS {
            open(step, &mut part);
            check_room(step, &mut part);
            found += part.ui_help_marks().len();
            part.msg("cancel");
        }
    }
    assert!(found > 80, "{found}");
}
