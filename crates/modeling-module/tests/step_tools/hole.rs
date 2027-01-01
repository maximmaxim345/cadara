use super::common::dialog::Dialog;
use super::common::fillets::{cube, edge_at, BACK, FRONT, LEFT};
use super::face_at;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Hole, HoleKind, HoleTip};
use modeling_module::operation::hole_size::{HoleFit, HoleSize, HoleStandard};
use modeling_module::operation::on_cylinder::{AxisEnd, OnCylinder};
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::tool::hole::{self, ExtentChoice, ExtentKind, HoleType};
use modeling_module::tool::sizes::Rounding;
use uuid::Uuid;

const TOP: [f64; 3] = [5.0, 5.0, 10.0];

/// A hole at `at` on the top of the cube `part`.
fn on_top(part: &PersistentData, at: [f64; 3]) -> Hole {
    let mut hole = Hole::default();
    let (face, model) = (face_at(part, TOP), part.build());
    hole::take_face_spot(&mut hole, face, at, None, &model, Rounding::Millimeters);
    hole
}

/// A place next to the start of an axis, half a turn around it.
fn on_cylinder(part: &PersistentData) -> OnCylinder {
    OnCylinder {
        face: face_at(part, [5.0, 0.0, 5.0]),
        rim: None,
        end: AxisEnd::Start,
        distance: 0.001,
        angle: -std::f64::consts::PI,
        axis: [0.0, 0.0, 1.0],
        zero: [1.0, 0.0, 0.0],
    }
}

fn drafted(dialog: &Dialog) -> Hole {
    match dialog.operation() {
        ModelingOperation::Hole(hole) => hole,
        other => panic!("expected a hole, got {other:?}"),
    }
}

#[test]
fn a_spot_on_a_face_keeps_its_edges_and_measures_them_again() {
    let part = cube();
    let model = part.build();
    let millimeters = Rounding::Millimeters;
    let mut hole = on_top(&part, [2.0, 3.0, 10.0]);
    assert!(hole::takes_references(&hole) && hole::awaits_references(&hole));

    let edges = [FRONT, BACK, LEFT].map(|at| edge_at(&part, at));
    let [front, _, left] = edges.clone();
    hole::take_references(&mut hole, edges.into(), &model, part.steps(), millimeters);
    let distances = |hole: &Hole| -> Vec<_> {
        let held = hole.references.iter();
        held.map(|r| (r.edge.name.clone(), r.distance)).collect()
    };
    let named =
        |front_at, left_at| vec![(front.name.clone(), front_at), (left.name.clone(), left_at)];
    assert_eq!(
        distances(&hole),
        named(3.0, 2.0),
        "the first and the latest"
    );
    assert!(!hole::awaits_references(&hole));

    let top = face_at(&part, TOP);
    hole::take_face_spot(&mut hole, top, [4.0, 6.0, 10.0], None, &model, millimeters);
    assert_eq!(distances(&hole), named(6.0, 4.0));

    let side = face_at(&part, [5.0, 0.0, 5.0]);
    hole::take_face_spot(&mut hole, side, [5.0, 0.0, 5.0], None, &model, millimeters);
    assert_eq!(hole.references, vec![]);
}

#[test]
fn a_type_and_an_extent_come_back_with_what_was_typed() {
    let part = cube();
    let mut dialog = Dialog::open(&part, ModelingOperation::Hole(on_top(&part, TOP)));
    let switch = |dialog: &mut Dialog, kind| {
        let edits = dialog
            .tool()
            .hole_type_edits(kind)
            .expect("the hole takes it");
        dialog.write_edits(edits);
    };
    switch(&mut dialog, HoleType::Counterbore);
    dialog.edit(|operation| {
        let ModelingOperation::Hole(hole) = operation else {
            return;
        };
        if let HoleKind::Counterbore { bore_depth, .. } = &mut hole.kind {
            *bore_depth = 1.25;
        }
    });
    let bored = drafted(&dialog);
    switch(&mut dialog, HoleType::Simple);
    assert!(matches!(drafted(&dialog).kind, HoleKind::Simple { .. }));
    switch(&mut dialog, HoleType::Counterbore);
    assert_eq!(drafted(&dialog).kind, bored.kind);

    let set_extent = |dialog: &mut Dialog, extent| {
        dialog.edit(|operation| {
            if let ModelingOperation::Hole(hole) = operation {
                hole.extent = extent;
            }
        });
    };
    set_extent(&mut dialog, ExtrudeExtent::Blind { depth: 4.5 });
    let extent = |dialog: &Dialog, kind| dialog.tool().hole_extent(kind);
    assert_eq!(
        extent(&dialog, ExtentKind::ToFace),
        Some(ExtentChoice::AwaitsEndFace(true))
    );
    set_extent(&mut dialog, ExtrudeExtent::ThroughAll);
    assert_eq!(
        extent(&dialog, ExtentKind::Distance),
        Some(ExtentChoice::Set(ExtrudeExtent::Blind { depth: 4.5 }))
    );
    assert_eq!(dialog.tool().hole_tip(false), HoleTip::Flat);
    dialog.accept();
}

#[test]
fn a_hole_on_a_cylinder_gets_round_numbers_and_takes_no_hexagon() {
    let part = cube();
    let mut hole = on_top(&part, TOP);
    assert!(HoleType::Hexagon.fits(&hole));
    hole::take_cylinder(&mut hole, on_cylinder(&part), Rounding::Millimeters);
    let placed = hole.on_cylinder().expect("it sits on the cylinder");
    assert_eq!(
        (placed.distance, placed.angle),
        (0.01, std::f64::consts::PI)
    );
    assert!(hole.centers.is_empty() && hole.references.is_empty());
    assert!(!HoleType::Hexagon.fits(&hole) && HoleType::Countersink.fits(&hole));
}

#[test]
fn a_nut_fits_no_hole_on_a_cylinder() {
    let part = cube();
    let mut hole = on_top(&part, TOP);
    let nut = || Some(HoleSize::new(HoleStandard::HexNut, "M5", HoleFit::Normal));
    let on_face = Dialog::open(&part, ModelingOperation::Hole(hole.clone()));
    assert_ne!(on_face.tool().size_edits(nut()), []);

    hole::take_cylinder(&mut hole, on_cylinder(&part), Rounding::Millimeters);
    let round = Dialog::open(&part, ModelingOperation::Hole(hole));
    assert_eq!(round.tool().size_edits(nut()), []);
    let screw = HoleSize::new(HoleStandard::IsoMetric, "M5", HoleFit::Normal);
    assert_ne!(round.tool().size_edits(Some(screw)), []);
}

#[test]
fn a_pocket_lines_up_with_the_face_it_lands_on() {
    let part = cube();
    let model = part.build();
    let mut dialog = Dialog::open(&part, ModelingOperation::Hole(on_top(&part, TOP)));
    let edit = |dialog: &mut Dialog, mut edits: Vec<ModelingTransaction>| {
        let lined_up = dialog.tool().pocket_edit(&edits, || &model);
        let settled = lined_up.is_some();
        edits.extend(lined_up);
        dialog.write_edits(edits);
        settled
    };
    let shape = |dialog: &Dialog, kind| dialog.tool().hole_type_edits(kind).expect("it fits");

    let hexagon = shape(&dialog, HoleType::Hexagon);
    assert!(edit(&mut dialog, hexagon));
    let along = drafted(&dialog).along;
    assert!(along.is_some());

    let mut deeper = drafted(&dialog);
    deeper.extent = ExtrudeExtent::Blind { depth: 2.5 };
    let deeper = dialog.tool().edits(&ModelingOperation::Hole(deeper));
    assert!(!edit(&mut dialog, deeper), "it stays on its face");
    assert_eq!(drafted(&dialog).along, along);

    let round = shape(&dialog, HoleType::Simple);
    assert!(edit(&mut dialog, round));
    assert_eq!(drafted(&dialog).along, None);
}

#[test]
fn a_hole_drills_at_one_kind_of_place_at_a_time() {
    let part = cube();
    let sketch = Uuid::from_u128(1);
    let mut hole = on_top(&part, [3.0, 4.0, 10.0]);
    hole::take_sketch_points(&mut hole, sketch, vec![Uuid::from_u128(100)]);
    assert!(hole.centers.is_empty() && hole.is_placed());
    assert_eq!(hole.plane, SketchPlane::default());

    let plane = SketchPlane::World(Plane::XZ);
    let centers = vec![Point2D::new(1.0, 2.0), Point2D::new(3.0, 4.0)];
    hole::drill_through(&mut hole, plane.clone(), centers.clone());
    assert_eq!((&hole.plane, &hole.centers), (&plane, &centers));
    assert_eq!(
        (hole.points.as_ref(), &hole.extent),
        (None, &ExtrudeExtent::ThroughAll)
    );
    assert!(hole.drills_both_ways());

    // Placed again, it drills into its face like a new one.
    let mut placed = hole.clone();
    hole::take_sketch_points(&mut placed, sketch, vec![Uuid::from_u128(100)]);
    assert!(!placed.drills_both_ways() && !placed.flipped());

    hole::unplace(&mut hole);
    assert!(!hole.is_placed());
    assert_eq!(hole.plane, plane, "its plane stays for the next click");
}
