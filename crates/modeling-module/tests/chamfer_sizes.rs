//! Chamfers of two distances and of a distance and an angle.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::expression::Parameter;
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{
    Chamfer, ChamferChange, ChamferSide, ChamferTarget, SecondSize, Uneven,
};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, ModelingTransaction, PersistentData,
};
use modeling_module::step_error::{ChamferError, Distances, Length, PickedEdge, WalkError};
use modeling_module::topo::name::{GeometryKey, NameTag, RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::Vector3;
use occara::shape::{Face, Shape};
use uuid::Uuid;
use web_time::Instant;

mod common;
use common::fillets::{
    cube, edge_at, previewed, rounded_cube, typed, BACK, BELOW, FILLET, FRONT, LEFT, RIM, UPRIGHT,
};
use common::{add, rect_sketch, Stopped};

/// The step the chamfer is, which `typed` types into.
const CHAMFER: u128 = FILLET;

/// The middles of faces of [`cube`].
const TOP: [f64; 3] = [5.0, 5.0, 10.0];
const FRONT_WALL: [f64; 3] = [5.0, 0.0, 5.0];
const BACK_WALL: [f64; 3] = [5.0, 10.0, 5.0];

fn face_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a face there");
    TopoRef {
        name: built.names.name_of(&face).expect("named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&face),
        adjacency: vec![],
    }
}

/// A chamfer of `edges` with the sides the app gives them.
fn chamfer(
    pd: &PersistentData,
    edges: &[[f64; 3]],
    distance: f64,
    size: Option<SecondSize>,
) -> Chamfer {
    let edges: Vec<TopoRef> = edges.iter().map(|&at| edge_at(pd, at)).collect();
    let sides = pd.build().chamfer_sides(&edges, &[]);
    Chamfer {
        uneven: size.map(|size| {
            Box::new(Uneven {
                size,
                sides,
                flip: false,
            })
        }),
        ..Chamfer::new(distance, ChamferTarget::Edges(edges))
    }
}

fn two(pd: &PersistentData, edges: &[[f64; 3]], distance: f64, second: f64) -> Chamfer {
    chamfer(pd, edges, distance, Some(SecondSize::Distance(second)))
}

fn at_angle(pd: &PersistentData, edges: &[[f64; 3]], distance: f64, degrees: f64) -> Chamfer {
    chamfer(
        pd,
        edges,
        distance,
        Some(SecondSize::Angle(degrees.to_radians())),
    )
}

/// `chamfer` with the distance on the face at `at` of every edge.
fn on_face(pd: &PersistentData, mut chamfer: Chamfer, at: [f64; 3]) -> Chamfer {
    let face = face_at(pd, at);
    for side in &mut chamfer.uneven.as_mut().expect("it has a second size").sides {
        side.face = face.clone();
    }
    chamfer
}

fn with(pd: &PersistentData, chamfer: Chamfer) -> PersistentData {
    let mut pd = pd.clone();
    add(&mut pd, CHAMFER, ModelingOperation::Chamfer(chamfer));
    pd
}

fn error_of(pd: &PersistentData, chamfer: Chamfer) -> WalkError {
    let built = with(pd, chamfer).build_with(&Stopped(Instant::now()));
    let [error] = built.errors.as_slice() else {
        panic!("{:?}", built.errors);
    };
    error.error.clone()
}

fn face(built: &BuiltModel, axis: usize, at: f64) -> Face {
    assert_eq!(built.errors, []);
    built
        .shape
        .faces()
        .find(|f| {
            let c = f.centroid().expect("faces have a centroid");
            ([c.x(), c.y(), c.z()][axis] - at).abs() < 1e-6
        })
        .expect("the model has a face there")
}

/// How far chamfers along the 10 long front edge cut into the top and into the front wall of a cube `height` high.
fn front_cuts(built: &BuiltModel, height: f64) -> [f64; 2] {
    let area = |face: Face| face.area().expect("faces have an area");
    [
        10.0 - area(face(built, 2, height)) / 10.0,
        height - area(face(built, 1, 0.0)) / 10.0,
    ]
}

fn assert_near(found: &[f64], expected: &[f64]) {
    assert!(
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
        "{found:?} instead of {expected:?}"
    );
}

fn edit(change: ChamferChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id: Uuid::from_u128(CHAMFER),
        change: ModelingChange::Chamfer(change),
    }
}

fn last_operation(pd: &PersistentData) -> &ModelingOperation {
    &pd.steps().last().expect("the chamfer was added").operation
}

#[test]
fn two_distances_cut_each_face_by_its_own() {
    let pd = cube();
    let built = with(&pd, two(&pd, &[FRONT], 1.0, 3.0)).build();
    assert_near(&front_cuts(&built, 10.0), &[1.0, 3.0]);
}

#[test]
fn flip_puts_the_distance_on_the_other_face() {
    let pd = cube();
    let mut chamfer = two(&pd, &[FRONT], 1.0, 3.0);
    chamfer.uneven.as_mut().expect("set above").flip = true;
    assert_near(&front_cuts(&with(&pd, chamfer).build(), 10.0), &[3.0, 1.0]);
}

#[test]
fn the_angle_is_measured_from_the_face_of_the_distance() {
    let pd = cube();
    let built = with(&pd, at_angle(&pd, &[FRONT], 3.0, 30.0)).build();
    assert_near(&front_cuts(&built, 10.0), &[3.0, 3.0_f64.sqrt()]);
}

/// The names of the faces the app puts the distance on for `edges` of `pd` with the sides `known`.
fn given(pd: &PersistentData, edges: &[TopoRef], known: &[ChamferSide]) -> Vec<TopoName> {
    let sides = pd.build().chamfer_sides(edges, known);
    assert_eq!(sides.len(), edges.len());
    sides.into_iter().map(|side| side.face.name).collect()
}

/// `edge` with the distance on the face at `at`.
fn lying(pd: &PersistentData, edge: &TopoRef, at: [f64; 3]) -> ChamferSide {
    ChamferSide {
        edge: edge.clone(),
        face: face_at(pd, at),
    }
}

/// The middles of the edges around the front wall of [`cube`].
const AROUND_FRONT: [[f64; 3]; 4] = [FRONT, [10.0, 0.0, 5.0], BELOW, UPRIGHT];

#[test]
fn the_distance_lies_on_the_face_pointing_most_up_or_down_then_front_or_back() {
    let pd = cube();
    for (edge, face) in [
        (FRONT, TOP),
        (UPRIGHT, FRONT_WALL),
        ([0.0, 5.0, 0.0], [5.0, 5.0, 0.0]),
    ] {
        let names = given(&pd, &[edge_at(&pd, edge)], &[]);
        assert_eq!(names, [face_at(&pd, face).name]);
    }
}

#[test]
fn an_edge_follows_the_first_edge_it_shares_a_face_with() {
    let pd = cube();
    let edges = AROUND_FRONT.map(|at| edge_at(&pd, at));
    // The top edge leaves the front wall to the other size, so every edge around it does.
    let away = [TOP, [10.0, 5.0, 5.0], [5.0, 5.0, 0.0], [0.0, 5.0, 5.0]];
    assert_eq!(
        given(&pd, &edges, &[]),
        away.map(|at| face_at(&pd, at).name)
    );
    let on_front = face_at(&pd, FRONT_WALL).name;
    assert_eq!(
        given(&pd, &edges, &[lying(&pd, &edges[0], FRONT_WALL)]),
        vec![on_front; 4]
    );
    // This edge shares the top with the first and the left wall with the second.
    let [first, second, third] = [FRONT, UPRIGHT, LEFT].map(|at| edge_at(&pd, at));
    let known = [
        lying(&pd, &first, TOP),
        lying(&pd, &second, [0.0, 5.0, 5.0]),
    ];
    assert_eq!(
        given(&pd, &[first, second, third], &known)[2],
        face_at(&pd, TOP).name
    );
}

/// The cube with a pocket 6 wide and 3 deep in its front wall.
fn with_pocket() -> PersistentData {
    let mut pd = cube();
    let outline = rect_sketch(SketchPlane::World(Plane::XZ), 300, (2.0, 2.0), (8.0, 8.0));
    add(&mut pd, 3, ModelingOperation::Sketch(outline));
    let depth = [3.0, -3.0].into_iter().find(|&depth| {
        let mut tried = pd.clone();
        add(&mut tried, 4, pocket(depth));
        tried.build().shape.volume() < 1000.0 - 1.0
    });
    add(&mut pd, 4, pocket(depth.expect("one way goes in")));
    pd
}

fn pocket(depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(3),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    })
}

#[test]
fn the_rim_of_a_pocket_in_a_wall_is_cut_evenly() {
    let pd = with_pocket();
    let rim = [
        [5.0, 0.0, 8.0],
        [8.0, 0.0, 5.0],
        [5.0, 0.0, 2.0],
        [2.0, 0.0, 5.0],
    ];
    let wall_left = |chamfer: Chamfer| {
        let built = with(&pd, chamfer).build();
        assert_eq!(built.warnings, []);
        face(&built, 1, 0.0).area().expect("faces have an area")
    };
    // The hole in the wall grows by the size lying on it, all around.
    assert_near(&[wall_left(two(&pd, &rim, 0.5, 1.0))], &[100.0 - 64.0]);
    let wall = face_at(&pd, [5.0, 0.0, 5.0]).name;
    let edges = rim.map(|at| edge_at(&pd, at));
    let known = ChamferSide {
        edge: edges[2].clone(),
        face: face_at(&pd, [5.0, 0.0, 5.0]),
    };
    assert_eq!(given(&pd, &edges, &[known]), vec![wall; 4]);
}

/// The first known edge on a chain decides for it, whatever the order of the picks.
#[test]
fn the_side_known_first_decides_for_a_chain() {
    let pd = rounded_cube();
    let rim = RIM.map(|at| edge_at(&pd, at));
    let wall = lying(&pd, &rim[1], [10.0, 3.0, 5.0]);
    let top = lying(&pd, &rim[0], face_center(&pd, 2, 10.0));
    let on_top = top.face.name.clone();
    let on_walls = [[3.0, 10.0, 5.0], [10.0, 3.0, 5.0]].map(|at| face_at(&pd, at).name);
    assert_eq!(
        given(&pd, &rim, &[wall.clone(), top.clone()]),
        on_walls.to_vec()
    );
    assert_eq!(given(&pd, &rim, &[top, wall]), vec![on_top; 2]);
}

/// The middle of the face of `pd` whose middle lies at `at` along `axis`.
fn face_center(pd: &PersistentData, axis: usize, at: f64) -> [f64; 3] {
    let c = face(&pd.build(), axis, at)
        .centroid()
        .expect("faces have a centroid");
    [c.x(), c.y(), c.z()]
}

#[test]
fn an_edge_keeps_the_side_it_has_when_another_is_picked() {
    let pd = cube();
    let [front, back] = [FRONT, BACK].map(|at| edge_at(&pd, at));
    let known = ChamferSide {
        edge: front.clone(),
        face: face_at(&pd, FRONT_WALL),
    };
    let sides = pd
        .build()
        .chamfer_sides(&[back, front], std::slice::from_ref(&known));
    assert_eq!(sides[1].face.name, known.face.name);
    // The front edge leaves the top to the other size.
    assert_eq!(sides[0].face.name, face_at(&pd, BACK_WALL).name);
}

#[test]
fn an_edge_whose_face_is_gone_gets_a_new_side_with_the_next_pick() {
    let pd = cube();
    let [front, back] = [FRONT, BACK].map(|at| edge_at(&pd, at));
    let known = ChamferSide {
        edge: front.clone(),
        face: face_at(&pd, BACK_WALL),
    };
    let sides = pd.build().chamfer_sides(&[front, back], &[known]);
    let top = face_at(&pd, TOP).name;
    assert_eq!([&sides[0].face.name, &sides[1].face.name], [&top, &top]);
}

#[test]
fn an_edge_takes_the_side_of_the_chain_it_lies_on() {
    let pd = rounded_cube();
    // The rim's arc turns about (6, 6) with radius 4.
    let on_arc = 6.0 + 8.0 / std::f64::consts::PI;
    let rim = [RIM[0], [on_arc, on_arc, 10.0], RIM[1]].map(|at| edge_at(&pd, at));
    // The walls of the rounded cube the two straight edges of the rim lie on.
    let walls = [[3.0, 10.0, 5.0], [10.0, 3.0, 5.0]].map(|at| face_at(&pd, at));
    let known = ChamferSide {
        edge: rim[0].clone(),
        face: walls[0].clone(),
    };
    let sides = pd.build().chamfer_sides(&rim, &[known]);
    assert!(
        sides[1].face.fingerprint.centroid[2] < 6.0,
        "{:?}",
        sides[1].face
    );
    assert_eq!(sides[2].face.name, walls[1].name);
}

#[test]
fn the_distance_keeps_its_side_along_a_chain_from_every_pick() {
    let pd = rounded_cube();
    let top_left = |edges: &[[f64; 3]]| {
        let built = with(&pd, two(&pd, edges, 1.0, 3.0)).build();
        face(&built, 2, 10.0).area().expect("faces have an area")
    };
    // The rim's straight edges are 6 long and its arc of radius 4 becomes one of radius 3 around the same center.
    let whole = 100.0 - (1.0 - std::f64::consts::FRAC_PI_4) * 16.0;
    let strip = 2.0f64.mul_add(6.0, std::f64::consts::FRAC_PI_4 * 7.0);
    for edges in [&RIM[..1], &RIM[1..], &RIM[..]] {
        let left = top_left(edges);
        assert!((left - (whole - strip)).abs() < 1e-3, "{left}");
    }
}

#[test]
fn the_side_stays_on_its_face_when_the_model_changes() {
    let pd = cube();
    let chamfer = on_face(&pd, two(&pd, &[FRONT], 1.0, 3.0), FRONT_WALL);
    let mut pd = with(&pd, chamfer);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 20.0,
        })),
    });
    assert_near(&front_cuts(&pd.build(), 20.0), &[3.0, 1.0]);
}

#[test]
fn a_side_is_told_by_the_name_of_its_face_when_the_number_given_by_position_changed() {
    let mut pd = cube();
    let rim = [FRONT, BACK, LEFT, [10.0, 5.0, 10.0]].map(|at| edge_at(&pd, at));
    let slopes = Chamfer::new(2.0, ChamferTarget::Edges(rim.to_vec()));
    add(&mut pd, 3, ModelingOperation::Chamfer(slopes));
    let pulled = Extrude {
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::Regions(vec![]),
        faces: vec![face_at(&pd, TOP)],
        ..Extrude::default()
    };
    add(&mut pd, 4, ModelingOperation::Extrude(pulled));

    let wall = [5.0, 2.0, 12.5];
    let mut chamfer = on_face(&pd, two(&pd, &[[5.0, 2.0, 15.0]], 1.0, 3.0), wall);
    let side = &mut chamfer.uneven.as_mut().expect("set above").sides[0].face;
    side.fingerprint.centroid[0] += 100.0;
    let NameTag::FaceExtrudeSide { index } = &mut side.name.tag else {
        panic!("{:?}", side.name);
    };
    *index += 1;
    let built = with(&pd, chamfer).build();
    let area = face(&built, 2, 15.0).area().expect("faces have an area");
    assert!((area - 6.0 * 3.0).abs() < 1e-6, "{area}");
}

/// Presses Looks right on the one warning of the chamfer of `pd`.
fn accepted(pd: &mut PersistentData) {
    let warnings = pd.build().warnings;
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:?}");
    };
    pd.apply(
        warning
            .accept
            .clone()
            .into_iter()
            .next()
            .expect("Looks right stores the sides"),
    );
}

#[test]
fn an_edge_without_a_stored_side_takes_the_one_the_app_would_give_it_and_warns() {
    let pd = cube();
    let mut chamfer = two(&pd, &[BACK, FRONT], 1.0, 3.0);
    let sides = chamfer.sides().to_vec();
    chamfer.uneven.as_mut().expect("set above").sides.remove(1);
    let mut pd = with(&pd, chamfer);
    let built = pd.build();
    assert_eq!(built.errors, []);
    let [warning] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings);
    };
    assert_eq!(
        warning.message,
        "1 picked edge had no face stored for the Distance, so the app chose one, check it."
    );
    assert_eq!(warning.pick_again, Some(missing_side(1)));
    accepted(&mut pd);
    let ModelingOperation::Chamfer(chamfer) = last_operation(&pd) else {
        panic!("{:?}", last_operation(&pd));
    };
    let names = |sides: &[ChamferSide]| -> Vec<TopoName> {
        sides.iter().map(|side| side.face.name.clone()).collect()
    };
    assert_eq!(names(chamfer.sides()), names(&sides));
    let chosen = &chamfer.sides()[1].face;
    assert!(matches!(chosen.selector, RefSelector::Near(_)));
    let after = pd.build();
    assert_eq!(after.warnings, []);
    assert_near(&[after.shape.volume()], &[built.shape.volume()]);
}

fn missing_side(edge: usize) -> WalkError {
    ChamferError::MissingSide {
        edge: PickedEdge(Some(edge)),
    }
    .into()
}

/// The top and the right edge of the front wall of the cube, whose stored sides lie on the top and on the front wall.
/// A fillet put before the chamfer joins the two into one chain.
fn joined_by_a_fillet(right_first: bool) -> PersistentData {
    let base = cube();
    let right = [10.0, 0.0, 5.0];
    let edges = if right_first {
        [right, FRONT]
    } else {
        [FRONT, right]
    };
    let mut chamfer = two(&base, &edges, 1.0, 3.0);
    for side in &mut chamfer.uneven.as_mut().expect("set above").sides {
        let on_top = side.edge.name == edge_at(&base, FRONT).name;
        side.face = face_at(&base, if on_top { TOP } else { FRONT_WALL });
    }
    let mut pd = base.clone();
    let between = edge_at(&base, [10.0, 5.0, 10.0]);
    let rounding = Fillet::new(4.0, FilletTarget::Edges(vec![between]));
    add(&mut pd, 3, ModelingOperation::Fillet(rounding));
    with(&pd, chamfer)
}

#[test]
fn the_first_pick_decides_for_edges_an_earlier_edit_joins_and_the_step_warns() {
    // What is left of the top and of the right wall, whose strips are as wide as the size lying on them.
    for (right_first, size) in [(false, 1.0), (true, 3.0)] {
        let mut pd = joined_by_a_fillet(right_first);
        let walls = |built: &BuiltModel| {
            [(2, 10.0), (0, 10.0)]
                .map(|(axis, at)| face(built, axis, at).area().expect("faces have an area"))
        };
        let built = pd.build();
        assert_near(&walls(&built), &[6.0 * (10.0 - size); 2]);
        let [warning] = built.warnings.as_slice() else {
            panic!("{:?}", built.warnings);
        };
        assert_eq!(
            warning.message,
            "1 picked edge runs smoothly into one picked before it, so its Distance lies on the same side as there, check it."
        );
        assert_eq!(warning.pick_again, Some(missing_side(1)));
        accepted(&mut pd);
        let after = pd.build();
        assert_eq!(after.warnings, []);
        assert_near(&walls(&after), &walls(&built));
    }
}

#[test]
fn a_pick_on_a_chain_whose_face_is_gone_warns() {
    let mut pd = joined_by_a_fillet(false);
    let ModelingOperation::Chamfer(chamfer) = last_operation(&pd) else {
        panic!("{:?}", last_operation(&pd));
    };
    let mut sides = chamfer.sides().to_vec();
    sides[1].face = face_at(&cube(), BACK_WALL);
    pd.apply(edit(ChamferChange::SetSides(sides)));
    accepted(&mut pd);
    assert_eq!(pd.build().warnings, []);
}

/// A bar 10 long whose edge along Z at the origin has `sharp` degrees between two walls 20 wide, the first at `turned` degrees from X.
fn wedge(sharp: f64, turned: f64) -> PersistentData {
    let id = Uuid::from_u128;
    let at = |angle: f64| {
        let angle = angle.to_radians();
        Point2D::new(20.0 * angle.cos(), 20.0 * angle.sin())
    };
    let corners = [Point2D::new(0.0, 0.0), at(turned), at(turned + sharp)];
    let outline = Sketch {
        points: corners
            .into_iter()
            .zip(100..)
            .map(|(pos, point)| (id(point), SketchPoint { pos, fixed: false }))
            .collect(),
        entities: (0..3)
            .map(|i| {
                let (start, end) = (id(100 + i), id(100 + (i + 1) % 3));
                (id(200 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(outline));
    let extrude = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    pd
}

/// Checks that `chamfer` cuts `distance` off one wall of the edge of a [`wedge`] and `across` off the other.
fn assert_cut_off(pd: &PersistentData, sharp: f64, chamfer: Chamfer, across: f64) {
    let off = 10.0 * 0.5 * chamfer.distance * across * sharp.to_radians().sin();
    let whole = pd.build().shape.volume();
    let built = with(pd, chamfer).build();
    assert_eq!(built.errors, []);
    assert!((whole - built.shape.volume() - off).abs() < 1e-5);
}

const WEDGE_EDGE: [f64; 3] = [0.0, 0.0, 5.0];

#[test]
fn an_angle_of_90_degrees_and_more_cuts_an_edge_sharper_than_square() {
    for turned in [0.0, 45.0, 100.0, 210.0] {
        let pd = wedge(45.0, turned);
        for degrees in [89.0_f64, 90.0, 120.0] {
            // The cut and the walls form a triangle with 45 degrees at the edge.
            let across = 2.0 * degrees.to_radians().sin() / (135.0 - degrees).to_radians().sin();
            let chamfer = at_angle(&pd, &[WEDGE_EDGE], 2.0, degrees);
            assert_cut_off(&pd, 45.0, chamfer, across);
        }
    }
}

/// The kernel builds such a cut or not depending on rounding, so several directions are tried.
#[test]
fn two_distances_that_cut_square_to_a_face_build_in_every_direction() {
    for turned in (0..360).step_by(30).map(f64::from) {
        let pd = wedge(60.0, turned);
        for (distance, across) in [(1.0, 2.0), (2.0, 1.0)] {
            let chamfer = two(&pd, &[WEDGE_EDGE], distance, across);
            assert_cut_off(&pd, 60.0, chamfer, across);
        }
    }
}

#[test]
fn an_angle_holds_along_a_rounded_rim_from_both_faces() {
    let pd = rounded_cube();
    let degrees = 30.0_f64;
    let down = 2.0 * degrees.to_radians().tan();
    for (flip, on_top) in [(false, 2.0), (true, down)] {
        let mut chamfer = at_angle(&pd, &RIM[..1], 2.0, degrees);
        chamfer.uneven.as_mut().expect("set above").flip = flip;
        let built = with(&pd, chamfer).build();
        // The rim's straight edges are 6 long and its arc has a radius of 4.
        let inner = 4.0 - on_top;
        let strip = 2.0f64.mul_add(
            6.0 * on_top,
            std::f64::consts::FRAC_PI_4 * inner.mul_add(-inner, 16.0),
        );
        let whole = 100.0 - (1.0 - std::f64::consts::FRAC_PI_4) * 16.0;
        let left = face(&built, 2, 10.0).area().expect("faces have an area");
        assert!((left - (whole - strip)).abs() < 1e-3, "{flip}: {left}");
    }
}

#[test]
fn a_face_no_longer_beside_its_edge_fails_and_names_the_edge() {
    let pd = cube();
    let mut chamfer = two(&pd, &[BACK, FRONT], 1.0, 3.0);
    let uneven = chamfer.uneven.as_mut().expect("set above");
    uneven.sides[1].face = face_at(&pd, BACK_WALL);
    let error = error_of(&pd, chamfer);
    assert_eq!(error, missing_side(1));
    assert_eq!(
        error.to_string(),
        "It is no longer clear which face beside Edge 2 the distance lies on. Pick that edge again."
    );
}

/// A closed outline of lines through `corners` on `plane`, its points numbered from `id_base` and its lines ten further.
fn outline(plane: SketchPlane, id_base: u128, corners: &[(f64, f64)]) -> Sketch {
    let id = |i: usize| Uuid::from_u128(id_base + i as u128);
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                let pos = Point2D::new(*x, *y);
                (id(i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..corners.len())
            .map(|i| {
                let (start, end) = (id(i), id((i + 1) % corners.len()));
                (id(i + 10), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    }
}

/// A block with a roof shaped groove along X in its underside, its top line at Y 0 and Z 15, over a body extruded up to it.
/// The body's outline is 20 wide in X at Y -10 and `back` at Y 10, and its two end faces meet at a ridge.
fn under_a_groove(back: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let grooved = [
        (-20.0, 5.0),
        (0.0, 15.0),
        (20.0, 5.0),
        (20.0, 30.0),
        (-20.0, 30.0),
    ];
    let end = SketchPlane::World(Plane::YZ).with_offset(-5.0);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(outline(end, 100, &grooved)),
    );
    let base = SketchPlane::World(Plane::XY);
    let wedge = [(0.0, -10.0), (20.0, -10.0), (back, 10.0), (0.0, 10.0)];
    let body = |sketch: u128, extent, mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent,
            picked_mode: Some(mode),
            ..Extrude::default()
        })
    };
    let long = ExtrudeExtent::Blind { depth: 40.0 };
    add(&mut pd, 2, body(1, long, ExtrudeMode::Add));
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(outline(base, 300, &wedge)),
    );
    add(
        &mut pd,
        4,
        body(3, ExtrudeExtent::UpToNext, ExtrudeMode::NewBody),
    );
    pd
}

/// The ridge of [`under_a_groove`] with 1 and 3 on its two slopes, the 1 on the one at Y below 0 with `front`.
fn on_the_ridge(front: bool) -> Chamfer {
    let pd = under_a_groove(22.0);
    let mut chamfer = two(&pd, &[[10.5, 0.0, 15.0]], 1.0, 3.0);
    let built = pd.build();
    let [lower, upper] = slopes(&built);
    let on = if front { lower } else { upper };
    let face = built.names.reference(&Shape::from_face(&on), &built.shape);
    chamfer.uneven.as_mut().expect("set above").sides[0].face = face.expect("named");
    chamfer
}

/// The slopes facing up, the one at Y below 0 first.
fn slopes(built: &BuiltModel) -> [Face; 2] {
    assert_eq!(built.errors, []);
    let slope = 0.2f64.sqrt();
    [-slope, slope].map(|y| {
        let facing = |f: &Face| {
            let key = NameRegistry::fingerprint(&Shape::from_face(f)).geometry;
            matches!(key, GeometryKey::Plane { normal } if (normal[1] - y).abs() < 1e-6 && normal[2] > 0.0)
        };
        built.shape.faces().find(facing).expect("a slope faces that way")
    })
}

/// How much of each slope a chamfer of the ridge took, measured along the slope.
fn taken(built: &BuiltModel) -> [f64; 2] {
    let steepness = 0.8f64.sqrt();
    slopes(built).map(|face| {
        let (min, max) = Shape::from_face(&face)
            .bounding_box()
            .expect("a face has a box");
        10.0 / steepness - (max[1] - min[1]) / steepness
    })
}

fn assert_taken(built: &BuiltModel, expected: [f64; 2]) {
    let found = taken(built);
    assert!(
        found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-3),
        "{found:?} instead of {expected:?}"
    );
}

#[test]
fn the_side_stays_on_its_face_when_twins_trade_their_numbers() {
    for (front, sizes) in [(true, [1.0, 3.0]), (false, [3.0, 1.0])] {
        let chamfer = on_the_ridge(front);
        let stored = &chamfer.sides()[0].face.name;
        assert!(matches!(stored.tag, NameTag::Twin { .. }), "{stored:?}");
        for back in [22.0, 18.0] {
            let built = with(&under_a_groove(back), chamfer.clone()).build();
            assert_eq!(built.warnings, []);
            assert_taken(&built, sizes);
        }
    }
}

#[test]
fn a_side_on_one_of_two_twins_that_looked_between_them_fails() {
    let mut chamfer = on_the_ridge(true);
    let side = &mut chamfer.uneven.as_mut().expect("set above").sides[0].face;
    side.fingerprint.geometry = GeometryKey::Plane {
        normal: [0.0, 0.0, 1.0],
    };
    let error = error_of(&under_a_groove(18.0), chamfer);
    assert_eq!(error, missing_side(0));
}

/// [`cube`] with its front line drawn anew.
fn redrawn() -> PersistentData {
    let mut pd = PersistentData::default();
    for step in cube().steps() {
        let mut operation = step.operation.clone();
        if let ModelingOperation::Sketch(sketch) = &mut operation {
            sketch.entities[0].0 = Uuid::from_u128(177);
        }
        add(&mut pd, step.id.as_u128(), operation);
    }
    pd
}

#[test]
fn a_side_whose_name_is_gone_lies_on_the_face_the_repair_finds() {
    let pd = cube();
    let mut chamfer = two(&pd, &[FRONT], 1.0, 3.0);
    let built = pd.build();
    let wall = Shape::from_face(&face(&built, 1, 0.0));
    let wall = built.names.reference(&wall, &built.shape).expect("named");
    chamfer.uneven.as_mut().expect("set above").sides[0].face = wall;
    let mut pd = with(&redrawn(), chamfer);
    let built = pd.build();
    assert_near(&front_cuts(&built, 10.0), &[3.0, 1.0]);
    let messages: Vec<&str> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        ["A pick was repaired from its position, check it."]
    );
    accepted(&mut pd);
    let built = pd.build();
    assert_eq!(built.warnings, []);
    assert_near(&front_cuts(&built, 10.0), &[3.0, 1.0]);
}

#[test]
fn a_side_whose_name_is_gone_fails_when_the_repair_finds_a_face_elsewhere() {
    let pd = cube();
    let mut chamfer = two(&pd, &[BACK], 1.0, 3.0);
    let built = pd.build();
    let wall = Shape::from_face(&face(&built, 1, 0.0));
    let wall = built.names.reference(&wall, &built.shape).expect("named");
    chamfer.uneven.as_mut().expect("set above").sides[0].face = wall;
    assert_eq!(error_of(&redrawn(), chamfer), missing_side(0));
}

#[test]
fn a_stored_side_decides_for_a_chain_before_an_earlier_pick_without_one() {
    let mut pd = joined_by_a_fillet(false);
    let ModelingOperation::Chamfer(chamfer) = last_operation(&pd) else {
        panic!("{:?}", last_operation(&pd));
    };
    // The top edge is picked first. The right one stores the front wall.
    let sides = chamfer.sides()[1..].to_vec();
    pd.apply(edit(ChamferChange::SetSides(sides)));
    let built = pd.build();
    let top = face(&built, 2, 10.0).area().expect("faces have an area");
    assert_near(&[top], &[6.0 * (10.0 - 3.0)]);
    let [warning] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings);
    };
    assert_eq!(warning.pick_again, Some(missing_side(0)));
}

#[test]
fn an_angle_the_other_face_is_never_reached_at_names_the_widest() {
    let pd = cube();
    let error = error_of(&pd, at_angle(&pd, &[FRONT], 1.0, 90.0));
    assert_eq!(
        error,
        ChamferError::AngleTooWide {
            edge: PickedEdge(Some(0)),
            below: 90
        }
        .into()
    );
}

/// The distances the failed `chamfer` of the edge at [`FRONT`] says to lower, and to what.
fn advice(pd: &PersistentData, chamfer: Chamfer) -> (Distances, f64) {
    let error = error_of(pd, chamfer);
    let WalkError::Chamfer(ChamferError::TooLarge {
        edge,
        lower,
        builds,
    }) = error
    else {
        panic!("{error:?}");
    };
    assert_eq!(edge, PickedEdge(Some(0)));
    (lower, builds.to_mm())
}

#[test]
fn a_distance_too_large_for_its_face_is_named_with_a_size_that_builds() {
    let pd = cube();
    let (lower, builds) = advice(&pd, two(&pd, &[FRONT], 2.0, 12.0));
    assert_eq!(lower, Distances::Second);
    assert!(builds > 8.0, "{builds}");
    let advised = two(&pd, &[FRONT], 2.0, builds);
    assert_eq!(with(&pd, advised).build().errors, []);

    let (lower, builds) = advice(&pd, two(&pd, &[FRONT], 12.0, 2.0));
    assert_eq!(lower, Distances::First);
    let advised = two(&pd, &[FRONT], builds, 2.0);
    assert_eq!(with(&pd, advised).build().errors, []);

    let (lower, builds) = advice(&pd, two(&pd, &[FRONT], 12.0, 13.0));
    assert_eq!(lower, Distances::Both);
    let advised = two(&pd, &[FRONT], builds, builds);
    assert_eq!(with(&pd, advised).build().errors, []);
}

#[test]
fn the_advice_names_the_distance_in_the_words_of_its_field() {
    let text = |lower| {
        let builds = Length::mm(9.0);
        WalkError::from(ChamferError::Smaller { lower, builds }).to_string()
    };
    assert_eq!(
        [Distances::Only, Distances::First, Distances::Second, Distances::Both].map(text),
        [
            "The chamfer could not be built with this distance. Try a distance of 9 mm or less.",
            "The chamfer could not be built with these distances. Try 9 mm or less for Distance.",
            "The chamfer could not be built with these distances. Try 9 mm or less for Distance 2.",
            "The chamfer could not be built with these distances. Try 9 mm or less for both distances.",
        ]
    );
}

/// The top is 5 deep, the front wall 10 high, so 6 fits only on the wall.
#[test]
fn a_second_distance_that_fits_is_left_alone_when_it_is_above_the_advice() {
    let mut pd = PersistentData::default();
    let outline = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 5.0));
    add(&mut pd, 1, ModelingOperation::Sketch(outline));
    let upward = Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(upward));
    let (lower, builds) = advice(&pd, two(&pd, &[FRONT], 8.0, 6.0));
    assert_eq!(lower, Distances::First);
    assert!(builds <= 5.0, "{builds}");
    let advised = two(&pd, &[FRONT], builds, 6.0);
    assert_eq!(with(&pd, advised).build().errors, []);
}

#[test]
fn a_distance_whose_angle_reaches_past_the_other_face_advises_one_that_builds() {
    let pd = cube();
    // The cut reaches 10 mm down from a distance of 5.77 mm at 60 degrees and of 1.76 mm at 80.
    for (distance, degrees, room) in [(6.0, 60.0, 5.0..5.78), (3.0, 80.0, 1.5..1.77)] {
        let (lower, builds) = advice(&pd, at_angle(&pd, &[FRONT], distance, degrees));
        assert_eq!(lower, Distances::Only);
        assert!(room.contains(&builds), "{builds}");
        let advised = at_angle(&pd, &[FRONT], builds, degrees);
        assert_eq!(with(&pd, advised).build().errors, []);
    }
}

#[test]
fn a_chamfer_of_one_distance_saves_as_it_always_did() {
    let pd = cube();
    let chamfer = chamfer(&pd, &[FRONT], 2.0, None);
    let saved = serde_json::to_value(&chamfer).expect("operations serialize");
    let mut fields: Vec<&String> = saved.as_object().expect("a struct").keys().collect();
    fields.sort();
    assert_eq!(fields, ["distance", "target"]);
    let read: Chamfer = serde_json::from_value(saved).expect("operations deserialize");
    assert_eq!(read, chamfer);
}

#[test]
fn editing_a_chamfer_into_another_replays_as_that_chamfer() {
    let pd = cube();
    let mut flipped = two(&pd, &[BACK], 1.0, 4.0);
    flipped.uneven.as_mut().expect("set above").flip = true;
    let all = [
        chamfer(&pd, &[FRONT], 2.0, None),
        two(&pd, &[FRONT], 2.0, 3.0),
        flipped,
        at_angle(&pd, &[FRONT], 2.0, 30.0),
        at_angle(&pd, &[FRONT, BACK], 2.0, 60.0),
    ];
    for from in &all {
        for to in &all {
            let mut edited = from.clone();
            for change in from.changes_to(to) {
                edited.apply_change(change);
            }
            assert_eq!(&edited, to);
        }
    }
}

#[test]
fn both_sizes_read_parameters() {
    for (number, size, text, cuts) in [
        (
            Number::SecondDistance,
            SecondSize::Distance(9.0),
            "r + 1 mm",
            [1.0, 3.0],
        ),
        (
            Number::ChamferAngle,
            SecondSize::Angle(1.0),
            "a / 2",
            [1.0, 1.0],
        ),
    ] {
        let pd = cube();
        let mut pd = with(&pd, chamfer(&pd, &[FRONT], 1.0, Some(size)));
        for (name, value) in [("r", "2 mm"), ("a", "90 deg")] {
            pd.apply(ModelingTransaction::SetParameter(Parameter::new(
                name, value,
            )));
        }
        typed(&mut pd, number, text);
        assert_near(&front_cuts(&pd.build(), 10.0), &cuts);
    }
}

fn inputs(pd: &PersistentData) -> Vec<Input> {
    let step = pd.steps().last().expect("the chamfer was added");
    step.expressions.iter().map(|(input, _)| *input).collect()
}

/// A chamfer of two distances, both typed as the parameter r.
fn typed_twice() -> PersistentData {
    let pd = cube();
    let mut pd = with(&pd, two(&pd, &[FRONT], 2.0, 3.0));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new(
        "r", "2 mm",
    )));
    typed(&mut pd, Number::Distance, "r");
    typed(&mut pd, Number::SecondDistance, "r");
    pd
}

#[test]
fn going_back_to_one_distance_drops_what_the_second_was_typed_as() {
    let mut pd = typed_twice();
    pd.apply(edit(ChamferChange::SetUneven(None)));
    assert_eq!(inputs(&pd), [Input::Number(Number::Distance)]);
}

#[test]
fn a_fillet_takes_the_distance_as_its_radius_and_drops_the_second() {
    let mut pd = typed_twice();
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(CHAMFER),
        change: ModelingChange::ToFillet,
    });
    let edge = edge_at(&cube(), FRONT);
    assert_eq!(
        *last_operation(&pd),
        ModelingOperation::Fillet(Fillet::new(2.0, FilletTarget::Edges(vec![edge])))
    );
    assert_eq!(inputs(&pd), [Input::Number(Number::Radius)]);
}

#[test]
fn a_chamfer_references_the_step_of_its_sides_and_repairs_them() {
    let pd = cube();
    let mut chamfer = two(&pd, &[FRONT], 1.0, 3.0);
    let uneven = chamfer.uneven.as_mut().expect("set above");
    uneven.sides[0].face.name.step = Uuid::from_u128(77);
    let steps = ModelingOperation::Chamfer(chamfer).referenced_steps();
    assert!(steps.contains(&Uuid::from_u128(77)));

    let wall = face_at(&pd, FRONT_WALL);
    let chamfer = two(&pd, &[FRONT], 1.0, 3.0);
    let top = chamfer.sides()[0].face.clone();
    let mut pd = with(&pd, chamfer);
    pd.apply(ModelingTransaction::ReplaceReferences {
        step_id: Uuid::from_u128(CHAMFER),
        replacements: vec![(top, wall)],
    });
    assert_near(&front_cuts(&pd.build(), 10.0), &[3.0, 1.0]);
}

fn handles(pd: &PersistentData, chamfer: Chamfer) -> (HandleAnchor, HandleAnchor) {
    let preview = previewed(pd, ModelingOperation::Chamfer(chamfer));
    let [(_, second)] = preview.number_handles.as_slice() else {
        panic!("{:?}", preview.number_handles);
    };
    (
        preview.handle.clone().expect("the distance has a handle"),
        second.clone(),
    )
}

/// Where a length of `value` ends.
fn tip(anchor: HandleAnchor, value: f64) -> [f64; 3] {
    let HandleAnchor::Arrow { origin, direction } = anchor else {
        panic!("{anchor:?}");
    };
    std::array::from_fn(|i| direction[i].mul_add(value, origin[i]))
}

#[test]
fn each_distance_has_a_handle_along_its_face() {
    let pd = cube();
    let (first, second) = handles(&pd, two(&pd, &[FRONT], 1.0, 3.0));
    assert_near(&tip(first, 1.0), &[5.0, 1.0, 10.0]);
    assert_near(&tip(second, 3.0), &[5.0, 0.0, 7.0]);
}

#[test]
fn the_distances_of_a_round_edge_have_handles_along_its_faces() {
    let mut pd = PersistentData::default();
    let center = Uuid::from_u128(100);
    let disc = Sketch {
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(101),
            SketchEntity::Circle {
                center,
                radius: 5.0,
            },
        )],
        ..Sketch::default()
    };
    add(&mut pd, 1, ModelingOperation::Sketch(disc));
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    let (first, second) = handles(&pd, two(&pd, &[[0.0, 0.0, 10.0]], 0.5, 1.0));
    let (on_top, on_wall) = (tip(first, 0.5), tip(second, 1.0));
    let from_axis = |p: [f64; 3]| p[0].hypot(p[1]);
    assert_near(&[from_axis(on_top), on_top[2]], &[4.5, 10.0]);
    assert_near(&[from_axis(on_wall), on_wall[2]], &[5.0, 9.0]);
}

#[test]
fn the_angle_has_a_handle_that_turns_along_the_cut() {
    let pd = cube();
    let (_, anchor) = handles(&pd, at_angle(&pd, &[FRONT], 2.0, 30.0));
    let HandleAnchor::Arc {
        origin,
        axis,
        from,
        range,
        ..
    } = anchor
    else {
        panic!("{anchor:?}");
    };
    assert_near(&origin, &[5.0, 2.0, 10.0]);
    assert_near(&range, &[1.0, 89.0]);
    let turned = nalgebra::Rotation3::new(Vector3::from(axis) * 30.0_f64.to_radians())
        * (Vector3::from(from) - Vector3::from(origin)).normalize();
    // From the top 2 mm behind the edge down to the front wall.
    let cut = Vector3::new(0.0, -2.0, -2.0 / 3.0_f64.sqrt()).normalize();
    assert_near(turned.as_slice(), cut.as_slice());
}
