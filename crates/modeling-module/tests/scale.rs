// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::{add, assert_numbered_apart, bottle, rect_sketch};
use modeling_module::body::BodyId;
use modeling_module::expression::{Expression, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::scale::{Scale, ScaleCenter, ScaleChange};
use modeling_module::operation::sketch::{Plane, Point2D, SketchEntity, SketchPlane, SketchPoint};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Delete, ModelingTransaction, PersistentData, WalkCache,
};
use modeling_module::step_error::{ScaleError, WalkError};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

const SCALE: u128 = 20;
const LATER: u128 = 30;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A box from `min` to `max` on XY extruded `depth` up as a new body, built from steps `base` and `base + 1`.
fn block(pd: &mut PersistentData, base: u128, min: (f64, f64), max: (f64, f64), depth: f64) {
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), base * 100, min, max);
    add(pd, base, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(base),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::NewBody),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    add(pd, base + 1, ModelingOperation::Extrude(extrude));
}

/// A block from 10 to 14, 0 to 2 and 0 to 6, and one from 20 to 22, 0 to 2 and 0 to 2.
fn two_blocks() -> (PersistentData, Vec<BodyId>) {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (10.0, 0.0), (14.0, 2.0), 6.0);
    block(&mut pd, 3, (20.0, 0.0), (22.0, 2.0), 2.0);
    let ids = ids(&pd.build());
    (pd, ids)
}

fn ids(built: &BuiltModel) -> Vec<BodyId> {
    built.bodies.iter().map(|b| b.id.clone()).collect()
}

fn scale(pd: &mut PersistentData, bodies: Vec<BodyId>, center: ScaleCenter, factor: f64) {
    let scale = Scale {
        bodies,
        center,
        factor,
    };
    add(pd, SCALE, ModelingOperation::Scale(scale));
}

fn change(pd: &mut PersistentData, change: ScaleChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SCALE),
        change: ModelingChange::Scale(change),
    });
}

fn bounds(shape: &Shape) -> [f64; 6] {
    let (min, max) = shape.bounding_box().expect("the shape has bounds");
    [min[0], min[1], min[2], max[0], max[1], max[2]]
}

fn near(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// `built` is sound, and its bodies fill the boxes `expected`.
#[track_caller]
fn assert_boxes(built: &BuiltModel, expected: &[[f64; 6]]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.bodies.iter().all(|b| b.shape.is_valid()));
    let found: Vec<[f64; 6]> = built.bodies.iter().map(|b| bounds(&b.shape)).collect();
    assert!(
        near(found.as_flattened(), expected.as_flattened()),
        "{found:?}, expected {expected:?}"
    );
    assert_numbered_apart(built);
}

/// A reference to the vertex of `built` at `at`.
fn vertex_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let vertex = (built.shape.vertices())
        .find(|v| {
            let (x, y, z) = v.get_coordinates();
            near(&[x, y, z], &at)
        })
        .expect("a vertex lies there");
    let reference = (built.names).reference(&Shape::from_vertex(&vertex), &built.shape);
    reference.expect("the vertex is named")
}

fn errors(built: &BuiltModel) -> Vec<&WalkError> {
    built.errors.iter().map(|e| &e.error).collect()
}

const SMALL: [f64; 6] = [20.0, 0.0, 0.0, 22.0, 2.0, 2.0];

#[test]
fn a_new_scale_keeps_the_middle_of_its_body_in_place() {
    let (mut pd, ids) = two_blocks();
    scale(&mut pd, ids[..1].to_vec(), ScaleCenter::default(), 0.5);
    assert_boxes(&pd.build(), &[[11.0, 0.5, 1.5, 13.0, 1.5, 4.5], SMALL]);
}

#[test]
fn several_bodies_scale_about_their_common_middle() {
    let (mut pd, ids) = two_blocks();
    scale(&mut pd, ids, ScaleCenter::Bodies, 2.0);
    // The box around both runs from (10, 0, 0) to (22, 2, 6).
    let expected = [
        [4.0, -1.0, -3.0, 12.0, 3.0, 9.0],
        [24.0, -1.0, -3.0, 28.0, 3.0, 1.0],
    ];
    assert_boxes(&pd.build(), &expected);
}

#[test]
fn a_scale_about_the_origin_moves_a_body_beside_it() {
    let (mut pd, ids) = two_blocks();
    scale(&mut pd, ids[..1].to_vec(), ScaleCenter::Origin, 2.0);
    assert_boxes(&pd.build(), &[[20.0, 0.0, 0.0, 28.0, 4.0, 12.0], SMALL]);
}

#[test]
fn a_scale_about_a_vertex_keeps_it_in_place_and_follows_it() {
    let (mut pd, ids) = two_blocks();
    let corner = vertex_at(&pd.build(), [14.0, 2.0, 6.0]);
    let center = ScaleCenter::Vertex(Some(Box::new(corner)));
    scale(&mut pd, ids[..1].to_vec(), center, 2.0);
    assert_boxes(&pd.build(), &[[6.0, -2.0, -6.0, 14.0, 2.0, 6.0], SMALL]);
    let depth = ExtrudeExtent::Blind { depth: 8.0 };
    pd.apply(ModelingTransaction::Edit {
        step_id: id(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(depth)),
    });
    assert_boxes(&pd.build(), &[[6.0, -2.0, -8.0, 14.0, 2.0, 8.0], SMALL]);
}

#[test]
fn a_scale_without_a_body_or_its_vertex_builds_nothing() {
    let (mut pd, ids) = two_blocks();
    let before = pd.build();
    let whole: Vec<[f64; 6]> = before.bodies.iter().map(|b| bounds(&b.shape)).collect();
    scale(&mut pd, Vec::new(), ScaleCenter::Bodies, 2.0);
    assert_boxes(&pd.build(), &whole);
    change(&mut pd, ScaleChange::SetBodies(ids));
    change(&mut pd, ScaleChange::SetCenter(ScaleCenter::Vertex(None)));
    assert_boxes(&pd.build(), &whole);
}

#[test]
fn a_scaled_body_keeps_its_id_and_later_picks_hold_while_the_factor_changes() {
    let (mut pd, ids) = two_blocks();
    let before = pd.build();
    let upright = before
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| near(&bounds(e), &[10.0, 0.0, 0.0, 10.0, 0.0, 6.0]))
        .expect("the block has an upright edge");
    let edge = (before.names).reference(&upright, &before.shape);
    let edges = vec![edge.expect("the edge is named")];
    scale(&mut pd, ids[..1].to_vec(), ScaleCenter::Bodies, 2.0);
    let fillet = Fillet {
        radius: 0.5,
        target: FilletTarget::Edges(edges),
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, LATER, ModelingOperation::Fillet(fillet));
    for factor in [2.0f64, 3.0, 0.8] {
        change(&mut pd, ScaleChange::SetFactor(factor));
        let built = pd.build();
        assert!(built.errors.is_empty(), "{factor}: {:?}", built.errors);
        assert!(built.warnings.is_empty(), "{factor}: {:?}", built.warnings);
        assert_eq!(self::ids(&built), ids);
        let corner = (1.0 - PI / 4.0) * 0.25 * 6.0 * factor;
        let expected = factor.powi(3).mul_add(48.0, -corner);
        let volume = built.bodies[0].shape.volume();
        assert!((volume - expected).abs() < 1e-6, "{volume}, {expected}");
    }
}

#[test]
fn every_face_edge_and_vertex_keeps_its_name() {
    let mut pd = bottle(1, 2);
    let before = pd.build();
    scale(&mut pd, ids(&before), ScaleCenter::Origin, 25.4);
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    let named = |built: &BuiltModel| {
        let mut names: Vec<String> = (built.shape.faces().map(|f| Shape::from_face(&f)))
            .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
            .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)))
            .map(|sub| format!("{:?}", built.names.name_of(&sub).expect("it is named")))
            .collect();
        names.sort();
        names
    };
    assert_eq!(named(&after), named(&before));
}

#[test]
fn a_scale_whose_body_or_vertex_is_gone_says_so() {
    let (mut pd, ids) = two_blocks();
    let corner = vertex_at(&pd.build(), [20.0, 0.0, 0.0]);
    let center = ScaleCenter::Vertex(Some(Box::new(corner)));
    scale(&mut pd, ids[..1].to_vec(), center, 2.0);
    let without = |step: u128| {
        let mut pd = pd.clone();
        pd.apply(ModelingTransaction::Delete(Delete {
            id: id(step),
            name: String::new(),
        }));
        pd.build()
    };
    let built = without(4);
    assert_eq!(
        errors(&built),
        [&WalkError::Scale(ScaleError::MissingVertex)]
    );
    let whole = [10.0, 0.0, 0.0, 14.0, 2.0, 6.0];
    assert!(near(&bounds(&built.bodies[0].shape), &whole));
    assert_eq!(
        errors(&without(2)),
        [&WalkError::Scale(ScaleError::MissingBody)]
    );
}

#[test]
fn a_factor_out_of_range_fails_and_leaves_the_body() {
    let (mut pd, ids) = two_blocks();
    scale(&mut pd, ids[..1].to_vec(), ScaleCenter::Bodies, 1.0);
    for factor in [0.0, -1.0, 1e-4, 1001.0, f64::NAN] {
        change(&mut pd, ScaleChange::SetFactor(factor));
        let built = pd.build();
        assert_eq!(errors(&built), [&WalkError::Scale(ScaleError::Factor)]);
        assert!((built.bodies[0].shape.volume() - 48.0).abs() < 1e-6);
    }
}

#[test]
fn a_factor_takes_an_expression_without_a_unit() {
    let (mut pd, ids) = two_blocks();
    scale(&mut pd, ids[1..].to_vec(), ScaleCenter::Bodies, 1.0);
    let mut typed = |text: &str| {
        pd.apply(ModelingTransaction::SetExpression {
            step_id: id(SCALE),
            input: Input::Number(Number::Factor),
            expression: Some(Expression::new(text, Units::default())),
            settled: None,
        });
        pd.build()
    };
    let volume = typed("1 + 1 / 2").bodies[1].shape.volume();
    assert!((volume - 27.0).abs() < 1e-6, "{volume}");
    assert_eq!(typed("2 mm").errors.len(), 1);
}

#[test]
fn the_body_center_is_the_same_whichever_faces_were_meshed_before() {
    let mut pd = PersistentData::default();
    // A block whose end bulges to an arc's farthest point, which lies between the corners of its
    // triangles, and whose flat end a Through all cut notches.
    let mut outline = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (10.0, 4.0));
    let center = id(120);
    let (start, turn) = (Point2D::new(10.0, 0.0), 1.9f64);
    let middle = Point2D::new(9.0, 2.5);
    let (dx, dy) = (start.x - middle.x, start.y - middle.y);
    let end = Point2D::new(
        turn.sin().mul_add(-dy, turn.cos().mul_add(dx, middle.x)),
        turn.cos().mul_add(dy, turn.sin().mul_add(dx, middle.y)),
    );
    outline.points[2].1.pos = end;
    let fixed = false;
    outline
        .points
        .push((center, SketchPoint { pos: middle, fixed }));
    outline.entities[1].1 = SketchEntity::Arc {
        center,
        start: id(101),
        end: id(102),
    };
    add(&mut pd, 1, ModelingOperation::Sketch(outline));
    let extrude = |sketch: u128, extent, mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: id(sketch),
            extent,
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        })
    };
    let blind = ExtrudeExtent::Blind { depth: 3.0 };
    add(&mut pd, 2, extrude(1, blind, ExtrudeMode::NewBody));
    let notch = rect_sketch(SketchPlane::World(Plane::XY), 300, (-1.0, 1.0), (1.0, 3.0));
    add(&mut pd, 3, ModelingOperation::Sketch(notch));
    let through = ExtrudeExtent::ThroughAll;
    add(&mut pd, 4, extrude(3, through, ExtrudeMode::Subtract));
    let bodies = ids(&pd.build());
    scale(&mut pd, bodies, ScaleCenter::Bodies, 25.4);
    let corners = |built: &BuiltModel| -> Vec<f64> {
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let mut corners: Vec<[f64; 3]> = (built.shape.vertices())
            .map(|v| v.get_coordinates().into())
            .collect();
        corners.sort_by(|a, b| a.partial_cmp(b).expect("coordinates are numbers"));
        corners.concat()
    };
    let fresh = corners(&pd.build());
    let cache = WalkCache::default();
    for factor in [25.4, 25.0, 25.4] {
        change(&mut pd, ScaleChange::SetFactor(factor));
        let cached = corners(&pd.build_cached(&NoProject, &cache.walk()));
        if (factor - 25.4).abs() < 1e-9 {
            let apart = (fresh.iter().zip(&cached)).map(|(a, b)| (a - b).abs());
            let apart = apart.fold(0.0, f64::max);
            assert!(apart < 1e-9, "the corners moved by {apart} mm");
        }
    }
}
