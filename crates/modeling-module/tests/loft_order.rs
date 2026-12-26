//! Putting the sections of a loft in another order.

use modeling_module::model_names::ModelNames;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftPoint};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::StepWarning;
use modeling_module::topo::name::{NameTag, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::Isometry3;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use sketch_solver::math;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const LOFT: u128 = 10;
const FILLET: u128 = 11;
/// Half sizes of the three rectangles, 15 mm above each other.
const HALVES: [(f64, f64); 3] = [(10.0, 8.0), (6.0, 7.0), (9.0, 5.0)];

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

fn loft_of(sections: &[u128], points: &[u128]) -> Loft {
    let points = points.iter().map(|p| LoftPoint {
        sketch: id(*p),
        point: id(p * 1000),
    });
    Loft {
        sections: sections.iter().map(|s| id(*s)).collect(),
        points: points.collect(),
        ..Loft::new()
    }
}

fn sections(order: &[u128]) -> Vec<Uuid> {
    order.iter().map(|s| id(*s)).collect()
}

#[test]
fn a_section_moves_to_another_place() {
    let loft = loft_of(&[1, 2, 3, 4], &[]);
    assert_eq!(loft.reordered(0, 2), Some(sections(&[2, 3, 1, 4])));
    assert_eq!(loft.reordered(3, 0), Some(sections(&[4, 1, 2, 3])));
    assert_eq!(loft.reordered(1, 1), Some(sections(&[1, 2, 3, 4])));
    assert_eq!(loft.reordered(1, 4), None);
    assert_eq!(loft.reordered(4, 1), None);
    assert_eq!(Loft::new().reordered(0, 0), None);
}

#[test]
fn a_point_stays_at_an_end() {
    let loft = loft_of(&[1, 2, 3], &[1]);
    assert_eq!(loft.reordered(0, 1), None);
    assert_eq!(loft.reordered(1, 0), None);
    assert_eq!(loft.reordered(0, 2), Some(sections(&[2, 3, 1])));
    assert_eq!(loft.reordered(1, 2), Some(sections(&[1, 3, 2])));
    let both = loft_of(&[1, 2, 3, 4], &[1, 4]);
    assert_eq!(both.reordered(0, 3), None);
    assert_eq!(both.reordered(1, 2), Some(sections(&[1, 3, 2, 4])));
}

#[test]
fn a_point_in_the_middle_can_be_brought_to_an_end() {
    let loft = loft_of(&[1, 2, 3], &[2]);
    assert_eq!(loft.reordered(1, 0), Some(sections(&[2, 1, 3])));
    assert_eq!(loft.reordered(1, 2), Some(sections(&[1, 3, 2])));
    assert_eq!(loft.reordered(0, 1), Some(sections(&[2, 1, 3])));
}

fn lofted(order: &[u128]) -> PersistentData {
    let mut pd = PersistentData::default();
    for (i, (x, y)) in (1u128..).zip(HALVES) {
        let plane = SketchPlane::World(Plane::XY).with_offset(15.0 * (i - 1) as f64);
        let sketch = rect_sketch(plane, i * 1000, (-x, -y), (x, y));
        add(&mut pd, i, ModelingOperation::Sketch(sketch));
    }
    add(&mut pd, LOFT, ModelingOperation::Loft(loft_of(order, &[])));
    pd
}

fn reorder(pd: &mut PersistentData, order: &[u128]) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(LOFT),
        change: ModelingChange::Loft(LoftChange::SetSections(sections(order))),
    });
}

#[test]
fn a_loft_along_a_centerline_turns_around() {
    let mut pd = PersistentData::default();
    for (i, half) in [(1u128, 10.0), (2, 6.0)] {
        let plane = SketchPlane::World(Plane::XY).with_offset(15.0 * (i - 1) as f64);
        let sketch = rect_sketch(plane, i * 1000, (-half, -half), (half, half));
        add(&mut pd, i, ModelingOperation::Sketch(sketch));
    }
    let plane = SketchPlane::World(Plane::XZ);
    let mut line = outline(plane, 5000, &[(0.0, 0.0), (0.0, 15.0)]);
    line.entities.retain(|(line, _)| *line == id(5010));
    add(&mut pd, 5, ModelingOperation::Sketch(line));
    let centerline = CurveChain {
        sketch: id(5),
        curves: vec![id(5010)],
    };
    let along = Loft {
        centerline: centerline.clone(),
        ..loft_of(&[1, 2], &[])
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(along.clone()));
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    assert_eq!(along.reordered(0, 1), Some(sections(&[2, 1])));
    reorder(&mut pd, &[2, 1]);
    let ModelingOperation::Loft(turned) = &pd.steps().last().expect("the loft").operation else {
        panic!("the last step is the loft");
    };
    assert_eq!(turned.sections, sections(&[2, 1]));
    assert_eq!(turned.centerline, centerline);
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert!((after.shape.volume() - before.shape.volume()).abs() < 1e-3);
}

/// Whether `sub` touches the corner of the section `i` toward +X and +Y.
fn at_corner(sub: &Shape, i: usize) -> bool {
    let (x, y) = HALVES[i];
    let corner = Vertex::from_point(&Point::new(x, y, 15.0 * i as f64));
    sub.distance(&Shape::from_vertex(&corner))
        .is_some_and(|d| d.value < 1e-6)
}

/// The edge along the loft through the corners of all sections toward +X and +Y.
fn corner_edge(built: &BuiltModel) -> TopoRef {
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| (0..3).all(|i| at_corner(e, i)))
        .expect("an edge runs through the corners");
    built
        .names
        .reference(&edge, &built.shape)
        .expect("it has a name")
}

/// Clicks Looks right on `warning`.
fn accept(pd: &mut PersistentData, warning: &StepWarning) {
    assert!(!warning.accept.is_empty(), "it offers Looks right");
    for args in warning.accept.clone() {
        pd.apply(args);
    }
}

#[test]
fn a_fillet_keeps_its_edge_or_says_that_it_was_repaired() {
    let mut pd = lofted(&[1, 2, 3]);
    let fillet = Fillet {
        radius: 1.0,
        target: FilletTarget::Edges(vec![corner_edge(&pd.build())]),
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    assert!(before.warnings.is_empty(), "{:?}", before.warnings);

    // From the other end the shape is the same and only its names differ.
    reorder(&mut pd, &[3, 2, 1]);
    let turned = pd.build();
    assert!(turned.errors.is_empty(), "{:?}", turned.errors);
    assert!((turned.shape.volume() - before.shape.volume()).abs() < 1e-3);
    assert_eq!(turned.warnings.len(), 1, "{:?}", turned.warnings);
    accept(&mut pd, &turned.warnings[0]);
    let kept = pd.build();
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
    assert!((kept.shape.volume() - before.shape.volume()).abs() < 1e-3);
}

/// The corners of a regular polygon of radius `r`, the first one `turn` radians from +X.
fn polygon(count: u32, r: f64, turn: f64) -> Vec<(f64, f64)> {
    let angle = |i| turn + std::f64::consts::TAU * f64::from(i) / f64::from(count);
    (0..count)
        .map(|i| (r * math::cos(angle(i)), r * math::sin(angle(i))))
        .collect()
}

fn outline(plane: SketchPlane, base: u128, corners: &[(f64, f64)]) -> Sketch {
    let count = corners.len() as u128;
    let point = |(k, (x, y)): (u128, &(f64, f64))| {
        let pos = Point2D::new(*x, *y);
        (id(base + k), SketchPoint { pos, fixed: false })
    };
    let line = |k| {
        let (start, end) = (id(base + k), id(base + (k + 1) % count));
        (id(base + 10 + k), SketchEntity::Line { start, end })
    };
    Sketch {
        points: (0..).zip(corners).map(point).collect(),
        entities: (0..count).map(line).collect(),
        ..rect_sketch(plane, base, (0.0, 0.0), (1.0, 1.0))
    }
}

/// The `sections` 15 mm above each other, from the bottom up, joined in `order`.
fn stacked(sections: &[Vec<(f64, f64)>], order: &[u128]) -> PersistentData {
    stacked_from(0.0, sections, order)
}

/// [`stacked`] with the lowest section at the height `up`.
fn stacked_from(up: f64, sections: &[Vec<(f64, f64)>], order: &[u128]) -> PersistentData {
    let mut pd = PersistentData::default();
    for (i, corners) in (1u128..).zip(sections) {
        let plane = SketchPlane::World(Plane::XY).with_offset(up + 15.0 * (i - 1) as f64);
        let sketch = outline(plane, i * 1000, corners);
        add(&mut pd, i, ModelingOperation::Sketch(sketch));
    }
    add(&mut pd, LOFT, ModelingOperation::Loft(loft_of(order, &[])));
    pd
}

/// A pentagon, a triangle, a pentagon and a rectangle `deep` in half, whose sides are numbered since the corners differ in number.
fn uneven(deep: f64) -> PersistentData {
    raised(deep, 0.0)
}

/// [`uneven`] with every section `up` above its place.
fn raised(deep: f64, up: f64) -> PersistentData {
    let sections = [
        polygon(5, 9.0, 0.7),
        polygon(3, 10.0, 0.3),
        polygon(5, 9.0, 0.7),
        vec![(-10.0, -deep), (10.0, -deep), (10.0, deep), (-10.0, deep)],
    ];
    stacked_from(up, &sections, &[1, 2, 3, 4])
}

/// Rounds the piece of the front edge on top at its left corner.
fn round_front_edge(pd: &mut PersistentData) -> TopoRef {
    let built = pd.build();
    let corner = Vertex::from_point(&Point::new(-10.0, -8.0, 45.0));
    let corner = Shape::from_vertex(&corner);
    let named = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .filter(|e| e.distance(&corner).is_some_and(|d| d.value < 1e-6))
        .map(|e| built.names.reference(&e, &built.shape))
        .map(|named| named.expect("it has a name"))
        .find(|named| {
            let [_, y, z] = named.fingerprint.centroid;
            (y + 8.0).abs() < 1e-6 && (z - 45.0).abs() < 1e-6
        })
        .expect("an edge runs along the front from the corner");
    let fillet = Fillet {
        radius: 1.0,
        target: FilletTarget::Edges(vec![named.clone()]),
        end: None,
        more_sets: Vec::new(),
    };
    add(pd, FILLET, ModelingOperation::Fillet(fillet));
    named
}

#[test]
fn a_fillet_whose_number_went_to_another_edge_warns_and_stays_there() {
    let mut pd = uneven(8.0);
    let edge = round_front_edge(&mut pd);
    let before = pd.build();
    assert!(before.errors.is_empty(), "{:?}", before.errors);
    assert!(before.warnings.is_empty(), "{:?}", before.warnings);

    let mut bare = uneven(8.0);
    for pd in [&mut pd, &mut bare] {
        reorder(pd, &[1, 3, 2, 4]);
    }
    let bare = bare.build();
    let [taken] = bare.names.resolve_all(&edge)[..] else {
        panic!("the number leads to one edge");
    };
    let [_, y, z] = NameRegistry::fingerprint(taken).centroid;
    assert!(
        (y - 8.0).abs() < 1e-6 && (z - 45.0).abs() < 1e-6,
        "the back edge"
    );

    assert!(bare.names.found_by_fingerprint(&edge));
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    // The kernel rounds the back edge badly at any radius, which the fillet warns of as well.
    let repaired = |built: &BuiltModel| {
        let mut warnings = built.warnings.clone();
        warnings.retain(|warning| warning.message.contains("repaired from its position"));
        warnings
    };
    let [warning] = &repaired(&after)[..] else {
        panic!("one repaired pick, got {:?}", after.warnings);
    };
    assert_eq!(warning.step, id(FILLET));

    accept(&mut pd, warning);
    let kept = pd.build();
    assert!(repaired(&kept).is_empty(), "{:?}", kept.warnings);
    assert!((kept.shape.volume() - after.shape.volume()).abs() < 1e-6);
}

#[test]
fn a_fillet_on_a_section_drawn_a_bit_deeper_keeps_quiet() {
    let mut pd = uneven(8.0);
    round_front_edge(&mut pd);
    let fillet = pd.steps().last().expect("the fillet").operation.clone();
    let mut deeper = uneven(8.2);
    add(&mut deeper, FILLET, fillet);
    let built = deeper.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn a_loft_that_moves_as_a_whole_warns_and_keeps_its_edge() {
    let mut pd = uneven(8.0);
    round_front_edge(&mut pd);
    let volume = pd.build().shape.volume();
    let fillet = pd.steps().last().expect("the fillet").operation.clone();
    let mut higher = raised(8.0, 20.0);
    add(&mut higher, FILLET, fillet);
    let built = higher.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((built.shape.volume() - volume).abs() < 1e-3);
    let [warning] = &built.warnings[..] else {
        panic!("one warning, got {:?}", built.warnings);
    };
    accept(&mut higher, warning);
    let kept = higher.build();
    assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
}

/// How many of `picks` warn that they may have changed.
fn doubted(names: &NameRegistry, picks: &[TopoRef]) -> usize {
    picks
        .iter()
        .filter(|pick| names.found_by_fingerprint(pick))
        .count()
}

#[test]
fn a_copy_of_a_loft_warns_as_the_loft_itself() {
    let sections = [
        polygon(4, 9.0, 0.0),
        polygon(3, 10.0, 0.3),
        polygon(6, 9.0, 0.1),
        polygon(5, 8.0, 0.7),
    ];
    let before = Arc::new(stacked(&sections, &[2, 4, 3, 1]).build());
    let faces = before.shape.faces().map(|f| Shape::from_face(&f));
    let picks: Vec<TopoRef> = faces
        .map(|face| before.names.reference(&face, &before.shape))
        .map(|named| named.expect("every face has a name"))
        .collect();
    // No name of this loft says that its step is one.
    let tags = picks.iter().map(|pick| &pick.name.tag);
    assert!(tags
        .into_iter()
        .all(|tag| !matches!(tag, NameTag::LoftSide { .. })));

    let after = Arc::new(stacked(&sections, &[2, 3, 4, 1]).build());
    let count = doubted(&after.names, &picks);
    assert!(count > 0);

    let mut writer = Writer::new();
    let index = writer.model(&after);
    let bytes = writer.message(&index).expect("the model is written");
    let (reader, index): (Reader, ModelIndex) = Reader::read(&bytes).expect("and read back");
    let landed = reader.model(index).expect("the model of the message");
    assert_eq!(doubted(&landed.names, &picks), count, "from a worker");
    let placed = |source: &Arc<BuiltModel>| {
        let occurrence = Occurrence {
            id: id(20),
            data: project::DataId::from_uuid(id(21)),
            source: Arc::clone(source),
            placement: Isometry3::translation(5.0, 0.0, 0.0),
            grounded: false,
            shown: true,
            copy: None,
            document: None,
            drawn: None,
            file_color: None,
        };
        let shape = occurrence.placed_shape().expect("the kernel places it");
        (shape.clone(), ModelNames::placed([(occurrence, shape)]))
    };
    let (shape, names) = placed(&before);
    let faces = shape.faces().map(|f| Shape::from_face(&f));
    let on_placed: Vec<TopoRef> = faces
        .map(|face| names.reference(&face, &shape))
        .map(|named| named.expect("every face has a name"))
        .collect();
    let (_, names) = placed(&after);
    assert_eq!(doubted(&names, &on_placed), count, "on a placed part");
    let beside = names.beside(&on_placed[0].name);
    assert_eq!(doubted(beside, &on_placed), count, "beside a pick");
}
