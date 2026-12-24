//! Offset of projected edges that run through the rounded corner of a body with slanted sides, where the corner is no circle.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::{add, rect_sketch};
use modeling_module::free_curve::Chain;
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::oval::OvalPart;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::{Edge, Shape};
use std::sync::Arc;
use uuid::Uuid;

const SKETCH: u128 = 900;
const PATTERN: u128 = 950;
const FRONT: u128 = 1;
const CORNER: u128 = 2;
const RIGHT: u128 = 3;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

fn reference(built: &BuiltModel, edge: &Edge) -> TopoRef {
    let sub = Shape::from_edge(edge);
    TopoRef {
        name: built.names.name_of(&sub).expect("edges are named").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

/// The ends of `edge` as `[x, y, z]`.
fn ends(edge: &Edge) -> Option<[[f64; 3]; 2]> {
    let (a, b) = edge.endpoints()?;
    let place = |p: occara::geom::Point| [p.x(), p.y(), p.z()];
    Some([place(a.point()), place(b.point())])
}

/// A plate on a plane tilted by 20 degrees about the X axis, 40 wide, one corner rounded by 8. Seen from above that corner is part of an ellipse.
fn tilted_plate() -> PersistentData {
    let mut pd = PersistentData::default();
    let datum = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        offset: 0.0,
        kind: DatumKind::Angle {
            axis: Some(Axis {
                reference: AxisRef::World(WorldAxis::X),
                flip: false,
                oriented: true,
            }),
            angle: 20.0_f64.to_radians(),
        },
    };
    add(&mut pd, 10, ModelingOperation::Datum(datum));
    let mut sketch = Sketch {
        plane: SketchPlane::Datum(id(10)),
        ..Sketch::default()
    };
    let places = [
        (0.0, 0.0),
        (32.0, 0.0),
        (40.0, 8.0),
        (40.0, 30.0),
        (0.0, 30.0),
        (32.0, 8.0),
    ];
    for (n, (x, y)) in (1..).zip(places) {
        let point = SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        };
        sketch.points.push((id(n), point));
    }
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    let corner = SketchEntity::Arc {
        center: id(6),
        start: id(2),
        end: id(3),
    };
    sketch.entities = vec![
        (id(11), line(1, 2)),
        (id(12), corner),
        (id(13), line(3, 4)),
        (id(14), line(4, 5)),
        (id(15), line(5, 1)),
    ];
    add(&mut pd, 20, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(20),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: true,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    add(&mut pd, 30, ModelingOperation::Extrude(extrude));
    pd
}

/// A block 60 by 40 whose front and right side lean inward by 3 degrees, the edge between them rounded by 8.
fn leaning_block() -> PersistentData {
    let lean = 20.0 * 3.0_f64.to_radians().tan();
    let mut pd = PersistentData::default();
    let floor = SketchPlane::World(Plane::XY);
    let foot = rect_sketch(floor.clone(), 100, (-30.0, -20.0), (30.0, 20.0));
    let top = rect_sketch(
        floor.with_offset(20.0),
        200,
        (-30.0, lean - 20.0),
        (30.0 - lean, 20.0),
    );
    add(&mut pd, 10, ModelingOperation::Sketch(foot));
    add(&mut pd, 20, ModelingOperation::Sketch(top));
    let loft = Loft {
        sections: vec![id(10), id(20)],
        mode: ExtrudeMode::Add,
        ..Loft::default()
    };
    add(&mut pd, 30, ModelingOperation::Loft(loft));
    let built = build(&pd);
    let upright = built.shape.edges().find(|edge| {
        ends(edge).is_some_and(|[a, b]| {
            let low = if a[2] < b[2] { a } else { b };
            (a[2] - b[2]).abs() > 19.0 && low[0] > 29.0 && low[1] < -19.0
        })
    });
    let fillet = Fillet {
        radius: 8.0,
        target: FilletTarget::Edges(vec![reference(&built, &upright.expect("it has the edge"))]),
        more_sets: Vec::new(),
        end: None,
    };
    add(&mut pd, 40, ModelingOperation::Fillet(fillet));
    pd
}

/// Projects the front, the corner and the right side of the outline whose edges `on_foot` takes into a new sketch on XY.
fn project_outline(pd: &mut PersistentData, on_foot: impl Fn([f64; 3]) -> bool) {
    add(
        pd,
        SKETCH,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            ..Sketch::default()
        }),
    );
    let built = build(pd);
    let foot: Vec<(Edge, [[f64; 3]; 2])> = built
        .shape
        .edges()
        .filter_map(|edge| ends(&edge).map(|ends| (edge, ends)))
        .filter(|(_, ends)| ends.iter().all(|p| on_foot(*p)))
        .collect();
    let all = || foot.iter().flat_map(|(_, ends)| ends);
    let front = all().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let right = all().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    for (edge, ends) in &foot {
        let at_front = ends.map(|p| (p[1] - front).abs() < 1e-6);
        let at_right = ends.map(|p| (p[0] - right).abs() < 1e-6);
        let entity = match (at_front, at_right) {
            ([true, true], _) => FRONT,
            (_, [true, true]) => RIGHT,
            ([true, false], [false, true]) | ([false, true], [true, false]) => CORNER,
            _ => continue,
        };
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::AddEntity {
                id: id(entity),
                entity: SketchEntity::Projected {
                    reference: Arc::new(reference(&built, edge)),
                },
            }),
        });
    }
}

fn walked(built: &BuiltModel) -> &Sketch {
    let sketch = built.sketches.iter().find(|(step, _)| *step == id(SKETCH));
    &sketch.expect("the sketch is walked").1
}

fn entity(sketch: &Sketch, curve: Uuid) -> SketchEntity {
    sketch.entity(curve).expect("the curve is there")
}

/// How far `p` lies from `curve`, a part of an ellipse or a curve of no simple kind.
fn distance_from(sketch: &Sketch, curve: Uuid, p: Point2D) -> f64 {
    let entity = entity(sketch, curve);
    OvalPart::of(sketch, &entity)
        .map(|part| part.nearest(p))
        .or_else(|| Some(Chain::of(sketch, &entity)?.nearest(p)))
        .expect("the corner is a curve")
        .1
}

fn check(mut pd: PersistentData, on_foot: impl Fn([f64; 3]) -> bool) {
    project_outline(&mut pd, on_foot);
    let outline = [FRONT, CORNER, RIGHT].map(id);
    for distance in [3.0, -3.0] {
        let mut pd = pd.clone();
        let built = build(&pd);
        let mut picked = walked(&built).connected_chain(outline[0]);
        picked.sort();
        assert_eq!(picked, outline, "a click takes the whole chain");
        let mut pattern = SketchPattern {
            sources: outline.to_vec(),
            kind: PatternKind::Offset {
                distance,
                right: Vec::new(),
            },
            mixed_ids: false,
        };
        assert!(outline
            .iter()
            .all(|curve| pattern.can_copy(walked(&built), *curve)));
        pattern.resolve_offset_sides(walked(&built), None);
        pd.apply(ModelingTransaction::Edit {
            step_id: id(SKETCH),
            change: ModelingChange::Sketch(SketchChange::SetPattern {
                id: id(PATTERN),
                pattern,
            }),
        });
        let built = build(&pd);
        let sketch = walked(&built);
        assert_eq!(sketch.offset_too_large(id(PATTERN)), None);
        let copies = outline.map(|source| copy_id(id(PATTERN), source, 1));
        let mut joined = sketch.connected_chain(copies[1]);
        joined.sort();
        let mut expected = copies.to_vec();
        expected.sort();
        assert_eq!(joined, expected, "the copies join at the corner");
        let copied = Chain::of(sketch, &entity(sketch, copies[1])).expect("it has a shape");
        for step in 0..=100 {
            let at = copied.at(copied.end() * f64::from(step) / 100.0);
            let off = distance_from(sketch, outline[1], at);
            assert!((off - 3.0).abs() < 1e-3, "{off} off at {at:?}");
        }
    }
}

#[test]
fn an_offset_runs_round_the_corner_of_a_tilted_plate() {
    let slope = 20.0_f64.to_radians().tan();
    check(tilted_plate(), |p| p[1].mul_add(-slope, p[2]).abs() < 1e-6);
}

#[test]
fn an_offset_runs_round_the_fillet_between_two_leaning_sides() {
    check(leaning_block(), |p| p[2].abs() < 1e-6);
}
