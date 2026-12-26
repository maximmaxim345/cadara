//! Every option of a dialog is explained by its card or stands on the list of the plain ones.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use icara::focus::{Role, Shows};
use std::collections::{BTreeMap, BTreeSet};

/// The options whose label says it all, so a card would only repeat it. A new option gets its
/// words in the `option_help.rs` of its workspace, or a place here.
const PLAIN: &[&str] = &[
    "2 edges",
    "2 planes",
    "2 points",
    "3 points",
    "Add",
    "Angle",
    "At a point",
    "Axis",
    "Axis + plane",
    "Bodies",
    "Body center",
    "Chamfer",
    "Circle",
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
    "Edge + point",
    "Edge or face",
    "Equal",
    "Fillet",
    "Flat",
    "Flip",
    "Free move",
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
    "Path",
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
    "Screw",
    "Second angle",
    "Section size",
    "Simple",
    "Size + angle",
    "Sketch",
    "Sliding 0.2 mm",
    "Snap size",
    "Spacing",
    "Square",
    "Steps",
    "Subtract",
    "Symmetric",
    "Teeth",
    "Thickness",
    "Tight 0.1 mm",
    "Tilt",
    "Tip angle",
    "To face",
    "Turn",
    "Two sides",
    "Two sizes",
    "Vertex",
    "Whole face",
    "Whole path",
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

fn is_option(control: &Shows) -> bool {
    // The blank box beside an unchecked limit only holds the place of its number.
    matches!(control.role, Role::Choice | Role::Check | Role::Number) && !control.name.is_empty()
}

/// Presses every choice of the open dialog once and notes in `plain` the options without a card
/// on the way, with the dialogs that have them.
fn walk<'a>(at: &'a str, app: &mut WorkspaceHarness, plain: &mut BTreeMap<String, Vec<&'a str>>) {
    let mut pressed = BTreeSet::new();
    loop {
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
    for step in [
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
    ] {
        part.msg(&format!("add:{step}"));
        if ["sweep", "coil", "hole"].contains(&step) {
            part.msg("moreoptions");
        }
        if step == "pattern" {
            part.msg("psecond:on");
        }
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
    assert_eq!(bottom, "A hole through everything has no bottom");
}
