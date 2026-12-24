//! Which end of an edge keeps the start radius after an earlier step changes.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget, RadiusSet};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{FilletError, WalkError};
use modeling_module::topo::name::RefSelector;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, fillets::*, rect_sketch};

const HEIGHT: f64 = 10.0;
/// Half the angle a flat 8 mm from the axis spans on a cylinder of radius 10.
const HALF: f64 = 0.643_501_108_793_284_4;

fn sketch(points: &[(f64, f64)], base: u128, entities: Vec<SketchEntity>) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (base..)
            .zip(points)
            .map(|(id, &(x, y))| {
                let pos = Point2D::new(x, y);
                (Uuid::from_u128(id), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (base + 50..).map(Uuid::from_u128).zip(entities).collect(),
        ..Sketch::default()
    }
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: if mode == ExtrudeMode::Subtract {
            ExtrudeExtent::ThroughAll
        } else {
            ExtrudeExtent::Blind { depth }
        },
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

/// The point at `angle` on the cylinder.
fn on_circle(angle: f64) -> (f64, f64) {
    (10.0 * angle.cos(), 10.0 * angle.sin())
}

/// A cylinder of radius 10 around Z with a flat cut into it 8 mm from the axis, facing `turned` from X.
/// `reversed` draws the outline of the cut the other way around.
fn cut_flat(turned: f64, height: f64, reversed: bool) -> PersistentData {
    cut_flat_at(0.0, turned, height, reversed)
}

/// [`cut_flat`] with the axis of the cylinder at `y` along Y.
fn cut_flat_at(y: f64, turned: f64, height: f64, reversed: bool) -> PersistentData {
    let mut pd = PersistentData::default();
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(100),
        radius: 10.0,
    };
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(sketch(&[(0.0, y)], 100, vec![circle])),
    );
    add(&mut pd, 2, extrude(1, height, ExtrudeMode::Add));
    let corners =
        [(8.0, -15.0), (20.0, -15.0), (20.0, 15.0), (8.0, 15.0)].map(|(x, along): (f64, f64)| {
            (
                x.mul_add(turned.cos(), -along * turned.sin()),
                x.mul_add(turned.sin(), along * turned.cos()) + y,
            )
        });
    let lines = (0..4)
        .map(|i| {
            let (start, end) = (Uuid::from_u128(200 + i), Uuid::from_u128(200 + (i + 1) % 4));
            let (start, end) = if reversed { (end, start) } else { (start, end) };
            SketchEntity::Line { start, end }
        })
        .collect();
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(sketch(&corners, 200, lines)),
    );
    add(&mut pd, 4, extrude(3, 0.0, ExtrudeMode::Subtract));
    pd
}

/// The same shape as [`cut_flat`] drawn as one outline of a line and an arc.
fn drawn_flat(turned: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let id = Uuid::from_u128;
    let outline = sketch(
        &[
            (0.0, 0.0),
            on_circle(turned - HALF),
            on_circle(turned + HALF),
        ],
        100,
        vec![
            SketchEntity::Line {
                start: id(101),
                end: id(102),
            },
            SketchEntity::Arc {
                center: id(100),
                start: id(102),
                end: id(101),
            },
        ],
    );
    add(&mut pd, 1, ModelingOperation::Sketch(outline));
    add(&mut pd, 2, extrude(1, HEIGHT, ExtrudeMode::Add));
    pd
}

/// The corners at both ends of the top edge of a flat facing `turned`, counterclockwise.
fn corners(turned: f64) -> [[f64; 3]; 2] {
    [turned - HALF, turned + HALF].map(|angle| {
        let (x, y) = on_circle(angle);
        [x, y, HEIGHT]
    })
}

/// A fillet of the top edge of the flat of `pd`, which faces along X, 1 mm at its clockwise end and 3 mm at the other.
fn on_flat(pd: &PersistentData) -> Fillet {
    changing(pd, &[[8.0, 0.0, HEIGHT]], corners(0.0)[0], [1.0, 3.0])
}

/// How far below `corner` the rounding ends on the upright edge there.
fn radius_below(built: &BuiltModel, corner: [f64; 3]) -> f64 {
    assert_eq!(built.errors, []);
    let ends = built.shape.vertices().map(|v| v.point()).filter(|p| {
        (p.x() - corner[0]).hypot(p.y() - corner[1]) < 1e-4 && (p.z() - corner[2]).abs() > 0.1
    });
    ends.map(|p| (corner[2] - p.z()).abs())
        .min_by(f64::total_cmp)
        .expect("the rounding ends above the lower corner")
}

/// The radii at the clockwise and at the counterclockwise end of the flat facing `turned`.
fn radii(built: &BuiltModel, turned: f64) -> [f64; 2] {
    corners(turned).map(|corner| radius_below(built, corner))
}

fn assert_radii(built: &BuiltModel, turned: f64, expected: [f64; 2]) {
    let found = radii(built, turned);
    assert!(
        (0..2).all(|i| (found[i] - expected[i]).abs() < 1e-2),
        "{found:?} at {turned}"
    );
}

#[test]
fn the_start_stays_at_its_end_when_a_cut_flat_is_tilted() {
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    for turned in [0.0, 0.03, -0.03] {
        let built = with(&cut_flat(turned, HEIGHT, false), fillet.clone()).build();
        assert_radii(&built, turned, [1.0, 3.0]);
        assert_eq!(built.warnings, []);
    }
}

#[test]
fn the_start_stays_at_its_end_when_a_drawn_flat_is_tilted() {
    let fillet = on_flat(&drawn_flat(0.0));
    for turned in [0.0, 0.05, -0.05] {
        let built = with(&drawn_flat(turned), fillet.clone()).build();
        assert_radii(&built, turned, [1.0, 3.0]);
        assert_eq!(built.warnings, []);
    }
}

#[test]
fn the_start_stays_at_its_end_all_the_way_around_and_warns_while_its_corner_does_not_confirm_it() {
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let mut warned = Vec::new();
    for step in 0..12 {
        let turned = f64::from(step) * std::f64::consts::PI / 6.0;
        let built = with(&cut_flat(turned, HEIGHT, false), fillet.clone()).build();
        assert_radii(&built, turned, [1.0, 3.0]);
        if !built.warnings.is_empty() {
            warned.push(step);
        }
    }
    // Past about 50 degrees the place of the corner no longer confirms the end.
    assert_eq!(warned, (2..=10).collect::<Vec<_>>());
}

/// Whether the kernel runs the edge of the flat at `middle`, which faces along X, counterclockwise.
fn runs_counterclockwise(pd: &PersistentData, middle: [f64; 3]) -> bool {
    let built = pd.build();
    let edge = built
        .names
        .resolve_single(&edge_at(pd, middle))
        .and_then(Shape::as_edge)
        .expect("the flat has an edge there");
    let (start, _) = edge.endpoints().expect("the edge has two ends");
    start.y() < 0.0
}

#[test]
fn the_start_stays_at_its_end_when_the_kernel_turns_the_edge_around() {
    let middle = [8.0, 0.0, -HEIGHT];
    let ends = corners(0.0).map(|[x, y, _]| [x, y, -HEIGHT]);
    let before = cut_flat(0.0, -HEIGHT, false);
    let mut after = before.clone();
    after.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(4),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: -30.0,
        })),
    });
    assert_ne!(
        runs_counterclockwise(&before, middle),
        runs_counterclockwise(&after, middle)
    );
    let fillet = changing(&before, &[middle], ends[0], [1.0, 3.0]);
    for pd in [before, after] {
        let built = with(&pd, fillet.clone()).build();
        let radii = ends.map(|end| radius_below(&built, end));
        assert!((radii[0] - 1.0).abs() < 1e-2, "{radii:?}");
        assert!((radii[1] - 3.0).abs() < 1e-2, "{radii:?}");
        assert_eq!(built.warnings, []);
    }
}

#[test]
fn an_extrude_turned_over_and_around_at_once_warns() {
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    for turned in [0.0, 1.0, 2.0] {
        let built = with(&cut_flat(turned, -HEIGHT, false), fillet.clone()).build();
        assert_eq!(built.errors, []);
        assert_eq!(built.warnings.len(), 1, "{turned}: {:?}", built.warnings);
    }
}

/// The one case left where nothing stored tells: the face runs the other way and the corner lies the other way too.
#[test]
fn an_extrude_turned_over_and_around_by_more_than_127_degrees_trades_the_ends_unnoticed() {
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let turned = 2.5;
    let built = with(&cut_flat(turned, -HEIGHT, false), fillet).build();
    assert_eq!(built.errors, []);
    assert_eq!(built.warnings, []);
}

#[test]
fn an_extrude_turned_over_warns_that_the_radii_may_have_traded_places() {
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let built = with(&cut_flat(0.0, -HEIGHT, false), fillet).build();
    assert_eq!(built.errors, []);
    let [warning] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings);
    };
    assert_eq!(
        warning.message,
        "The start and end radius may hold at the wrong ends after an earlier step changed, check them."
    );
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Fillet(FilletError::UnclearStart))
    );
}

#[test]
fn a_corner_named_without_a_number_keeps_the_start_when_the_extrude_is_turned_over() {
    let block = |depth| {
        let mut pd = PersistentData::default();
        let outline = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 10.0));
        add(&mut pd, 1, ModelingOperation::Sketch(outline));
        add(&mut pd, 2, extrude(1, depth, ExtrudeMode::Add));
        pd
    };
    let fillet = changing(&block(10.0), &[FRONT], [0.0, 0.0, 10.0], [1.0, 3.0]);
    let built = with(&block(-10.0), fillet).build();
    let radii = [0.0, 10.0].map(|x| radius_below(&built, [x, 0.0, -10.0]));
    assert!((radii[0] - 1.0).abs() < 1e-2, "{radii:?}");
    assert!((radii[1] - 3.0).abs() < 1e-2, "{radii:?}");
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
}

#[test]
fn looks_right_keeps_the_ends_and_stops_the_warning() {
    let turned = std::f64::consts::PI;
    let fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let mut pd = with(&cut_flat(turned, HEIGHT, false), fillet);
    let accept = pd.build().warnings.pop().expect("the ends warn").accept;
    assert!(!accept.is_empty(), "Looks right keeps the ends");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let ModelingOperation::Fillet(fillet) = &pd.steps()[4].operation else {
        panic!("the last step is the fillet");
    };
    let start = &fillet.end.as_ref().expect("the radius changes").start;
    for held in [&start.face, &start.corner] {
        assert!(matches!(held.selector, RefSelector::Near(_)));
    }
    let built = pd.build();
    assert_eq!(built.warnings, []);
    assert_radii(&built, turned, [1.0, 3.0]);
}

#[test]
fn a_warning_of_a_further_set_names_the_set() {
    let base = cut_flat(0.0, HEIGHT, false);
    let bottom = edge_at(&base, [8.0, 0.0, 0.0]);
    let one = on_flat(&base);
    let mut two = Fillet::new(0.5, FilletTarget::Edges(vec![bottom]));
    two.more_sets = vec![RadiusSet {
        id: set_id(1),
        radius: one.radius,
        edges: one.edges().cloned().collect(),
        end: one.end,
    }];
    let turned = std::f64::consts::PI;
    let built = with(&cut_flat(turned, HEIGHT, false), two).build();
    let [warning] = built.warnings.as_slice() else {
        panic!("{:?}", built.warnings);
    };
    assert_eq!(
        warning.message,
        "In set 2, the start and end radius may hold at the wrong ends after an earlier step changed, check them."
    );
    assert_eq!(
        warning.pick_again,
        Some(WalkError::FilletSet {
            set: 1,
            error: FilletError::UnclearStart
        })
    );
}

#[test]
fn a_start_nothing_tells_apart_fails_the_step() {
    let mut fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let end = fillet.end.as_mut().expect("the radius changes");
    end.start.face.name.step = Uuid::from_u128(77);
    // A quarter turn puts both corners equally far from where the first was.
    let turned = std::f64::consts::FRAC_PI_2;
    let error = error_of(&cut_flat(turned, HEIGHT, false), fillet);
    assert_eq!(error, FilletError::UnclearStart.into());
}

#[test]
fn a_start_told_only_by_its_place_warns() {
    let mut fillet = on_flat(&cut_flat(0.0, HEIGHT, false));
    let end = fillet.end.as_mut().expect("the radius changes");
    end.start.face.name.step = Uuid::from_u128(77);
    let built = with(&cut_flat(0.03, HEIGHT, false), fillet).build();
    assert_radii(&built, 0.03, [1.0, 3.0]);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
}

#[test]
fn looks_right_on_a_repaired_edge_keeps_its_ends_told_apart() {
    let base = cut_flat(0.0, HEIGHT, false);
    let built = base.build();
    let mut fillet = on_flat(&base);
    let edge = built
        .names
        .resolve_single(fillet.edges().next().expect("it has an edge"))
        .expect("the edge is there");
    let mut edge = built
        .names
        .reference(edge, &built.shape)
        .expect("the edge has a name");
    // A name no edge has any more, so the edge is found by its neighbors.
    edge.name.parents.push(edge.name.clone());
    fillet.target = FilletTarget::Edges(vec![edge.clone()]);
    fillet.end.as_mut().expect("the radius changes").start.edge = edge;

    let y = -100.0;
    let moved = corners(0.0).map(|[x, along, z]| [x, along + y, z]);
    let mut pd = with(&cut_flat_at(y, 0.0, HEIGHT, false), fillet);
    let mut warnings = pd.build().warnings;
    let warning = warnings.pop().expect("the repair warns");
    assert_eq!(warnings, []);
    pd.apply(
        warning
            .accept
            .into_iter()
            .next()
            .expect("Looks right keeps the repair"),
    );
    let built = pd.build();
    assert_eq!(built.warnings, []);
    let radii = moved.map(|corner| radius_below(&built, corner));
    assert!((radii[0] - 1.0).abs() < 1e-2, "{radii:?}");
    assert!((radii[1] - 3.0).abs() < 1e-2, "{radii:?}");
}
