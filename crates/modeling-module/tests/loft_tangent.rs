//! A loft that goes on from the faces beside its first or last section.

use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftEnd, LoftPoint};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};

use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{LoftFold, ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const XY: SketchPlane = SketchPlane::World(Plane::XY);
/// A block of 20 x 20 x 10 on XY.
const BLOCK_SKETCH: u128 = 1;
const BLOCK: u128 = 2;
/// The outline of the block's top.
const TOP: u128 = 3;
/// A square of 10 x 10, 30 above the block.
const ABOVE: u128 = 4;
/// A Point 30 above the block.
const TIP: u128 = 5;
const LOFT: u128 = 10;
const FILLET: u128 = 11;
const TANGENT: LoftEnd = LoftEnd::Tangent { weight: 1.0 };

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

fn square(z: f64, id_base: u128, half: f64) -> ModelingOperation {
    let plane = XY.with_offset(z);
    ModelingOperation::Sketch(rect_sketch(plane, id_base, (-half, -half), (half, half)))
}

/// The block with the sketches of two sections and a point over it.
fn sketches() -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, BLOCK_SKETCH, square(0.0, 1000, 10.0));
    let block = Extrude {
        sketch_id: id(BLOCK_SKETCH),
        regions: RegionSelection::All,
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        ..Extrude::default()
    };
    add(&mut pd, BLOCK, ModelingOperation::Extrude(block));
    add(&mut pd, TOP, square(10.0, 2000, 10.0));
    add(&mut pd, ABOVE, square(40.0, 3000, 5.0));
    let tip = SketchPoint {
        pos: Point2D::new(0.0, 0.0),
        fixed: false,
    };
    let tip = Sketch {
        points: std::iter::once((id(5000), tip)).collect(),
        entities: std::iter::empty::<(Uuid, SketchEntity)>().collect(),
        ..rect_sketch(XY.with_offset(40.0), 0, (0.0, 0.0), (1.0, 1.0))
    };
    add(&mut pd, TIP, ModelingOperation::Sketch(tip));
    pd
}

fn loft(start: LoftEnd, end: LoftEnd) -> Loft {
    Loft {
        sections: vec![id(TOP), id(ABOVE)],
        start,
        end,
        ..Loft::new()
    }
}

fn lofted(loft: Loft) -> PersistentData {
    let mut pd = sketches();
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn error(pd: &PersistentData) -> WalkError {
    let mut errors = pd.build().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0).error
}

fn face_names(built: &BuiltModel) -> Vec<TopoName> {
    let name = |face| built.names.name_of(&Shape::from_face(&face)).cloned();
    let mut names: Vec<TopoName> = built
        .shape
        .faces()
        .map(|face| name(face).expect("every face has a name"))
        .collect();
    names.sort();
    names
}

/// The volume of the loft from the block's top to the square above, tangent with `weight` at the start.
fn expected(weight: f64) -> f64 {
    // How far the sections lie apart on average along their outlines.
    let steps = 100_000;
    let apart = (0..steps)
        .map(|i| {
            let along = (f64::from(i) + 0.5) / f64::from(steps) * 2.0 - 1.0;
            (30.0_f64.powi(2) + 25.0 + (5.0 * along).powi(2)).sqrt() / f64::from(steps)
        })
        .sum::<f64>();
    let rise = weight * apart;
    let (rise_end, out_end) = (45.0 - rise / 2.0, -7.5);
    (0..steps)
        .map(|i| {
            let t = (f64::from(i) + 0.5) / f64::from(steps);
            let (t2, t3) = (t * t, t * t * t);
            let half = 10.0 - 5.0 * (3.0 * t2 - 2.0 * t3) + out_end * (t3 - t2);
            let up = 30.0 * (6.0 * t - 6.0 * t2)
                + rise * (3.0 * t2 - 4.0 * t + 1.0)
                + rise_end * (3.0 * t2 - 2.0 * t);
            4.0 * half * half * up / f64::from(steps)
        })
        .sum()
}

#[test]
fn a_tangent_start_goes_straight_on_from_the_block() {
    let free = build(&lofted(loft(LoftEnd::Free, LoftEnd::Free)));
    for weight in [0.5, 1.0, 2.9, 4.5] {
        let start = LoftEnd::Tangent { weight };
        let built = build(&lofted(loft(start, LoftEnd::Free)));
        let volume = built.shape.volume() - 4000.0;
        let expected = expected(weight);
        assert!(
            (volume / expected - 1.0).abs() < 1e-5,
            "weight {weight}: {volume} instead of {expected}"
        );
        assert!(built.notes.is_empty(), "{:?}", built.notes);
        assert_eq!(built.shape.solids().len(), 1);
        // The faces are called as without the tangent start, so later picks hold.
        assert_eq!(face_names(&built), face_names(&free));
    }
}

#[test]
fn a_loft_takes_every_operation() {
    let volume = |mode| {
        let loft = Loft {
            mode,
            ..loft(TANGENT, LoftEnd::Free)
        };
        let built = build(&lofted(loft));
        (built.shape.volume(), built.shape.solids().len())
    };
    let (added, one) = volume(ExtrudeMode::Add);
    let (apart, two) = volume(ExtrudeMode::NewBody);
    assert_eq!((one, two), (1, 2));
    assert!((added - apart).abs() < 1e-3, "{added} and {apart}");
}

#[test]
fn a_loft_cut_down_into_the_block_follows_its_sides() {
    let mut pd = sketches();
    add(&mut pd, 6, square(2.0, 6000, 4.0));
    let down = Loft {
        sections: vec![id(TOP), id(6)],
        mode: ExtrudeMode::Subtract,
        ..loft(TANGENT, LoftEnd::Free)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(down));
    let volume = build(&pd).shape.volume();
    assert!(volume > 0.0 && volume < 4000.0, "{volume}");
}

#[test]
fn a_tangent_loft_ends_in_a_point() {
    let loft = Loft {
        sections: vec![id(TOP), id(TIP)],
        points: vec![LoftPoint {
            sketch: id(TIP),
            point: id(5000),
        }],
        ..loft(TANGENT, LoftEnd::Free)
    };
    let built = build(&lofted(loft.clone()));
    let tip = |n: &TopoName| matches!(n.tag, NameTag::LoftTip { side: CapSide::End });
    let corners = built.shape.vertices();
    let named = corners.filter_map(|v| built.names.name_of(&Shape::from_vertex(&v)).cloned());
    assert_eq!(named.filter(tip).count(), 1);
    assert!(
        build(&lofted(Loft {
            start: LoftEnd::Free,
            ..loft.clone()
        }))
        .shape
        .volume()
            < built.shape.volume()
    );

    let end = Loft {
        end: TANGENT,
        ..loft
    };
    let reason = ProfileError::LoftTangentPoint(CapSide::End);
    assert_eq!(error(&lofted(end)), reason.into());
}

#[test]
fn an_end_without_faces_beside_it_says_so() {
    let above = lofted(loft(LoftEnd::Free, TANGENT));
    let reason = ProfileError::LoftNoFace(CapSide::End);
    assert_eq!(error(&above), reason.into());
    let message = error(&above).to_string();
    assert!(message.starts_with("The last section has an edge without a face beside it."));
    assert!(message.ends_with("or set End to Free."), "{message}");

    // A smaller square lies in the middle of the block's top, away from its sides.
    let mut inside = sketches();
    add(&mut inside, 6, square(10.0, 6000, 6.0));
    let from_inside = Loft {
        sections: vec![id(6), id(ABOVE)],
        ..loft(TANGENT, LoftEnd::Free)
    };
    add(&mut inside, LOFT, ModelingOperation::Loft(from_inside));
    let reason = ProfileError::LoftFlatFace(CapSide::Start);
    assert_eq!(error(&inside), reason.into());
}

#[test]
fn a_section_with_a_hole_is_refused_as_in_every_loft() {
    let mut pd = sketches();
    let mut ring = rect_sketch(XY.with_offset(10.0), 7000, (-10.0, -10.0), (10.0, 10.0));
    let hole = rect_sketch(XY, 7100, (-4.0, -4.0), (4.0, 4.0));
    ring.points.extend(hole.points);
    ring.entities.extend(hole.entities);
    add(&mut pd, 7, ModelingOperation::Sketch(ring));
    let holed = Loft {
        sections: vec![id(7), id(ABOVE)],
        ..loft(TANGENT, LoftEnd::Free)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(holed));
    assert_eq!(error(&pd), ProfileError::LoftSection.into());
}

#[test]
fn a_closed_loft_and_one_along_a_centerline_ignore_their_ends() {
    let closed = Loft {
        closed: true,
        ..loft(TANGENT, TANGENT)
    };
    assert!(!closed.is_tangent() && !closed.has_ends());
    assert!(loft(TANGENT, LoftEnd::Free).is_tangent());
}

#[test]
fn a_fillet_on_the_loft_holds_when_the_start_turns_tangent() {
    let mut pd = lofted(loft(LoftEnd::Free, LoftEnd::Free));
    let built = build(&pd);
    let mut faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let cap = faces.find(|f| {
        let name = built.names.name_of(f).unwrap();
        name.step == id(LOFT)
            && matches!(
                name.tag,
                NameTag::ExtrudeCap {
                    side: CapSide::End,
                    ..
                }
            )
    });
    let cap = cap.expect("the loft ends in a face");
    let fillet = Fillet {
        target: FilletTarget::Face(Box::new(TopoRef {
            name: built.names.name_of(&cap).unwrap().clone(),
            selector: RefSelector::Single,
            fingerprint: NameRegistry::fingerprint(&cap),
            adjacency: vec![],
        })),
        radius: 1.0,
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
    let free = build(&pd).shape.volume();
    pd.apply(ModelingTransaction::Edit {
        step_id: id(LOFT),
        change: ModelingChange::Loft(LoftChange::SetStart(TANGENT)),
    });
    let tangent = build(&pd).shape.volume();
    assert!(tangent > free + 100.0, "{tangent} and {free}");
}

#[test]
fn a_tangent_loft_uses_the_body_under_it() {
    let pd = lofted(loft(TANGENT, LoftEnd::Free));
    let at = |step| pd.steps().iter().position(|s| s.id == id(step)).unwrap();
    // Dropping the loft above the block would take its faces away.
    assert!(pd
        .order_blocker(at(LOFT)..at(LOFT) + 1, at(BLOCK))
        .is_some());
}

#[test]
fn the_ends_are_saved_only_when_set() {
    let free = Loft {
        follows_turns: false,
        ..loft(LoftEnd::Free, LoftEnd::Free)
    };
    let written = serde_json::to_string(&free).unwrap();
    assert!(!written.contains("start") && !written.contains("end"));
    let tangent = loft(TANGENT, LoftEnd::Tangent { weight: 2.5 });
    let written = serde_json::to_string(&tangent).unwrap();
    assert_eq!(serde_json::from_str::<Loft>(&written).unwrap(), tangent);
    let mut edited = free.clone();
    for change in free.changes_to(&tangent) {
        edited.apply_change(change);
    }
    assert_eq!(edited, tangent);
    assert_eq!(tangent.start.weight(), Some(1.0));
}

/// The block's top and the same outline 30 above it, under a second block when `between`.
fn equal(start: LoftEnd, end: LoftEnd, between: bool) -> PersistentData {
    let mut pd = sketches();
    add(&mut pd, 6, square(40.0, 6000, 10.0));
    if between {
        let block = Extrude {
            sketch_id: id(6),
            regions: RegionSelection::All,
            extent: ExtrudeExtent::Blind { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::NewBody),
            ..Extrude::default()
        };
        add(&mut pd, 7, ModelingOperation::Extrude(block));
    }
    let loft = Loft {
        sections: vec![id(TOP), id(6)],
        ..loft(start, end)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

#[test]
fn sides_that_fold_name_a_weight_that_builds() {
    let tangent =
        |weight: Option<f64>| weight.map_or(LoftEnd::Free, |w| LoftEnd::Tangent { weight: w });
    for weight in [3.5, 5.0, 20.0] {
        for (weights, between, advice) in [
            (
                [Some(weight), None],
                false,
                "Lower the weight of Start to 2.9 or less.",
            ),
            (
                [None, Some(weight)],
                true,
                "Lower the weight of End to 2.9 or less.",
            ),
            (
                [Some(weight); 2],
                true,
                "Lower the weights of Start and End to 2.9 or less.",
            ),
        ] {
            let folded = equal(tangent(weights[0]), tangent(weights[1]), between);
            let error = error(&folded);
            let WalkError::Profile(ProfileError::LoftFolds(fold)) = error else {
                panic!("{weights:?}: {error}");
            };
            let message = format!("The sides fold back over themselves. {advice}");
            assert_eq!(error.to_string(), message);
            let [start, end] = fold.lowered(weights).map(tangent);
            let built = build(&equal(start, end, between));
            let volume = if between { 20_000.0 } else { 16_000.0 };
            assert!((built.shape.volume() / volume - 1.0).abs() < 1e-6);
        }
    }
    let fold = LoftFold {
        end: Some(CapSide::End),
        hundredths: LoftFold::hundredths(0.004),
    };
    assert_eq!(
        fold.lowered([Some(5.0), Some(2.0)]),
        [Some(5.0), Some(0.01)]
    );
}

#[test]
fn a_loft_cut_from_the_floor_of_a_pocket_goes_on_down() {
    let mut pd = sketches();
    add(&mut pd, 6, square(10.0, 6000, 6.0));
    let pocket = Extrude {
        sketch_id: id(6),
        regions: RegionSelection::All,
        extent: ExtrudeExtent::Blind { depth: -4.0 },
        picked_mode: Some(ExtrudeMode::Subtract),
        ..Extrude::default()
    };
    add(&mut pd, 7, ModelingOperation::Extrude(pocket));
    add(&mut pd, 8, square(6.0, 8000, 6.0));
    add(&mut pd, 9, square(1.0, 9000, 3.0));
    assert!((build(&pd).shape.volume() - (4000.0 - 576.0)).abs() < 1e-6);
    let down = Loft {
        sections: vec![id(8), id(9)],
        mode: ExtrudeMode::Subtract,
        ..loft(TANGENT, LoftEnd::Free)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(down));
    let built = build(&pd);
    // At least the straight frustum between the two squares, at most the box around it.
    let cut = 4000.0 - 576.0 - built.shape.volume();
    assert!(cut > 420.0 && cut < 720.0, "{cut}");
    assert!(built.notes.is_empty(), "{:?}", built.notes);
}

#[test]
fn a_tangent_loft_to_a_circle_has_the_names_of_the_free_one() {
    let through = |start| {
        let mut pd = sketches();
        let mut above = rect_sketch(XY.with_offset(40.0), 0, (0.0, 0.0), (1.0, 1.0));
        let center = SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        };
        above.points = std::iter::once((id(6000), center)).collect();
        above.entities = std::iter::once((
            id(6001),
            SketchEntity::Circle {
                center: id(6000),
                radius: 6.0,
            },
        ))
        .collect();
        add(&mut pd, 6, ModelingOperation::Sketch(above));
        let loft = Loft {
            sections: vec![id(TOP), id(6)],
            ..loft(start, LoftEnd::Free)
        };
        add(&mut pd, LOFT, ModelingOperation::Loft(loft));
        build(&pd)
    };
    let (free, tangent) = (through(LoftEnd::Free), through(TANGENT));
    assert_eq!(face_names(&tangent), face_names(&free));
    assert!(tangent.shape.volume() > free.shape.volume() + 100.0);
}

#[test]
fn a_freed_end_forgets_its_weight_however_it_was_typed() {
    let mut pd = lofted(loft(TANGENT, LoftEnd::Tangent { weight: 1.5 }));
    pd.apply(ModelingTransaction::SetParameter(Parameter::new("w", "2")));
    for number in [Number::StartWeight, Number::EndWeight] {
        pd.apply(ModelingTransaction::SetExpression {
            step_id: id(LOFT),
            input: Input::Number(number),
            expression: Some(Expression::new("w", Units::default())),
            settled: None,
        });
    }
    let typed = |pd: &PersistentData| {
        let step = pd.steps().iter().find(|s| s.id == id(LOFT)).unwrap();
        [Number::StartWeight, Number::EndWeight]
            .map(|n| step.expressions.iter().any(|(i, _)| *i == Input::Number(n)))
    };
    assert_eq!(typed(&pd), [true, true]);
    for change in [
        LoftChange::SetStart(LoftEnd::Free),
        LoftChange::SetStart(TANGENT),
    ] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(LOFT),
            change: ModelingChange::Loft(change),
        });
        assert_eq!(typed(&pd), [false, true]);
    }
}
