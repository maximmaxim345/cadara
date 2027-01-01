//! A hole saved without a `drill` and through everything goes both ways from its plane, and keeps
//! that when its dialog opens it (`docs/specs/hole.md`).

use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Drill, Hole, HoleKind};
use modeling_module::operation::sketch::{Plane, PlaneFrame, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{HoleError, WalkError};
use modeling_module::topo::name::{NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const HOLE: u128 = 3;
const DATUM: u128 = 4;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3 * b.max(1.0)
}

fn hole_faces(built: &BuiltModel) -> Vec<(NameTag, f64)> {
    let mut faces: Vec<(NameTag, f64)> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .filter_map(|s| {
            let tag = built.names.name_of(&s)?.tag.clone();
            matches!(tag, NameTag::HoleWall { .. } | NameTag::HoleFloor { .. })
                .then(|| (tag, NameRegistry::fingerprint(&s).centroid[2]))
        })
        .collect();
    faces.sort_by(|a, b| a.0.cmp(&b.0));
    faces
}

/// A 10 x 10 plate on XY that the plane cuts where `extent` says.
fn plate_at(extent: ExtrudeExtent) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 10.0));
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent,
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            ..Extrude::default()
        }),
    );
    pd
}

/// The plates an old hole on XY goes through: above its plane, below it and on both sides.
fn plates_around_xy() -> [PersistentData; 3] {
    [
        plate_at(ExtrudeExtent::Blind { depth: 5.0 }),
        plate_at(ExtrudeExtent::Blind { depth: -5.0 }),
        plate_at(ExtrudeExtent::Symmetric { depth: 5.0 }),
    ]
}

/// A hole through everything as it was saved before holes drilled one way.
fn old_through_hole(kind: HoleKind) -> Hole {
    Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(3.0, 3.0), Point2D::new(7.0, 6.0)],
        kind,
        extent: ExtrudeExtent::ThroughAll,
        drill: None,
        ..Hole::new(1.0)
    }
}

/// The part with the hole of step [`HOLE`] changed to `to`.
fn changed_to(pd: &PersistentData, to: &Hole) -> PersistentData {
    let mut pd = pd.clone();
    let step = pd.steps().iter().find(|s| s.id == Uuid::from_u128(HOLE));
    let Some(ModelingOperation::Hole(from)) = step.map(|s| s.operation.clone()) else {
        panic!("a hole");
    };
    for change in from.changes_to(to) {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(HOLE),
            change: ModelingChange::Hole(change),
        });
    }
    pd
}

/// Every named face and edge of `built`, with where it lies.
fn named(built: &BuiltModel) -> Vec<(TopoName, [i64; 3])> {
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let edges = built.shape.edges().map(|e| Shape::from_edge(&e));
    let mut named: Vec<_> = faces
        .chain(edges)
        .filter_map(|s| {
            let at = NameRegistry::fingerprint(&s).centroid;
            let name = built.names.name_of(&s)?.clone();
            Some((name, at.map(|c| (c * 1e4).round() as i64)))
        })
        .collect();
    named.sort_by_key(|(name, at)| (format!("{name:?}"), *at));
    named
}

const COUNTERBORE: HoleKind = HoleKind::Counterbore {
    diameter: 1.0,
    bore_diameter: 2.0,
    bore_depth: 1.0,
};
const COUNTERSINK: HoleKind = HoleKind::Countersink {
    diameter: 1.0,
    sink_diameter: 2.0,
    angle: Hole::SINK_ANGLE,
};

#[test]
fn an_old_hole_through_all_opened_without_a_change_keeps_shape_and_names() {
    for kind in [HoleKind::Simple { diameter: 1.0 }, COUNTERBORE, COUNTERSINK] {
        for mut pd in plates_around_xy() {
            let old = old_through_hole(kind);
            add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
            let before = pd.build();
            assert!(before.errors.is_empty(), "{:?}", before.errors);
            let after = changed_to(&pd, &old.drilled(&before.datum_frames)).build();
            assert!(after.errors.is_empty(), "{:?}", after.errors);
            let left =
                |a: &BuiltModel, b: &BuiltModel| a.shape.subtract(&b.shape).unwrap().volume();
            assert!(left(&before, &after).abs() < 1e-6, "{kind:?} cuts more");
            assert!(left(&after, &before).abs() < 1e-6, "{kind:?} cuts less");
            if matches!(kind, HoleKind::Simple { .. }) {
                assert_eq!(named(&after), named(&before));
            }
        }
    }
}

#[test]
fn a_rim_of_old_holes_that_overlap_keeps_its_fillet() {
    for mut pd in plates_around_xy() {
        let old = Hole {
            centers: vec![
                Point2D::new(3.0, 3.0),
                Point2D::new(3.7, 3.3),
                Point2D::new(7.0, 6.0),
            ],
            ..old_through_hole(HoleKind::Simple { diameter: 1.0 })
        };
        add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
        let before = pd.build();
        let drilled = old.drilled(&before.datum_frames);

        // The rims on the upper side, each arc a pick of its own.
        let edges = || before.shape.edges().map(|e| Shape::from_edge(&e));
        let height = |edge: &Shape| NameRegistry::fingerprint(edge).centroid[2];
        let top = edges().map(|e| height(&e)).fold(f64::MIN, f64::max);
        let rims: Vec<_> = edges()
            .filter(|e| (height(e) - top).abs() < 1e-6)
            .filter(|e| NameRegistry::fingerprint(e).size < 5.0)
            .map(|e| before.names.reference(&e, &before.shape).unwrap())
            .collect();
        assert_eq!(rims.len(), 3);
        for rims in [&rims[..1], &rims[1..2], &rims[..]] {
            let mut pd = pd.clone();
            add(
                &mut pd,
                30,
                ModelingOperation::Fillet(Fillet {
                    radius: 0.1,
                    target: FilletTarget::Edges(rims.to_vec()),
                    ..Fillet::default()
                }),
            );
            for diameter in [1.0, 1.2] {
                let mut wider = (old.clone(), drilled.clone());
                wider.0.set_diameter(diameter);
                wider.1.set_diameter(diameter);
                let [old, opened] = [wider.0, wider.1].map(|hole| {
                    let built = changed_to(&pd, &hole).build();
                    let errors: Vec<_> = built.errors.iter().map(ToString::to_string).collect();
                    let warnings: Vec<_> =
                        built.warnings.iter().map(|w| w.message.clone()).collect();
                    (errors, warnings, (built.shape.volume() * 1e6).round())
                });
                assert_eq!(opened, old, "{diameter} mm");
            }
        }
        assert_eq!(named(&changed_to(&pd, &drilled).build()), named(&before));
    }
}

/// The top of the lower plate in `pd`, framed around its middle.
fn top_face(pd: &PersistentData) -> SketchPlane {
    let built = pd.build();
    let at = [5.0, 5.0, 5.0];
    let faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let mut faces = faces.filter(|face| {
        let middle = NameRegistry::fingerprint(face).centroid;
        (0..3).all(|i| (middle[i] - at[i]).abs() < 1e-6)
    });
    let top = faces.next().expect("the plate has a top");
    SketchPlane::Face {
        reference: Box::new(built.names.reference(&top, &built.shape).unwrap()),
        frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
    }
}

/// Two plates with a gap between them, whose holes have a wall in each.
fn plates_with_a_gap() -> PersistentData {
    let mut pd = plate_at(ExtrudeExtent::Blind { depth: 5.0 });
    add(
        &mut pd,
        DATUM,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 8.0,
            ..Default::default()
        }),
    );
    let plane = SketchPlane::Datum(Uuid::from_u128(DATUM));
    let sketch = rect_sketch(plane, 200, (0.0, 0.0), (10.0, 10.0));
    add(&mut pd, 20, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        21,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(20),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            ..Extrude::default()
        }),
    );
    pd
}

#[test]
fn an_old_hole_on_a_face_between_two_plates_keeps_shape_and_names() {
    let mut pd = plates_with_a_gap();
    let old = Hole {
        plane: top_face(&pd),
        centers: vec![Point2D::new(1.0, 1.0)],
        ..old_through_hole(HoleKind::Simple { diameter: 1.0 })
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
    let before = pd.build();
    let drilled = old.drilled(&before.datum_frames);
    let after = changed_to(&pd, &drilled).build();
    let round = before
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some());
    assert_eq!(round.count(), 2, "a wall in each plate");
    assert_eq!(named(&after), named(&before));
    // A head goes into the face it was placed on, also where the hole goes on through the other plate.
    let headed = Hole {
        kind: COUNTERBORE,
        ..drilled
    };
    let headed = changed_to(&pd, &headed).build();
    assert!(headed.errors.is_empty(), "{:?}", headed.errors);
    assert!(headed.warnings.is_empty(), "{:?}", headed.warnings);
    let ring = PI * (1.0 - 0.25);
    assert!(close(
        before.shape.volume() - headed.shape.volume(),
        ring * 1.0
    ));
}

#[test]
fn an_old_hole_through_all_takes_every_change_in_its_dialog() {
    for mut pd in plates_around_xy() {
        let old = old_through_hole(HoleKind::Simple { diameter: 1.0 });
        let whole = pd.build().shape.volume();
        add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
        let before = pd.build();
        let opened = old.drilled(&before.datum_frames);
        let hole_of = |hole: &Hole| {
            let built = changed_to(&pd, hole).build();
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            (whole - built.shape.volume(), built)
        };

        let mut wider = opened.clone();
        wider.set_diameter(2.0);
        let (volume, built) = hole_of(&wider);
        assert!(close(volume, 2.0 * PI * 5.0), "{volume}");
        let walls = |built: &BuiltModel| -> Vec<NameTag> {
            hole_faces(built).into_iter().map(|(tag, _)| tag).collect()
        };
        assert_eq!(walls(&built), walls(&before), "a later step finds its wall");

        // On a plate above its plane or around it a head goes into it, below it says what to do.
        for kind in [COUNTERBORE, COUNTERSINK] {
            let (volume, built) = hole_of(&Hole {
                kind,
                ..opened.clone()
            });
            let warned = built.warnings.iter().map(|w| w.message.as_str());
            let warned: Vec<&str> = warned.collect();
            if volume > 2.0 * PI * 0.25 * 5.0 + 0.1 {
                assert!(warned.is_empty(), "{warned:?}");
            } else {
                assert!(
                    matches!(warned[..], [text] if text.contains("is outside the part. Press Flip")),
                    "{warned:?}"
                );
            }
            assert!(walls(&before).iter().all(|tag| walls(&built).contains(tag)));
        }

        let (volume, _) = hole_of(&Hole {
            kind: HoleKind::Hexagon {
                width: 2.0,
                turn: 0.0,
            },
            ..opened.clone()
        });
        let hexagon = 2.0 * 3.0_f64.sqrt();
        assert!(close(volume, 2.0 * hexagon * 5.0), "{volume}");
    }
}

#[test]
fn an_old_extent_no_drill_takes_fails_by_name_when_opened() {
    let extents = [
        ExtrudeExtent::Symmetric { depth: 4.0 },
        ExtrudeExtent::TwoSides {
            start: 1.0,
            end: 3.0,
        },
        ExtrudeExtent::UpToNext,
        ExtrudeExtent::UpToNextBackward,
    ];
    for extent in extents {
        let mut pd = plate_at(ExtrudeExtent::Symmetric { depth: 5.0 });
        let old = Hole {
            extent,
            ..old_through_hole(HoleKind::Simple { diameter: 1.0 })
        };
        add(&mut pd, HOLE, ModelingOperation::Hole(old.clone()));
        let after = changed_to(&pd, &old.drilled(&[])).build();
        let errors: Vec<_> = after.errors.iter().map(|e| &e.error).collect();
        assert_eq!(errors, [&WalkError::from(HoleError::DrillExtent)]);
    }
}

#[test]
fn a_drill_going_one_way_is_saved_without_both_ways() {
    let json = serde_json::to_value(Hole::new(5.0).drill).unwrap();
    assert!(json.get("both_ways").is_none(), "{json}");
    let saved = serde_json::json!({"tip": "Flat", "flipped": true});
    let read: Drill = serde_json::from_value(saved).unwrap();
    assert!(read.flipped && !read.oriented && !read.both_ways);
}
