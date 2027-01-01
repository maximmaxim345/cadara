//! A finger that lands right beside a value box in the view opens it, or keeps typing into it, and
//! never reaches the model below.
#![cfg(debug_driver)]

#[path = "common/player.rs"]
mod player;

use cadara_lib::harness::ShellHarness;
use iced::{Point, Vector};
use player::{serial, Player, PHONE};

const TABLET: (f32, f32) = (820.0, 1180.0);
/// How far a tap misses the drawn box, which is 28 px high.
const MISS: f32 = 14.0 + 6.0;

/// Somebody who works with a finger in an empty part, in a window of `size`.
fn part(size: (f32, f32)) -> Player {
    let mut shell = ShellHarness::new();
    shell.resize(size.0, size.1);
    shell.density(true);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.settle_page();
    Player {
        shell,
        touch: true,
        window: size,
        pressed: Vec::new(),
        sides: [-15.0, 15.0],
    }
}

/// The open Extrude of a plate of 60 by 30 by 12 mm, in a window of `size`.
fn plate(size: (f32, f32)) -> Player {
    let mut player = part(size);
    for msg in ["add:sketch", "plane:xy", "tool:rect"] {
        player.shell.workspace_msg(msg);
    }
    // Let the camera face the sketch before projecting the first corner.
    player.shell.settle_page();
    for (x, y) in [(-30.0, -15.0), (30.0, 15.0)] {
        let corner = player.shell.sketch_point(x, y);
        player.press(corner);
    }
    player.shell.workspace_msg("finish");
    // Extrude can pick the sketch's profile only once its build has landed.
    player.shell.settle_builds();
    player.shell.workspace_msg("add:extrude");
    player.shell.workspace_msg("value:12");
    player.shell.settle_builds();
    player.shell.settle_page();
    player
}

fn dumped(player: &Player, start: &str) -> String {
    let dump = player.shell.dump();
    let line = dump.iter().find(|line| line.starts_with(start));
    line.unwrap_or_else(|| panic!("no `{start}` in {dump:#?}"))
        .clone()
}

/// The middle of the step's value box and whether it is typed into.
fn value_box(player: &Player) -> (Point, bool) {
    let line = dumped(player, "debug dump value box: at=(");
    let at = &line[line.find('(').expect("a point") + 1..line.find(')').expect("a point")];
    let (x, y) = at.split_once(", ").expect("two numbers");
    let number = |text: &str| text.parse().expect("a number");
    (
        Point::new(number(x), number(y)),
        line.ends_with("editing=true"),
    )
}

#[test]
fn a_tap_beside_the_depth_box_opens_it() {
    let _serial = serial();
    for size in [TABLET, PHONE] {
        for miss in [-MISS, MISS] {
            let mut player = plate(size);
            let (at, _) = value_box(&player);

            player.press(at + Vector::new(20.0, miss));

            let off = format!("{miss} px off the box in {size:?}");
            assert!(value_box(&player).1, "{off}");
            let (at, _) = value_box(&player);
            let field = player.shell.typed_field().expect("the field has the caret");

            // Beside the label, which lies left of the field in the same box.
            player.press(Point::new(field.x - 12.0, at.y + miss));

            assert!(value_box(&player).1, "a second tap {off}");
            assert!(player.shell.typed_field().is_some(), "a second tap {off}");
            let before = dumped(&player, "debug dump numbers:");
            player.shell.page_type("7");
            let typed = dumped(&player, "debug dump numbers:");
            assert_ne!(typed, before, "a second tap {off}");
        }
    }
}

#[test]
fn a_tap_beside_the_box_of_a_fillet_keeps_its_edges() {
    let _serial = serial();
    for step in ["fillet", "chamfer"] {
        for size in [TABLET, PHONE] {
            for miss in [-MISS, MISS] {
                let mut player = plate(size);
                player.shell.workspace_msg("accept");
                player.shell.workspace_msg(&format!("add:{step}"));
                player.shell.settle_page();
                let edge = player.shell.world_point([0.0, -15.0, 12.0]);
                player.press(edge);
                // The box shows once the step is built.
                player.shell.settle_builds();
                player.shell.settle_page();
                let picked = dumped(&player, "debug dump fields:");
                assert!(picked.contains("Edges=Some(\"1 edge\")"), "{picked}");
                let (at, _) = value_box(&player);

                player.press(at + Vector::new(0.0, miss));

                let off = format!("{miss} px off the box of a {step} in {size:?}");
                assert_eq!(dumped(&player, "debug dump fields:"), picked, "{off}");
                assert!(value_box(&player).1, "{off}");
            }
        }
    }
}

/// The text typed into a size of the shape being drawn.
fn typed_size(player: &Player) -> String {
    let line = dumped(player, "debug dump drawsize:");
    let text = &line[line.find("text=").expect("the typed text") + 5..];
    text.split(" sizes=").next().unwrap_or_default().to_owned()
}

#[test]
fn a_tap_beside_the_open_size_of_a_shape_keeps_typing() {
    let _serial = serial();
    for (tool, label) in [("rect", "Width 0 mm"), ("circle", "\u{2300} 0 mm")] {
        for size in [TABLET, PHONE] {
            for miss in [-MISS, MISS] {
                let mut player = part(size);
                for msg in ["add:sketch", "plane:xy", &format!("tool:{tool}")] {
                    player.shell.workspace_msg(msg);
                }
                player.shell.settle_page();
                let first = player.shell.sketch_point(0.0, 0.0);
                player.press(first);
                player.press_text(label);
                player.shell.page_type("40");
                let field = player.shell.typed_field().expect("the size is typed into");
                assert_eq!(typed_size(&player), "Some(\"40\")");
                let draft = dumped(&player, "debug dump draft:");

                player.press(field.center() + Vector::new(0.0, miss));
                player.shell.page_type("5");

                let off = format!("{miss} px off the size of a {tool} in {size:?}");
                assert!(typed_size(&player).contains('5'), "{off}");
                assert!(player.shell.typed_field().is_some(), "{off}");
                assert_eq!(dumped(&player, "debug dump draft:"), draft, "{off}");
            }
        }
    }
}
