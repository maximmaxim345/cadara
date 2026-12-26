//! What the Convert to sheet dialog reads from the body behind its face and makes of its picks.

use modeling_module::number::Number;
use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::sketch::Plane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::tool::contour_flange::Sheet;
use modeling_module::tool::convert_to_sheet::{size_to_walls, start};
use modeling_module::tool::sizes::Rounding;
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;

mod common;
use common::hollow::{boxed, cut, face_to, reference, solid, DOWN, FRONT, RECT, UP};

/// The middle of the edge a reference stands for.
fn middle(built: &BuiltModel, edge: &TopoRef) -> [i64; 3] {
    let edge = built.names.resolve_single(edge).and_then(Shape::as_edge);
    let at = &edge
        .expect("the edge is there")
        .sample(3)
        .expect("it has points")[1];
    #[allow(clippy::cast_possible_truncation)]
    [at.x(), at.y(), at.z()].map(|at| at.round() as i64)
}

fn edge_at(built: &BuiltModel, at: [i64; 3]) -> TopoRef {
    let mut edges = built
        .shape
        .edges()
        .map(|edge| reference(built, &Shape::from_edge(&edge)));
    let edge = edges.find(|edge| middle(built, edge) == at);
    edge.unwrap_or_else(|| panic!("no edge at {at:?}"))
}

fn face(built: &BuiltModel, out: [f64; 3]) -> TopoRef {
    reference(built, &Shape::from_face(&face_to(built, out)))
}

#[test]
fn the_floor_of_a_box_proposes_its_four_edges() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, DOWN))
        .expect("it is hollow");
    assert!((sheet.thickness() - 2.0).abs() < 1e-9);
    let bends = sheet.proposed(&ConvertToSheet::default());
    let at: Vec<_> = bends.iter().map(|edge| middle(&built, edge)).collect();
    // The long ones first.
    assert_eq!(at.len(), 4);
    let mut long = at[..2].to_vec();
    long.sort_unstable();
    assert_eq!(long, [[50, 0, 0], [50, 60, 0]]);
    let mut short = at[2..].to_vec();
    short.sort_unstable();
    assert_eq!(short, [[0, 30, 0], [100, 30, 0]]);
    assert_eq!(bends, sheet.proposed(&ConvertToSheet::default()));
}

#[test]
fn a_wall_two_bends_away_hangs_on_the_longest_edge() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, FRONT))
        .expect("it is hollow");
    let at: Vec<_> = sheet
        .proposed(&ConvertToSheet::default())
        .iter()
        .map(|edge| middle(&built, edge))
        .collect();
    assert_eq!(at.len(), 4);
    assert!(at.contains(&[50, 60, 0]), "{at:?}");
}

#[test]
fn a_block_and_a_plate_have_nothing_to_propose() {
    for depth in [2.0, 40.0] {
        let built = solid(Plane::XY, &RECT, depth).build();
        assert!(built.hollow_sheet(&face(&built, DOWN)).is_none());
    }
}

#[test]
fn an_edge_picked_by_hand_takes_the_place_of_the_one_its_wall_hung_on() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, DOWN))
        .expect("it is hollow");
    let before = sheet.proposed(&ConvertToSheet::default());
    let upright = edge_at(&built, [0, 0, 20]);
    let picked = [before.as_slice(), std::slice::from_ref(&upright)].concat();
    let (bends, missed) = sheet.settled(&before, &picked);
    assert!(!missed);
    assert_eq!(bends.len(), 4);
    assert!(bends.contains(&upright));
    let gone: Vec<_> = before.iter().filter(|edge| !bends.contains(edge)).collect();
    let [gone] = gone.as_slice() else {
        panic!("{gone:?}");
    };
    // Picked again, the first edge comes back in place of the upright one.
    let picked = [bends.as_slice(), std::slice::from_ref(*gone)].concat();
    let (back, _) = sheet.settled(&bends, &picked);
    assert!(back.contains(gone) && !back.contains(&upright));
}

#[test]
fn the_other_line_of_a_bent_edge_takes_it_out() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, DOWN))
        .expect("it is hollow");
    let before = sheet.proposed(&ConvertToSheet::default());
    let inner = edge_at(&built, [50, 2, 2]);
    let picked = [before.as_slice(), &[inner]].concat();
    let (bends, missed) = sheet.settled(&before, &picked);
    assert!(!missed);
    assert_eq!(bends.len(), 3);
    assert!(bends.iter().all(|edge| middle(&built, edge) != [50, 0, 0]));
}

#[test]
fn several_edges_at_once_leave_those_that_are_bent() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, DOWN))
        .expect("it is hollow");
    let before = sheet.proposed(&ConvertToSheet::default());
    // The lines around the front wall on its inside, as a click on that face brings them.
    let lines = [[2, 2, 21], [98, 2, 21], [50, 2, 2], [50, 2, 40]];
    let lines = lines.map(|at| edge_at(&built, at));
    for turn in 0..lines.len() {
        let mut lines = lines.clone();
        lines.rotate_left(turn);
        for turned in 0..before.len() {
            let mut before = before.clone();
            before.rotate_left(turned);
            let picked = [before.as_slice(), &lines].concat();
            let (bends, missed) = sheet.settled(&before, &picked);
            assert!(missed, "the rim is no edge between walls");
            let mut at: Vec<_> = bends.iter().map(|edge| middle(&built, edge)).collect();
            at.sort_unstable();
            // The upright ones by their lines outside, as those stand for them.
            let hung = [[0, 0, 20], [50, 0, 0], [50, 60, 0], [100, 0, 20]];
            assert_eq!(at, hung, "{turn} {turned}");
        }
    }
}

#[test]
fn an_edge_is_stored_by_the_same_line_whichever_was_clicked() {
    let whole = boxed(&[UP]);
    // 10 wide through the front edge, which leaves two pieces of each of its lines.
    let slotted = cut(Plane::XY, (40.0, -1.0), (50.0, 10.0), 20.0);
    let long = [[50, 0, 0], [50, 2, 2]];
    let pieces = [[20, 0, 0], [75, 0, 0], [21, 2, 2], [74, 2, 2]];
    for (pd, lines) in [(whole, &long[..]), (slotted, &pieces)] {
        let built = pd.build();
        let floor = face(&built, DOWN);
        let sheet = built.hollow_sheet(&floor).expect("it is hollow");
        let before = sheet.proposed(&ConvertToSheet::default());
        let lines: Vec<TopoRef> = lines.iter().map(|at| edge_at(&built, *at)).collect();
        let stored = before.iter().find(|edge| lines.contains(edge));
        let stored = stored.expect("the front edge bends");
        for line in &lines {
            // Ripped and bent again.
            let rest: Vec<TopoRef> = before.iter().filter(|e| *e != stored).cloned().collect();
            let picked = [rest.as_slice(), std::slice::from_ref(line)].concat();
            let (bends, _) = sheet.settled(&rest, &picked);
            assert!(bends.contains(stored), "{:?}", middle(&built, line));
            // Picked with another line before the face.
            for other in &lines {
                let both = [line.clone(), other.clone()];
                assert_eq!(sheet.settled(&[], &both), (vec![stored.clone()], false));
            }
        }
    }
}

#[test]
fn both_sides_of_a_wall_propose_the_same_lines() {
    let built = boxed(&[UP]).build();
    let lines = |face: &TopoRef| {
        let sheet = built.hollow_sheet(face).expect("it is hollow");
        let mut bends = sheet.proposed(&ConvertToSheet::default());
        bends.sort_by_key(|edge| middle(&built, edge));
        bends
    };
    let inside = built.shape.faces().find(|face| {
        let at = face.outer_centroid().expect("the face has a middle");
        (at.z() - 2.0).abs() < 1e-6
    });
    let inside = Shape::from_face(&inside.expect("the box has a floor"));
    assert_eq!(
        lines(&reference(&built, &inside)),
        lines(&face(&built, DOWN))
    );
}

#[test]
fn an_edge_at_the_rim_is_told_and_left_out() {
    let built = boxed(&[UP]).build();
    let sheet = built
        .hollow_sheet(&face(&built, DOWN))
        .expect("it is hollow");
    let before = sheet.proposed(&ConvertToSheet::default());
    let picked = [before.as_slice(), &[edge_at(&built, [50, 0, 40])]].concat();
    assert_eq!(sheet.settled(&before, &picked), (before, true));
}

#[test]
fn a_new_conversion_takes_its_sizes_from_the_walls_and_the_last_sheet() {
    let last = Sheet {
        thickness: Some(1.0),
        bend_radius: 1.5,
    };
    let mut convert = ConvertToSheet::default();
    start(&mut convert, Some(last));
    assert!((convert.bend_radius - 1.5).abs() < 1e-12);
    size_to_walls(&mut convert, 3.0, None, Rounding::Millimeters);
    let sizes = [convert.bend_radius, convert.relief];
    assert_eq!(sizes, [3.0, 3.0]);
    assert!(convert.gap > 0.0 && convert.gap <= 1.0);
    size_to_walls(&mut convert, 3.0, Some(last), Rounding::Millimeters);
    assert!((convert.bend_radius - 1.5).abs() < 1e-12);
}

#[test]
fn every_number_of_a_conversion_reads_back_what_was_entered() {
    let mut operation = ModelingOperation::ConvertToSheet(ConvertToSheet::default());
    let numbers = Number::of(&operation).to_vec();
    assert_eq!(
        numbers,
        [Number::BendRadius, Number::CornerGap, Number::Relief]
    );
    for (number, value) in numbers.iter().zip([1.5, 0.25, 3.0]) {
        number.set(&mut operation, value);
        assert_eq!(number.get(&operation), Some(value));
    }
}
