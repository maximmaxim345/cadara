// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::body::{BodyId, PartId};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    Create, Delete, ModelingTransaction, PersistentData, RenameBody,
};
use modeling_module::topo::name::TopoName;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;

fn add(pd: &mut PersistentData, id: Uuid, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id,
        before: None,
        name: String::new(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

/// Axis-aligned rectangles on the XY plane, one closed loop each.
fn rectangles(rects: &[(f64, f64, f64, f64)]) -> Sketch {
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    for &(x0, y0, x1, y1) in rects {
        let corners: Vec<Uuid> = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .into_iter()
            .map(|(x, y)| {
                let id = Uuid::new_v4();
                sketch.points.push((
                    id,
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                ));
                id
            })
            .collect();
        for i in 0..4 {
            sketch.entities.push((
                Uuid::new_v4(),
                SketchEntity::Line {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                },
            ));
        }
    }
    sketch
}

fn extrude(sketch_id: Uuid, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id,
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// Each body's id with the smallest x of its geometry, sorted by that x.
fn bodies_by_x(pd: &PersistentData) -> Vec<(BodyId, f64)> {
    let mut bodies: Vec<(BodyId, f64)> = pd
        .build()
        .bodies
        .iter()
        .map(|b| {
            let x = b
                .shape
                .mesh()
                .unwrap()
                .vertices()
                .iter()
                .map(occara::geom::Point::x)
                .fold(f64::INFINITY, f64::min);
            (b.id.clone(), x)
        })
        .collect();
    bodies.sort_by(|a, b| a.1.total_cmp(&b.1));
    bodies
}

fn set_depth(pd: &mut PersistentData, step_id: Uuid, depth: f64) {
    pd.apply(ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
    });
}

#[test]
fn disjoint_regions_keep_their_identities_across_a_depth_edit() {
    let (sketch, boss) = (Uuid::new_v4(), Uuid::new_v4());
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 1.0, 1.0), (3.0, 0.0, 4.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let before = bodies_by_x(&pd);
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|(id, _)| id.step == boss));
    assert_ne!(before[0].0, before[1].0);

    set_depth(&mut pd, boss, 2.5);

    let ids = |bodies: Vec<(BodyId, f64)>| bodies.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(ids(bodies_by_x(&pd)), ids(before));
}

#[test]
fn a_join_keeps_the_oldest_body() {
    let (sketch, boss, bridge_sketch, bridge) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 1.0, 1.0), (3.0, 0.0, 4.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let first = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        bridge_sketch,
        ModelingOperation::Sketch(rectangles(&[(0.5, 0.2, 3.5, 0.8)])),
    );
    add(
        &mut pd,
        bridge,
        extrude(
            bridge_sketch,
            ExtrudeExtent::Blind { depth: 0.5 },
            ExtrudeMode::Add,
        ),
    );

    let bodies = pd.build().bodies;
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0].id, first);
    assert_eq!(bodies[0].number, 1);
}

#[test]
fn a_split_keeps_the_old_identity_on_one_piece_and_both_stay_stable() {
    let (sketch, boss, cut_sketch, cut) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 3.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let original = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        cut_sketch,
        ModelingOperation::Sketch(rectangles(&[(1.0, -1.0, 1.2, 2.0)])),
    );
    add(
        &mut pd,
        cut,
        extrude(cut_sketch, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );

    let split = bodies_by_x(&pd);
    assert_eq!(split.len(), 2);
    assert!(split.iter().any(|(id, _)| *id == original));
    assert!(split.iter().any(|(id, _)| id.step == cut));

    set_depth(&mut pd, boss, 2.0);
    let ids = |bodies: Vec<(BodyId, f64)>| bodies.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(ids(bodies_by_x(&pd)), ids(split));
}

#[test]
fn a_split_piece_and_a_piece_of_it_came_from_the_body_they_were_cut_from() {
    let ids: [Uuid; 6] = std::array::from_fn(|_| Uuid::new_v4());
    let [sketch, boss, cut_sketch, cut, second_sketch, second] = ids;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 5.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let original = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        cut_sketch,
        ModelingOperation::Sketch(rectangles(&[(1.0, -1.0, 1.2, 2.0)])),
    );
    add(
        &mut pd,
        cut,
        extrude(cut_sketch, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    let built = pd.build();
    let piece = built
        .bodies
        .iter()
        .find(|b| b.id.step == cut)
        .unwrap()
        .id
        .clone();
    assert_eq!(built.came_from(&piece), Some(&original));
    assert_eq!(built.came_from(&original), None);

    // Either side may keep the original's id, so the second cut goes through the piece.
    let left = bodies_by_x(&pd)[0].0 == piece;
    let x = if left { 0.4 } else { 3.0 };
    add(
        &mut pd,
        second_sketch,
        ModelingOperation::Sketch(rectangles(&[(x, -1.0, x + 0.2, 2.0)])),
    );
    add(
        &mut pd,
        second,
        extrude(
            second_sketch,
            ExtrudeExtent::ThroughAll,
            ExtrudeMode::Subtract,
        ),
    );
    let built = pd.build();
    assert_eq!(built.bodies.len(), 3);
    let smaller = built.bodies.iter().find(|b| b.id.step == second).unwrap();
    assert_eq!(built.came_from(&smaller.id), Some(&piece));
    assert_eq!(built.came_from(&piece), Some(&original));
}

/// A part with a bar over each of `bars` as a body of its own.
fn bars(bars: &[(f64, f64, f64, f64)]) -> PersistentData {
    let mut pd = PersistentData::default();
    for &bar in bars {
        let (sketch, boss) = (Uuid::new_v4(), Uuid::new_v4());
        add(
            &mut pd,
            sketch,
            ModelingOperation::Sketch(rectangles(&[bar])),
        );
        let extent = ExtrudeExtent::Blind { depth: 1.0 };
        add(&mut pd, boss, extrude(sketch, extent, ExtrudeMode::NewBody));
    }
    pd
}

/// Cuts `slots` through every body in one step, which it returns.
fn cut_at_once(pd: &mut PersistentData, slots: &[(f64, f64, f64, f64)]) -> Uuid {
    let (sketch, cut) = (Uuid::new_v4(), Uuid::new_v4());
    add(pd, sketch, ModelingOperation::Sketch(rectangles(slots)));
    add(
        pd,
        cut,
        extrude(sketch, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );
    cut
}

#[test]
fn every_piece_of_one_cut_came_from_the_body_it_was_cut_from() {
    let bar = [(0.0, 0.0, 5.0, 1.0)];
    let slots = [(1.0, -1.0, 1.2, 9.0), (3.0, -1.0, 3.2, 9.0)];
    let cross = [(1.0, -1.0, 1.2, 9.0), (-1.0, 0.4, 9.0, 0.6)];
    let end_and_slot = [(-1.0, -1.0, 0.5, 2.0), (3.0, -1.0, 3.2, 2.0)];
    let two_bars = [(0.0, 0.0, 5.0, 1.0), (0.0, 5.0, 5.0, 6.0)];
    for (made, cuts, pieces) in [
        (&bar[..], slots, 3),
        (&bar, cross, 4),
        (&bar, end_and_slot, 2),
        (&two_bars, slots, 6),
    ] {
        let mut pd = bars(made);
        let whole = pd.build();
        let cut = cut_at_once(&mut pd, &cuts);
        let built = pd.build();
        assert_eq!(built.bodies.len(), pieces, "{cuts:?}");
        for piece in built.bodies.iter().filter(|b| b.id.step == cut) {
            let at = piece.shape.bounding_box().unwrap().0[1];
            let source = whole
                .bodies
                .iter()
                .find(|b| {
                    let (min, max) = b.shape.bounding_box().unwrap();
                    min[1] - 0.1 < at && at < max[1]
                })
                .unwrap();
            assert_eq!(
                built.came_from(&piece.id),
                Some(&source.id),
                "{cuts:?} {at}"
            );
        }
    }
}

#[test]
fn split_pieces_share_no_names() {
    let (sketch, boss, cut_sketch, cut) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 3.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let whole = pd.build();
    let top = whole
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| f.bounding_box().is_some_and(|(min, _)| min[2] > 0.5))
        .unwrap();
    let top_name = whole.names.name_of(&top).unwrap().clone();
    add(
        &mut pd,
        cut_sketch,
        ModelingOperation::Sketch(rectangles(&[(1.0, -1.0, 1.2, 2.0)])),
    );
    add(
        &mut pd,
        cut,
        extrude(cut_sketch, ExtrudeExtent::ThroughAll, ExtrudeMode::Subtract),
    );

    let built = pd.build();
    let names_of = |solid: &Shape| -> Vec<TopoName> {
        let subshapes = solid
            .faces()
            .map(|f| Shape::from_face(&f))
            .chain(solid.edges().map(|e| Shape::from_edge(&e)));
        subshapes
            .filter_map(|sub| built.names.name_of(&sub).cloned())
            .collect()
    };
    let [first, second] = [0, 1].map(|i| names_of(&built.bodies[i].shape));
    assert!(second.iter().all(|name| !first.contains(name)));
    assert_eq!(built.names.resolve(&top_name).len(), 1);
}

#[test]
fn hiding_a_body_leaves_it_out_of_the_shape_only() {
    let (pd, _) = two_body_source();
    let left = bodies_by_x(&pd)[0].0.clone();
    let mut session = modeling_module::session_data::SessionData::default();
    session.hidden_parts.insert(PartId::Body(left));
    let built = pd.build_session(&session);

    let solids = built.shape.solids();
    assert_eq!(solids.len(), 1);
    assert!(solids[0]
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .all(|v| v.x() > 2.9));
    assert_eq!(built.bodies.len(), 2);
}

/// Two squares side by side and one extrude, with the sketch's step id.
fn two_body_source() -> (PersistentData, Uuid) {
    let (sketch, boss) = (Uuid::new_v4(), Uuid::new_v4());
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 1.0, 1.0), (3.0, 0.0, 4.0, 1.0)])),
    );
    add(
        &mut pd,
        boss,
        extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    (pd, sketch)
}

/// Deletes the `n`-th rectangle of the sketch at `step`.
fn delete_rectangle(pd: &mut PersistentData, step: Uuid, n: usize) {
    let ModelingOperation::Sketch(sketch) =
        &pd.steps().iter().find(|s| s.id == step).unwrap().operation
    else {
        panic!("the step is a sketch");
    };
    let corners: Vec<Uuid> = sketch.points[n * 4..n * 4 + 4]
        .iter()
        .map(|(id, _)| *id)
        .collect();
    for id in corners {
        pd.apply(ModelingTransaction::Edit {
            step_id: step,
            change: ModelingChange::Sketch(SketchChange::DeletePoint { id }),
        });
    }
}

#[test]
fn a_body_keeps_its_id_when_a_sibling_profile_is_deleted() {
    let (mut source, sketch) = two_body_source();
    let left = bodies_by_x(&source)[0].0.clone();
    source.apply(ModelingTransaction::RenameBody(RenameBody {
        id: left.clone(),
        new_name: "Left".into(),
    }));

    delete_rectangle(&mut source, sketch, 1);

    assert_eq!(source.body_name(&left), Some("Left"));
    let built = source.build();
    let body = built.bodies.iter().find(|b| b.id == left).unwrap();
    assert!(body
        .shape
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .all(|v| v.x() < 1.1));
}

/// Adds a unit box at `x` as a new body numbered from `part_number`.
fn add_box(pd: &mut PersistentData, x: f64, part_number: u32) -> Uuid {
    let (sketch, boss) = (Uuid::new_v4(), Uuid::new_v4());
    add(
        pd,
        sketch,
        ModelingOperation::Sketch(rectangles(&[(x, 0.0, x + 1.0, 1.0)])),
    );
    pd.apply(ModelingTransaction::Create(Create {
        id: boss,
        before: None,
        name: String::new(),
        operation: extrude(
            sketch,
            ExtrudeExtent::Blind { depth: 1.0 },
            ExtrudeMode::NewBody,
        ),
        part_number: Some(part_number),
        joins_touching: true,
        folder: None,
    }));
    boss
}

#[test]
fn parts_keep_their_number_when_an_earlier_part_goes() {
    let mut pd = PersistentData::default();
    let first = add_box(&mut pd, 0.0, 1);
    add_box(&mut pd, 2.0, 2);
    add_box(&mut pd, 4.0, 3);
    pd.apply(ModelingTransaction::Delete(Delete {
        id: first,
        name: String::new(),
    }));

    let numbers: Vec<u32> = pd.build().bodies.iter().map(|b| b.number).collect();
    assert_eq!(numbers, vec![2, 3]);
}

#[test]
fn parts_created_concurrently_with_the_same_number_get_distinct_ones() {
    let mut pd = PersistentData::default();
    add_box(&mut pd, 0.0, 1);
    add_box(&mut pd, 2.0, 1);

    let numbers: Vec<u32> = pd.build().bodies.iter().map(|b| b.number).collect();
    assert_eq!(numbers, vec![1, 2]);
}

/// A circle of `radius` around `center` on the XY plane.
fn circle(center: (f64, f64), radius: f64) -> Sketch {
    let id = Uuid::new_v4();
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            id,
            SketchPoint {
                pos: Point2D::new(center.0, center.1),
                fixed: false,
            },
        )],
        entities: vec![(Uuid::new_v4(), SketchEntity::Circle { center: id, radius })],
        ..Sketch::default()
    }
}

#[test]
fn a_cut_that_only_touches_a_second_body_leaves_no_extra_body() {
    let (pin_sketch, pin, plate_sketch, plate, cut_sketch, cut) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        pin_sketch,
        ModelingOperation::Sketch(rectangles(&[(0.0, 0.0, 6.7, 6.7)])),
    );
    add(
        &mut pd,
        pin,
        extrude(
            pin_sketch,
            ExtrudeExtent::Blind { depth: 4.0 },
            ExtrudeMode::Add,
        ),
    );
    add(
        &mut pd,
        plate_sketch,
        ModelingOperation::Sketch(rectangles(&[(-3.0, -3.0, 10.0, 10.0)])),
    );
    add(
        &mut pd,
        plate,
        extrude(
            plate_sketch,
            ExtrudeExtent::Blind { depth: -2.0 },
            ExtrudeMode::NewBody,
        ),
    );
    add(
        &mut pd,
        cut_sketch,
        ModelingOperation::Sketch(circle((6.56, 3.2), 0.75)),
    );
    add(
        &mut pd,
        cut,
        extrude(
            cut_sketch,
            ExtrudeExtent::Blind { depth: -2.0 },
            ExtrudeMode::Subtract,
        ),
    );

    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    let expected = 0.75f64.powi(2).mul_add(
        -std::f64::consts::PI * 2.0,
        6.7 * 6.7 * 4.0 + 13.0 * 13.0 * 2.0,
    );
    assert!(
        (built.shape.volume() - expected).abs() < 1e-3,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
}

#[test]
fn parts_asking_for_the_highest_number_get_free_ones_from_1_on() {
    let mut pd = PersistentData::default();
    for x in [0.0, 5.0, 10.0] {
        add_box(&mut pd, x, u32::MAX);
    }
    let numbers: Vec<u32> = pd.build().bodies.iter().map(|b| b.number).collect();
    assert_eq!(numbers, [u32::MAX, 1, 2]);
}
