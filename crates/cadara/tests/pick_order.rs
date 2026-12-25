//! The picks made before a tool opens fill its fields in the order of their clicks.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::chamfer::ChamferTarget;
use modeling_module::operation::datum::DatumKind;
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::pattern::AxisRef;
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::{TopoName, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::SelectedPick;

/// Two boxes side by side, 10 and 20 mm tall, as two bodies seen from above.
fn two_boxes() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for (left, height) in [(0.0, "10"), (40.0, "20")] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(left, 0.0);
        part.click_sketch(left + 20.0, 20.0);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg("emode:newbody");
        part.msg(&format!("value:{height}"));
        part.msg("accept");
    }
    part.msg("view:top");
    part.msg("fit");
    part
}

fn drafted(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.clone().expect("a dialog is open");
    draft.item.operation
}

/// Clicks each point of `at`, returning what each click selected.
fn click_each(part: &mut WorkspaceHarness, at: &[[f64; 3]]) -> Vec<SelectedPick> {
    let mut clicked: Vec<SelectedPick> = Vec::new();
    for point in at {
        part.click_world(*point);
        let new = part
            .view_state()
            .view
            .selected
            .iter()
            .find(|pick| !clicked.contains(pick))
            .cloned();
        clicked.push(new.unwrap_or_else(|| panic!("a click at {point:?} selects nothing new")));
    }
    clicked
}

fn names(picks: &[SelectedPick]) -> Vec<TopoName> {
    picks.iter().map(|pick| pick.name.clone()).collect()
}

fn names_of(references: &[TopoRef]) -> Vec<TopoName> {
    references.iter().map(|r| r.name.clone()).collect()
}

/// `points` and the same in reverse, one of which no order by name matches.
fn both_ways(points: &[[f64; 3]]) -> [Vec<[f64; 3]>; 2] {
    let reversed = points.iter().rev().copied().collect();
    [points.to_vec(), reversed]
}

/// The top edges of the first box.
const TOP_EDGES: [[f64; 3]; 4] = [
    [10.0, 0.0, 10.0],
    [20.0, 10.0, 10.0],
    [10.0, 20.0, 10.0],
    [0.0, 10.0, 10.0],
];
const TOPS: [[f64; 3]; 2] = [[10.0, 10.0, 10.0], [50.0, 10.0, 20.0]];

#[test]
fn fillet_and_chamfer_take_the_edges_in_the_order_of_the_clicks() {
    for points in both_ways(&TOP_EDGES) {
        for tool in ["add:fillet", "add:chamfer"] {
            let mut part = two_boxes();
            let clicked = click_each(&mut part, &points);
            part.msg(tool);
            let edges = match drafted(&part) {
                ModelingOperation::Fillet(fillet) => match fillet.target {
                    FilletTarget::Edges(edges) => edges,
                    other => panic!("the fillet takes edges, not {other:?}"),
                },
                ModelingOperation::Chamfer(chamfer) => {
                    let ChamferTarget::Edges(edges) = chamfer.target;
                    edges
                }
                other => panic!("{tool} opened {other:?}"),
            };
            assert_eq!(names_of(&edges), names(&clicked), "{tool} {points:?}");
        }
    }
}

#[test]
fn a_face_stands_for_its_edges_where_it_was_clicked() {
    let mut part = two_boxes();
    let clicked = click_each(
        &mut part,
        &[[40.0, 10.0, 20.0], TOPS[0], [60.0, 10.0, 20.0]],
    );
    part.msg("add:chamfer");
    let ModelingOperation::Chamfer(chamfer) = drafted(&part) else {
        panic!("a Chamfer dialog");
    };
    let ChamferTarget::Edges(edges) = chamfer.target;
    let edges = names_of(&edges);
    assert_eq!(edges.len(), 6, "two edges and the four of the face");
    assert_eq!(edges.first(), Some(&clicked[0].name));
    assert_eq!(edges.last(), Some(&clicked[2].name));
}

#[test]
fn shell_and_extrude_take_the_faces_in_the_order_of_the_clicks() {
    for points in both_ways(&TOPS) {
        for tool in ["add:shell", "add:extrude"] {
            let mut part = two_boxes();
            let clicked = click_each(&mut part, &points);
            part.msg(tool);
            let faces = match drafted(&part) {
                ModelingOperation::Shell(shell) => shell.faces,
                ModelingOperation::Extrude(extrude) => extrude.faces,
                other => panic!("{tool} opened {other:?}"),
            };
            assert_eq!(names_of(&faces), names(&clicked), "{tool} {points:?}");
        }
    }
}

#[test]
fn combine_takes_the_body_clicked_first_as_its_target() {
    for points in both_ways(&TOPS) {
        let mut part = two_boxes();
        let clicked = click_each(&mut part, &points);
        part.msg("add:combine");
        let ModelingOperation::Combine(combine) = drafted(&part) else {
            panic!("a Combine dialog");
        };
        let model = model_cache::ModelCache::new(modules::kinds())
            .built(part.view(), part.data())
            .expect("the part builds");
        let body = |pick: &SelectedPick| model.body_of_face(&pick.name).map(|b| b.id.clone());
        assert_eq!(combine.target, body(&clicked[0]), "{points:?}");
        assert_eq!(
            combine.tools,
            Vec::from_iter(body(&clicked[1])),
            "{points:?}"
        );
    }
}

#[test]
fn a_midway_datum_takes_the_face_clicked_first_as_its_first_plane() {
    for points in both_ways(&TOPS) {
        let mut part = two_boxes();
        let clicked = click_each(&mut part, &points);
        part.msg("add:datum");
        let ModelingOperation::Datum(datum) = drafted(&part) else {
            panic!("a Datum dialog");
        };
        let DatumKind::Midway { second } = datum.kind else {
            panic!("two faces make a Midway datum, not {:?}", datum.kind);
        };
        let face = |plane: Option<SketchPlane>| match plane {
            Some(SketchPlane::Face { reference, .. }) => reference.name,
            other => panic!("expected a face, got {other:?}"),
        };
        assert_eq!(
            [face(Some(datum.base)), face(second)].as_slice(),
            names(&clicked),
            "{points:?}"
        );
    }
}

/// Two shown sketches with a rectangle each, side by side seen from above.
fn two_sketches() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for left in [0.0, 40.0] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(left, 0.0);
        part.click_sketch(left + 20.0, 20.0);
        part.msg("finish");
    }
    part.msg("view:top");
    part.msg("fit");
    part
}

#[test]
fn a_loft_takes_its_sections_in_the_order_of_the_clicks() {
    for points in both_ways(&[[10.0, 10.0, 0.0], [50.0, 10.0, 0.0]]) {
        let mut part = two_sketches();
        for point in &points {
            part.click_world(*point);
        }
        let regions = part.view_state().view.picked_regions.clone();
        assert_eq!(regions.len(), 2, "{points:?}");
        part.msg("add:loft");
        let ModelingOperation::Loft(loft) = drafted(&part) else {
            panic!("a Loft dialog");
        };
        assert_eq!(loft.sections, [regions[0].0, regions[1].0], "{points:?}");
    }
}

#[test]
fn an_axis_field_takes_the_line_clicked_first() {
    for points in both_ways(&[[10.0, 0.0, 0.0], [60.0, 10.0, 0.0]]) {
        let mut part = two_sketches();
        for point in &points {
            part.click_world(*point);
        }
        let curves = part.view_state().view.picked_curves.clone();
        assert_eq!(curves.len(), 2, "{points:?}");
        part.msg("add:revolve");
        let ModelingOperation::Revolve(revolve) = drafted(&part) else {
            panic!("a Revolve dialog");
        };
        let (sketch, entity) = curves[0];
        assert_eq!(
            revolve.axis.map(|axis| axis.reference),
            Some(AxisRef::SketchLine { sketch, entity }),
            "{points:?}"
        );
    }
}
