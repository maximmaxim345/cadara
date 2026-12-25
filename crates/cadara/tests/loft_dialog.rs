//! The Loft dialog driven without a window: sections that are a sketch's Point.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::loft::{Loft, LoftEnd};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::pick_list::PickCandidate;

/// A spot in the 40 x 25 mm rectangle on XY.
const IN_THE_BASE: [f64; 3] = [35.0, 20.0, 0.0];
/// The Point sketched 30 mm above the rectangle.
const THE_POINT: [f64; 3] = [20.0, 12.0, 30.0];
/// A spot in the 10 mm square sketched 50 mm above the rectangle.
const IN_THE_SQUARE: [f64; 3] = [22.0, 14.0, 50.0];

fn steps(part: &WorkspaceHarness) -> usize {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().len()
}

/// A sketch on a datum `height` above XY, drawn by `draw`.
fn sketch_at(part: &mut WorkspaceHarness, height: u32, draw: impl FnOnce(&mut WorkspaceHarness)) {
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
    let datum = steps(part) - 1;
    part.msg(&format!("row:{datum}"));
    part.msg("add:sketch");
    draw(part);
    part.msg("finish");
}

/// The rectangle on XY and the Point above it, with the Loft dialog open and picking sections.
fn loft_over_a_point(points: &[(f64, f64)]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    sketch_at(&mut part, 30, |part| {
        part.msg("tool:point");
        for (x, y) in points {
            part.click_sketch(*x, *y);
        }
    });
    part
}

fn open_loft(part: &mut WorkspaceHarness) {
    part.msg("view:iso");
    part.msg("fit");
    part.msg("escape");
    part.msg("add:loft");
}

fn drafted(part: &WorkspaceHarness) -> Loft {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.clone().expect("the dialog is open");
    match draft.item.operation {
        ModelingOperation::Loft(loft) => loft,
        other => panic!("expected a loft, got {other:?}"),
    }
}

fn dumped(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line in {:#?}", part.dump()))
}

#[test]
fn a_click_on_a_sketch_point_makes_it_the_last_section() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    part.click_world(THE_POINT);
    let loft = drafted(&part);
    assert_eq!(loft.sections.len(), 2);
    assert_eq!(loft.points.len(), 1);
    assert_eq!(loft.points[0].sketch, loft.sections[1]);
    let fields = dumped(&part, "debug dump fields:");
    assert!(fields.contains("1 sketch and 1 point"), "{fields}");

    assert!(
        loft.follows_turns && loft.makes_planes,
        "a new loft carries both marks"
    );

    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!((volume - 10_000.0).abs() < 1.0, "{volume}");
}

#[test]
fn clicking_a_picked_point_again_takes_it_out() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    open_loft(&mut part);
    part.click_world(THE_POINT);
    part.click_world(IN_THE_BASE);
    let first = drafted(&part);
    assert_eq!(first.points[0].sketch, first.sections[0]);
    part.click_world(THE_POINT);
    assert_eq!(drafted(&part).sections, first.sections[1..]);
    assert!(drafted(&part).points.is_empty());
    part.click_world(THE_POINT);
    let moved = drafted(&part);
    assert_eq!(moved.sections, [first.sections[1], first.sections[0]]);
}

#[test]
fn a_sketch_with_two_points_gives_no_section() {
    let mut part = loft_over_a_point(&[(20.0, 12.0), (5.0, 5.0)]);
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    let before = drafted(&part);
    part.click_world(THE_POINT);
    assert!(drafted(&part).points.is_empty());
    assert_eq!(drafted(&part).sections, before.sections);
}

#[test]
fn a_point_between_two_regions_says_why_and_the_next_order_builds() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    sketch_at(&mut part, 50, |part| {
        part.msg("tool:rect");
        part.click_sketch(15.0, 7.0);
        part.click_sketch(25.0, 17.0);
    });
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    part.click_world(THE_POINT);
    part.click_world(IN_THE_SQUARE);
    let loft = drafted(&part);
    assert_eq!(loft.sections.len(), 3);
    assert_eq!(loft.points[0].sketch, loft.sections[1]);
    // The next frame shows what the build said.
    part.msg("fit");
    let status = part.dump().join("\n");
    assert!(
        status.contains("A point can only be the first or the last section."),
        "{status}"
    );
    part.click_world(THE_POINT);
    part.click_world(THE_POINT);
    let ordered = drafted(&part);
    assert_eq!(
        ordered.sections,
        [loft.sections[0], loft.sections[2], loft.sections[1]]
    );
    part.msg("fit");
    let status = part.dump().join("\n");
    assert!(!status.contains("A point can only"), "{status}");
}

#[test]
fn an_accepted_loft_shows_its_point_as_picked_when_edited() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    part.click_world(THE_POINT);
    let made = drafted(&part);
    part.msg("accept");
    let loft = steps(&part) - 1;
    part.msg(&format!("edit:{loft}"));
    assert_eq!(drafted(&part), made);
    assert_eq!(part.view_state().view.picked_points.len(), 1);
    assert_eq!(part.view_state().view.picked_regions.len(), 1);
}

#[test]
fn a_picked_point_can_be_clicked_out_after_more_was_drawn() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    part.click_world(THE_POINT);
    let made = drafted(&part);
    part.msg("accept");
    let loft = steps(&part) - 1;
    part.msg(&format!("edit:{}", loft - 1));
    part.msg("tool:point");
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg(&format!("edit:{loft}"));
    assert_eq!(drafted(&part), made);
    part.click_world(THE_POINT);
    assert_eq!(drafted(&part).sections, made.sections[..1]);
    assert!(drafted(&part).points.is_empty());
    // It is no section any more, so it can't come back.
    part.click_world(THE_POINT);
    assert_eq!(drafted(&part).sections, made.sections[..1]);
}

#[test]
fn a_region_with_two_points_lies_between_them() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    sketch_at(&mut part, 60, |part| {
        part.msg("tool:point");
        part.click_sketch(20.0, 12.0);
    });
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    let region = drafted(&part).sections[0];
    part.click_world(THE_POINT);
    part.click_world([20.0, 12.0, 60.0]);
    let loft = drafted(&part);
    assert_eq!(loft.points.len(), 2);
    assert_eq!(
        loft.sections,
        [loft.points[0].sketch, region, loft.points[1].sketch]
    );
}

#[test]
fn the_pick_list_offers_a_point_over_a_region() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    open_loft(&mut part);
    part.msg("view:top");
    let over_both = part.on_screen(THE_POINT);
    part.move_to(over_both);
    part.msg("picklist");
    let candidates = part.view_state().tools.pick_list.as_ref().map_or_else(
        || panic!("the pick list opened"),
        |list| list.candidates.clone(),
    );
    assert!(
        matches!(
            candidates[..],
            [PickCandidate::Point(..), PickCandidate::Region(..)]
        ),
        "{candidates:?}"
    );
    part.msg("pickchoose:0");
    let loft = drafted(&part);
    assert_eq!(loft.points.len(), 1);
    assert_eq!(loft.sections, [loft.points[0].sketch]);
}

#[test]
fn a_closed_loft_waits_for_a_third_section() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    sketch_at(&mut part, 50, |part| {
        part.msg("tool:rect");
        part.click_sketch(15.0, 7.0);
        part.click_sketch(25.0, 17.0);
    });
    open_loft(&mut part);
    part.click_world(IN_THE_BASE);
    part.click_world(IN_THE_SQUARE);
    let before = steps(&part);
    part.msg("closed");
    assert!(drafted(&part).closed);
    part.msg("accept");
    assert!(drafted(&part).closed, "the dialog waits");
    part.msg("undo");
    assert!(!drafted(&part).closed);
    part.msg("accept");
    assert_eq!(steps(&part), before + 1);
}

#[test]
fn a_closed_loft_numbers_its_sections_in_the_order_they_were_picked() {
    let mut part = loft_over_a_point(&[(20.0, 12.0)]);
    sketch_at(&mut part, 50, |part| {
        part.msg("tool:rect");
        part.click_sketch(15.0, 7.0);
        part.click_sketch(25.0, 17.0);
    });
    open_loft(&mut part);
    part.click_world(IN_THE_SQUARE);
    part.click_world(IN_THE_BASE);
    let numbered = |part: &WorkspaceHarness| {
        part.dump()
            .into_iter()
            .find(|line| line.starts_with("debug dump sections:"))
    };
    assert_eq!(numbered(&part), None);
    part.msg("closed");
    let [square, base] = [[20.0, 12.0, 50.0], [20.0, 12.5, 0.0]].map(|at| part.on_screen(at));
    let line = numbered(&part).expect("a closed loft numbers its sections");
    let spots: Vec<iced::Point> = line
        .split('(')
        .skip(1)
        .map(|spot| {
            let (x, rest) = spot.split_once(", ").unwrap();
            let y = rest.split(')').next().unwrap();
            iced::Point::new(x.parse().unwrap(), y.parse().unwrap())
        })
        .collect();
    assert!(line.contains(" 1=(") && line.contains(" 2=("), "{line}");
    assert!(spots[0].distance(square) < 5.0, "{line}, not {square}");
    assert!(spots[1].distance(base) < 5.0, "{line}, not {base}");
}

#[test]
fn an_accepted_closed_loft_shows_its_numbers_when_edited() {
    let mut part = WorkspaceHarness::part();
    for (plane, x) in [("xz", 20.0), ("yz", 20.0), ("xz", -20.0)] {
        part.msg("add:sketch");
        part.msg(&format!("plane:{plane}"));
        part.msg("tool:circle");
        part.click_sketch(x, 0.0);
        part.click_sketch(x + 5.0, 0.0);
        part.msg("finish");
    }
    open_loft(&mut part);
    for at in [[21.0, 0.0, 2.0], [0.0, 21.0, 2.0], [-21.0, 0.0, 2.0]] {
        part.click_world(at);
    }
    part.msg("closed");
    let all_numbered = |part: &WorkspaceHarness| {
        let line = dumped(part, "debug dump sections:");
        assert!(
            [" 1=(", " 2=(", " 3=("].iter().all(|n| line.contains(n)),
            "{line}"
        );
    };
    all_numbered(&part);
    part.msg("accept");
    let no_dialog = part.dump();
    assert!(!no_dialog.iter().any(|l| l.contains("dump sections:")));
    part.msg(&format!("edit:{}", steps(&part) - 1));
    all_numbered(&part);
}

#[test]
fn a_loft_of_an_older_build_stays_unmarked_after_its_dialog() {
    let archive = include_bytes!("data/baselines/closed-loft.cadara");
    let data = serde_json::from_str("\"8c003f70-d0ad-4010-857d-5f6cd51b48cd\"").unwrap();
    let mut part = WorkspaceHarness::import(archive, data);
    let loft = steps(&part) - 1;
    for change in [None, Some("closed"), Some("emode:newbody")] {
        part.msg(&format!("edit:{loft}"));
        let draft = drafted(&part);
        assert!(!draft.follows_turns && !draft.makes_planes);
        if let Some(change) = change {
            part.msg(change);
        }
        part.msg("accept");
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let ModelingOperation::Loft(saved) = &data.persistent.steps()[loft].operation else {
            panic!("the last step is the loft");
        };
        assert!(
            !saved.follows_turns && !saved.makes_planes,
            "after {change:?}"
        );
    }
}

/// A 40 x 25 x 10 mm block with a sketch along the edges of its top, and a square 50 mm up.
fn block_under_a_square() -> WorkspaceHarness {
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
    for (height, from, to) in [
        (10, (0.0, 0.0), (40.0, 25.0)),
        (50, (15.0, 7.0), (25.0, 17.0)),
    ] {
        sketch_at(&mut part, height, |part| {
            part.msg("tool:rect");
            part.click_sketch(from.0, from.1);
            part.click_sketch(to.0, to.1);
        });
    }
    part
}

#[test]
fn a_loft_goes_on_from_the_block_with_the_typed_weight() {
    let mut part = block_under_a_square();
    open_loft(&mut part);
    part.click_world([35.0, 20.0, 10.0]);
    part.click_world(IN_THE_SQUARE);
    assert_eq!(drafted(&part).sections.len(), 2);
    assert_eq!(drafted(&part).start, LoftEnd::Free);
    part.msg("loftstart:tangent");
    assert_eq!(drafted(&part).start, LoftEnd::Tangent { weight: 1.0 });
    part.msg("value:start_weight=2.5");
    assert_eq!(drafted(&part).start, LoftEnd::Tangent { weight: 2.5 });

    // Closed hides both ends and gives them back.
    part.msg("closed");
    assert!(!drafted(&part).has_ends());
    part.msg("closed");
    assert_eq!(drafted(&part).start, LoftEnd::Tangent { weight: 2.5 });

    part.msg("loftend:tangent");
    part.msg("fit");
    let status = part.dump().join("\n");
    let reason = "The last section has an edge without a face beside it.";
    assert!(status.contains(reason), "{status}");
    part.msg("loftend:free");
    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.solids().len(), 1);
}
