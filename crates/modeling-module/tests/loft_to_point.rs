//! A loft that starts or ends at a sketch point.

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftPoint};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const XY: SketchPlane = SketchPlane::World(Plane::XY);
/// A square of 20 x 20 on XY.
const BASE: u128 = 1;
/// A Point 30 above the base's middle.
const TIP: u128 = 2;
/// A square of 10 x 10, 15 above the base.
const MIDDLE: u128 = 3;
/// A Point 10 under the base's middle.
const FOOT: u128 = 4;
const SPINE: u128 = 5;
const BLOCK: u128 = 6;
const LOFT: u128 = 10;
const FILLET: u128 = 11;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// The Point of sketch `sketch`.
const fn point(sketch: u128) -> LoftPoint {
    LoftPoint {
        sketch: id(sketch),
        point: id(sketch * 1000),
    }
}

fn point_sketch(sketch: u128, z: f64, at: (f64, f64)) -> Sketch {
    let at = SketchPoint {
        pos: Point2D::new(at.0, at.1),
        fixed: false,
    };
    Sketch {
        plane: XY.with_offset(z),
        points: std::iter::once((point(sketch).point, at)).collect(),
        entities: std::iter::empty().collect(),
        ..rect_sketch(XY, 0, (0.0, 0.0), (1.0, 1.0))
    }
}

/// A closed outline on XY, corner ids from `id_base` and line ids from `id_base + 10`.
fn outline(id_base: u128, corners: &[(f64, f64)]) -> Sketch {
    let ids = || (id_base..).take(corners.len());
    let corner = |(i, (x, y)): (u128, &(f64, f64))| {
        let pos = Point2D::new(*x, *y);
        (id(i), SketchPoint { pos, fixed: false })
    };
    let line = |(i, end): (u128, u128)| {
        let (start, end) = (id(i), id(end));
        (id(i + 10), SketchEntity::Line { start, end })
    };
    let ends = ids().skip(1).chain(std::iter::once(id_base));
    Sketch {
        points: ids().zip(corners).map(corner).collect(),
        entities: ids().zip(ends).map(line).collect(),
        ..rect_sketch(XY, id_base, (0.0, 0.0), (1.0, 1.0))
    }
}

fn rectangle(half_x: f64, half_y: f64) -> Vec<(f64, f64)> {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y): (f64, f64)| (x * half_x, y * half_y))
        .to_vec()
}

/// A U open toward +Y, `scale` times 20 x 20.
fn u_shape(scale: f64) -> Vec<(f64, f64)> {
    [
        (-10.0, -10.0),
        (10.0, -10.0),
        (10.0, 10.0),
        (6.0, 10.0),
        (6.0, -6.0),
        (-6.0, -6.0),
        (-6.0, 10.0),
        (-10.0, 10.0),
    ]
    .map(|(x, y): (f64, f64)| (x * scale, y * scale))
    .to_vec()
}

fn sketches() -> PersistentData {
    outlined(&rectangle(10.0, 10.0), &rectangle(5.0, 5.0))
}

/// The sketches with other outlines for the base and the middle.
fn outlined(base: &[(f64, f64)], middle: &[(f64, f64)]) -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BASE,
        ModelingOperation::Sketch(outline(1000, base)),
    );
    let above = Sketch {
        plane: XY.with_offset(15.0),
        ..outline(3000, middle)
    };
    add(&mut pd, MIDDLE, ModelingOperation::Sketch(above));
    for (sketch, z) in [(TIP, 30.0), (FOOT, -10.0)] {
        let sketch_step = ModelingOperation::Sketch(point_sketch(sketch, z, (0.0, 0.0)));
        add(&mut pd, sketch, sketch_step);
    }
    pd
}

fn loft(sections: &[u128]) -> Loft {
    Loft {
        sections: sections.iter().map(|s| id(*s)).collect(),
        points: sections
            .iter()
            .filter(|s| [TIP, FOOT].contains(s))
            .map(|s| point(*s))
            .collect(),
        ..Loft::default()
    }
}

fn lofted(sections: &[u128]) -> PersistentData {
    let mut pd = sketches();
    add(&mut pd, LOFT, ModelingOperation::Loft(loft(sections)));
    pd
}

fn change(pd: &mut PersistentData, step: u128, change: ModelingChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(step),
        change,
    });
}

fn set(pd: &mut PersistentData, target: &Loft) {
    let step = pd.steps().iter().find(|s| s.id == id(LOFT)).unwrap();
    let ModelingOperation::Loft(current) = step.operation.clone() else {
        panic!("the step is the loft");
    };
    for c in current.changes_to(target) {
        change(pd, LOFT, ModelingChange::Loft(c));
    }
}

fn move_point(pd: &mut PersistentData, sketch: u128, point: u128, to: (f64, f64)) {
    let moved = SketchChange::MovePoint {
        id: id(point),
        pos: Point2D::new(to.0, to.1),
    };
    change(pd, sketch, ModelingChange::Sketch(moved));
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn volume(pd: &PersistentData) -> f64 {
    build(pd).shape.volume()
}

fn error(pd: &PersistentData) -> WalkError {
    let mut errors = pd.build().errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    errors.remove(0).error
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-4 * b.abs()
}

fn subshapes(shape: &Shape) -> Vec<Shape> {
    let faces = shape.faces().map(|f| Shape::from_face(&f));
    let edges = shape.edges().map(|e| Shape::from_edge(&e));
    let corners = shape.vertices().map(|v| Shape::from_vertex(&v));
    faces.chain(edges).chain(corners).collect()
}

/// The names of every face, edge and corner, sorted.
fn names(built: &BuiltModel) -> Vec<TopoName> {
    let mut names: Vec<TopoName> = subshapes(&built.shape)
        .iter()
        .map(|sub| built.names.name_of(sub).expect("it has a name").clone())
        .collect();
    names.sort();
    names
}

fn face_names(built: &BuiltModel) -> Vec<TopoName> {
    let mut names = names(built);
    names.retain(|n| n.kind == SubshapeKind::Face);
    names
}

fn sides(built: &BuiltModel) -> usize {
    let side = |n: &&TopoName| matches!(n.tag, NameTag::LoftSide { section: 0, .. });
    names(built).iter().filter(side).count()
}

fn caps(built: &BuiltModel) -> Vec<CapSide> {
    let cap = |n: TopoName| match n.tag {
        NameTag::ExtrudeCap { side, .. } => Some(side),
        _ => None,
    };
    names(built).into_iter().filter_map(cap).collect()
}

fn tip_name(side: CapSide) -> TopoName {
    TopoName {
        step: id(LOFT),
        kind: SubshapeKind::Vertex,
        tag: NameTag::LoftTip { side },
        parents: vec![],
    }
}

fn tip_at(built: &BuiltModel, side: CapSide) -> [f64; 3] {
    let found = built.names.resolve(&tip_name(side));
    let [tip] = found else {
        panic!("{} tips", found.len());
    };
    let (x, y, z) = tip
        .shape
        .as_vertex()
        .expect("the tip is a corner")
        .get_coordinates();
    [x, y, z]
}

/// The side edge over the base corner at (`x`, `y`).
fn side_edge(built: &BuiltModel, corner: (f64, f64)) -> TopoRef {
    let edge = built
        .shape
        .edges()
        .find(|e| {
            let Some((a, b)) = e.endpoints() else {
                return false;
            };
            let ends = [a.get_coordinates(), b.get_coordinates()];
            let at = |p: &(f64, f64, f64)| {
                (p.0 - corner.0).abs() < 1e-6 && (p.1 - corner.1).abs() < 1e-6 && p.2.abs() < 1e-6
            };
            ends.iter().any(at) && ends.iter().any(|p| p.2 > 1.0)
        })
        .expect("the loft has a side edge there");
    let sub = Shape::from_edge(&edge);
    TopoRef {
        name: built.names.name_of(&sub).expect("it has a name").clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&sub),
        adjacency: vec![],
    }
}

fn add_fillet(pd: &mut PersistentData, targets: Vec<TopoRef>) {
    let fillet = Fillet {
        radius: 1.0,
        target: FilletTarget::Edges(targets),
        more_sets: vec![],
        end: None,
    };
    add(pd, FILLET, ModelingOperation::Fillet(fillet));
}

fn rounded(built: &BuiltModel) -> usize {
    let rounded = |n: &&TopoName| n.tag == NameTag::FilletFace;
    names(built).iter().filter(rounded).count()
}

#[test]
fn a_loft_ends_or_starts_at_a_point() {
    for (sections, cap, tip) in [
        ([BASE, TIP], CapSide::Start, CapSide::End),
        ([TIP, BASE], CapSide::End, CapSide::Start),
    ] {
        let pd = lofted(&sections);
        assert!(close(volume(&pd), 4000.0), "{}", volume(&pd));
        let built = build(&pd);
        assert_eq!(built.shape.faces().count(), 5);
        assert_eq!(sides(&built), 4);
        assert_eq!(caps(&built), [cap]);
        let at = tip_at(&built, tip);
        assert!((at[2] - 30.0).abs() < 1e-9, "{at:?}");
    }
}

#[test]
fn a_loft_from_a_circle_to_a_point_is_an_exact_cone() {
    let cone = PI * 10.0 * 10.0 * 30.0 / 3.0;
    // Leaning over keeps the volume, and so does a section on the way.
    for (sections, tip) in [
        (vec![BASE, TIP], (0.0, 0.0)),
        (vec![TIP, BASE], (0.0, 0.0)),
        (vec![BASE, TIP], (12.0, -7.0)),
        (vec![BASE, MIDDLE, TIP], (0.0, 0.0)),
    ] {
        let mut pd = PersistentData::default();
        for (sketch, drawn) in [
            (BASE, circle_of(1000, 10.0)),
            (
                MIDDLE,
                Sketch {
                    plane: XY.with_offset(15.0),
                    ..circle_of(3000, 5.0)
                },
            ),
            (TIP, point_sketch(TIP, 30.0, tip)),
        ] {
            add(&mut pd, sketch, ModelingOperation::Sketch(drawn));
        }
        add(&mut pd, LOFT, ModelingOperation::Loft(loft(&sections)));
        let volume = volume(&pd);
        assert!(
            (volume - cone).abs() < 1e-7 * cone,
            "{sections:?} {tip:?}: {volume} for {cone}"
        );
    }
}

#[test]
fn a_loft_runs_from_point_to_point_through_a_region() {
    let built = build(&lofted(&[FOOT, BASE, TIP]));
    assert_eq!(built.shape.faces().count(), 4);
    assert_eq!(sides(&built), 4);
    assert!(caps(&built).is_empty());
    assert!((tip_at(&built, CapSide::Start)[2] + 10.0).abs() < 1e-9);
    assert!((tip_at(&built, CapSide::End)[2] - 30.0).abs() < 1e-9);
}

#[test]
fn a_point_added_at_either_end_keeps_the_names_of_the_sides() {
    let side_names = |sections: &[u128]| side_names(&build(&lofted(sections)));
    let without = side_names(&[BASE, MIDDLE]);
    assert_eq!(without.len(), 4);
    assert_eq!(side_names(&[BASE, MIDDLE, TIP]), without);
    assert_eq!(side_names(&[FOOT, BASE, MIDDLE]), without);
    assert_eq!(side_names(&[FOOT, BASE, MIDDLE, TIP]), without);
}

#[test]
fn a_loft_to_a_point_adds_cuts_and_makes_a_new_body() {
    let mut pd = sketches();
    let block = rect_sketch(XY, 6000, (-15.0, -15.0), (15.0, 15.0));
    add(&mut pd, BLOCK, ModelingOperation::Sketch(block));
    let extrude = Extrude {
        sketch_id: id(BLOCK),
        extent: ExtrudeExtent::Blind { depth: 15.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    add(&mut pd, BLOCK + 1, ModelingOperation::Extrude(extrude));
    add(&mut pd, LOFT, ModelingOperation::Loft(loft(&[BASE, TIP])));
    // The upper half of the 4000 pyramid stands over the block.
    let (block, over) = (30.0 * 30.0 * 15.0, 4000.0 / 8.0);
    for (mode, volume, bodies) in [
        (ExtrudeMode::Add, block + over, 1),
        (ExtrudeMode::Subtract, block - (4000.0 - over), 1),
        (ExtrudeMode::NewBody, block + 4000.0, 2),
    ] {
        change(
            &mut pd,
            LOFT,
            ModelingChange::Loft(LoftChange::SetMode(mode)),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{mode:?}: {:?}", built.errors);
        assert!(
            close(built.shape.volume(), volume),
            "{mode:?}: {} for {volume}",
            built.shape.volume()
        );
        assert_eq!(built.bodies.len(), bodies, "{mode:?}");
    }
}

fn side_names(built: &BuiltModel) -> Vec<TopoName> {
    let mut names = names(built);
    names.retain(|n| matches!(n.tag, NameTag::LoftSide { .. }));
    names
}

#[test]
fn a_point_leaves_the_regions_joined_corner_to_corner() {
    for (what, base, middle, rounded_corner) in [
        (
            "rectangle to square",
            rectangle(20.0, 12.5),
            rectangle(5.0, 5.0),
            2,
        ),
        ("U to U", u_shape(1.0), u_shape(0.6), 1),
    ] {
        let mut pd = outlined(&base, &middle);
        add(
            &mut pd,
            LOFT,
            ModelingOperation::Loft(loft(&[BASE, MIDDLE])),
        );
        let without = build(&pd);
        assert_eq!(side_names(&without).len(), base.len(), "{what}");
        let edge = side_edge(&without, base[rounded_corner]);
        add_fillet(&mut pd, vec![edge]);
        assert_eq!(rounded(&build(&pd)), 1);
        for sections in [
            &[BASE, MIDDLE, TIP][..],
            &[FOOT, BASE, MIDDLE],
            &[FOOT, BASE, MIDDLE, TIP],
        ] {
            let mut alone = outlined(&base, &middle);
            add(&mut alone, LOFT, ModelingOperation::Loft(loft(sections)));
            let pointed = build(&alone);
            assert_eq!(
                side_names(&pointed),
                side_names(&without),
                "{what} {sections:?}"
            );

            set(&mut pd, &loft(sections));
            let fillet = build(&pd);
            // The kernel may round the last bit at a tip with a face of its own.
            assert!(rounded(&fillet) >= 1, "{what} {sections:?}");
            assert!(fillet.shape.volume() < pointed.shape.volume());
        }
    }
}

/// The outline of a region, its corner ids from `id_base` and its line ids from `id_base + 10`.
type Outline = fn(u128) -> Sketch;

fn wide(id_base: u128) -> Sketch {
    outline(id_base, &rectangle(20.0, 12.5))
}

fn small(id_base: u128) -> Sketch {
    outline(id_base, &rectangle(5.0, 4.0))
}

/// The corners of a hexagon with one at (8, 0).
fn hexagon_corners() -> Vec<(f64, f64)> {
    let (half, high) = (4.0, 6.928_203_230_275_509);
    vec![
        (8.0, 0.0),
        (half, high),
        (-half, high),
        (-8.0, 0.0),
        (-half, -high),
        (half, -high),
    ]
}

fn hexagon(id_base: u128) -> Sketch {
    outline(id_base, &hexagon_corners())
}

/// Corners at `corners`, ids from `id_base`, with `entities` on them, ids from `id_base + 10`.
fn curved(id_base: u128, corners: &[(f64, f64)], entities: Vec<SketchEntity>) -> Sketch {
    let ids = id_base + 10..;
    Sketch {
        entities: ids.map(id).zip(entities).collect(),
        ..outline(id_base, corners)
    }
}

fn circle(id_base: u128) -> Sketch {
    circle_of(id_base, 6.0)
}

fn circle_of(id_base: u128, radius: f64) -> Sketch {
    let center = id(id_base);
    curved(
        id_base,
        &[(0.0, 0.0)],
        vec![SketchEntity::Circle { center, radius }],
    )
}

/// Half a disc of `radius` on the side of +X, a line and an arc, neither with its middle on the axis.
fn half_disc(id_base: u128, radius: f64) -> Sketch {
    let (center, start, end) = (id(id_base), id(id_base + 1), id(id_base + 2));
    let line = SketchEntity::Line {
        start: end,
        end: start,
    };
    let arc = SketchEntity::Arc { center, start, end };
    let corners = [(-4.0, 0.0), (-4.0, -radius), (-4.0, radius)];
    curved(id_base, &corners, vec![line, arc])
}

/// A loft through `sections` of these outlines on XY and 15 above, and the points.
fn lofted_through(base: Outline, middle: Outline, sections: &[u128]) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, BASE, ModelingOperation::Sketch(base(1000)));
    let above = Sketch {
        plane: XY.with_offset(15.0),
        ..middle(3000)
    };
    add(&mut pd, MIDDLE, ModelingOperation::Sketch(above));
    for (sketch, z) in [(TIP, 30.0), (FOOT, -10.0)] {
        let point = ModelingOperation::Sketch(point_sketch(sketch, z, (0.0, 0.0)));
        add(&mut pd, sketch, point);
    }
    add(&mut pd, LOFT, ModelingOperation::Loft(loft(sections)));
    pd
}

/// The name of every side face with the direction it faces from the Z axis, in degrees.
fn sides_around(built: &BuiltModel) -> Vec<(TopoName, f64)> {
    let mut sides: Vec<(TopoName, f64)> = built
        .shape
        .faces()
        .filter_map(|face| {
            let name = built.names.name_of(&Shape::from_face(&face))?.clone();
            let (at, _) = face.centroid_and_area()?;
            let cap = matches!(name.tag, NameTag::ExtrudeCap { .. });
            (!cap).then(|| (name, sketch_solver::math::atan2(at[1], at[0]).to_degrees()))
        })
        .collect();
    sides.sort_by(|a, b| a.0.cmp(&b.0));
    sides
}

/// The names of the edges between two sides, sorted.
fn edges_between_sides(built: &BuiltModel) -> Vec<TopoName> {
    let sides: Vec<TopoName> = sides_around(built).into_iter().map(|(n, _)| n).collect();
    let mut names = names(built);
    names.retain(|n| n.kind == SubshapeKind::Edge && n.parents.iter().all(|p| sides.contains(p)));
    names
}

const POINTED: [&[u128]; 3] = [
    &[BASE, MIDDLE, TIP],
    &[FOOT, BASE, MIDDLE],
    &[FOOT, BASE, MIDDLE, TIP],
];

#[test]
fn a_point_keeps_the_names_of_the_sides_whatever_the_regions_are() {
    let half = |id_base| half_disc(id_base, 10.0);
    let smaller = |id_base| half_disc(id_base, 6.0);
    let cases: [(&str, Outline, Outline, usize); 7] = [
        ("rectangle and hexagon", wide, hexagon, 10),
        ("hexagon and rectangle", hexagon, wide, 10),
        ("rectangle and circle", wide, circle, 5),
        ("circle and rectangle", circle, small, 5),
        ("two circles", circle, circle, 1),
        ("two half discs", half, smaller, 2),
        ("half disc and rectangle", half, small, 6),
    ];
    for (what, base, middle, count) in cases {
        let blunt = build(&lofted_through(base, middle, &[BASE, MIDDLE]));
        let edges = edges_between_sides(&blunt);
        assert_eq!(edges.len(), count, "{what}");
        let without = sides_around(&blunt);
        assert_eq!(without.len(), count, "{what}");
        assert!(without.windows(2).all(|w| w[0].0 != w[1].0), "{what}");
        for sections in POINTED {
            let built = build(&lofted_through(base, middle, sections));
            assert_eq!(edges_between_sides(&built), edges, "{what} {sections:?}");
            let pointed = sides_around(&built);
            assert_eq!(pointed.len(), count, "{what} {sections:?}");
            for ((name, around), (pointed, turned)) in without.iter().zip(&pointed) {
                assert_eq!(name, pointed, "{what} {sections:?}");
                let off = (around - turned + 540.0).rem_euclid(360.0) - 180.0;
                // One side all around has its middle on the axis.
                assert!(
                    count == 1 || off.abs() < 15.0,
                    "{what} {sections:?}: {name:?} moved by {off}"
                );
            }
        }
    }
}

#[test]
fn a_region_added_under_the_point_keeps_the_names_of_two_edges() {
    let half = |id_base| half_disc(id_base, 10.0);
    let smaller = |id_base| half_disc(id_base, 6.0);
    let names = |sections: &[u128]| -> Vec<TopoName> {
        let sides = sides_around(&build(&lofted_through(half, smaller, sections)));
        sides.into_iter().map(|(name, _)| name).collect()
    };
    let one = names(&[BASE, TIP]);
    assert_eq!(one.len(), 2);
    assert_eq!(one, names(&[BASE, MIDDLE, TIP]));
}

/// Where the edge `picked` finds in `built` ends at the bottom.
fn foot_of(built: &BuiltModel, picked: &TopoRef) -> Option<(f64, f64)> {
    let edge = built.names.resolve_single(picked)?.as_edge()?;
    let (a, b) = edge.endpoints()?;
    let ends = [a.get_coordinates(), b.get_coordinates()];
    ends.iter().find(|p| p.2.abs() < 1e-6).map(|p| (p.0, p.1))
}

/// Whether two points lie less than 1 mm apart.
fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    sketch_solver::math::hypot(a.0 - b.0, a.1 - b.1) < 1.0
}

#[test]
fn both_edges_between_two_sides_stay_picked_when_a_point_is_added() {
    let half = |id_base| half_disc(id_base, 10.0);
    let smaller = |id_base| half_disc(id_base, 6.0);
    let mut pd = lofted_through(half, smaller, &[BASE, MIDDLE]);
    let built = build(&pd);
    let corners = [(-4.0, 10.0), (-4.0, -10.0)];
    let picked = corners.map(|corner| side_edge(&built, corner));
    set(&mut pd, &loft(&[BASE, MIDDLE, TIP]));
    let built = build(&pd);
    for (corner, picked) in corners.into_iter().zip(picked) {
        assert!(
            foot_of(&built, &picked).is_some_and(|at| near(at, corner)),
            "{corner:?}"
        );
    }
}

/// The hexagon gets a corner in the middle of its side at the back, where it cuts the rectangle's long side once more.
#[test]
fn a_picked_edge_stays_when_a_region_gets_a_corner_beside_it() {
    let cut = 4.0 * 12.5 / hexagon_corners()[1].1;
    let corners = [
        (-cut, 12.5),
        (cut, 12.5),
        (-20.0, 12.5),
        (-20.0, -12.5),
        (20.0, -12.5),
    ];
    let edited = [&[BASE, MIDDLE][..], &[BASE, MIDDLE, TIP]].map(|sections| {
        let mut pd = lofted_through(wide, hexagon, sections);
        let built = build(&pd);
        let picked = corners.map(|corner| side_edge(&built, corner));
        let line = |start: u128, end: u128| SketchEntity::Line {
            start: id(start),
            end: id(end),
        };
        let corner = SketchPoint {
            pos: Point2D::new(0.0, 8.0),
            fixed: false,
        };
        for c in [
            SketchChange::AddPoint {
                id: id(3006),
                point: corner,
            },
            SketchChange::DeleteEntity { id: id(3011) },
            SketchChange::AddEntity {
                id: id(3016),
                entity: line(3001, 3006),
            },
            SketchChange::AddEntity {
                id: id(3017),
                entity: line(3006, 3002),
            },
        ] {
            change(&mut pd, MIDDLE, ModelingChange::Sketch(c));
        }
        let built = build(&pd);
        for (corner, picked) in corners.into_iter().zip(picked) {
            let at = foot_of(&built, &picked);
            assert!(
                at.is_some_and(|at| near(at, corner)),
                "{sections:?} {corner:?}: {at:?}"
            );
        }
        edges_between_sides(&built)
    });
    assert_eq!(edited[0], edited[1]);
}

/// The sketches with a line up from (0, `from`) to (0, `to`) on XZ, and a loft along it.
fn along_a_line(sections: &[u128], from: f64, to: f64) -> PersistentData {
    along_lines(sections, &[from, to])
}

/// The sketches with lines up the Z axis on XZ that meet at `heights`, and a loft along them.
fn along_lines(sections: &[u128], heights: &[f64]) -> PersistentData {
    let mut pd = sketches();
    let ends: Vec<(f64, f64)> = heights.iter().map(|z| (0.0, *z)).collect();
    let mut lines = outline(5000, &ends);
    lines.plane = SketchPlane::World(Plane::XZ);
    let curves: Vec<Uuid> = (5010..).map(id).take(heights.len() - 1).collect();
    lines.entities.retain(|(line, _)| curves.contains(line));
    add(&mut pd, SPINE, ModelingOperation::Sketch(lines));
    let loft = Loft {
        centerline: CurveChain {
            sketch: id(SPINE),
            curves,
        },
        ..loft(sections)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

#[test]
fn a_centerline_that_goes_on_past_the_point_is_refused() {
    assert!(close(
        volume(&along_a_line(&[BASE, TIP], 0.0, 30.0)),
        4000.0
    ));
    for sections in [[BASE, TIP], [TIP, BASE]] {
        for end in [50.0, 31.0, 30.01, 30.000_002] {
            let error = error(&along_a_line(&sections, 0.0, end));
            assert_eq!(error, ProfileError::LoftPastPoint.into(), "{end}");
        }
    }
    let both = error(&along_a_line(&[FOOT, BASE, TIP], -20.0, 30.0));
    assert_eq!(both, ProfileError::LoftPastPoint.into());
}

/// The sketches 50 times as large, with the point `beside` the axis and the centerline ending `past` it.
fn large_along_a_line(sections: &[u128], beside: f64, past: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let base = outline(1000, &rectangle(500.0, 500.0));
    add(&mut pd, BASE, ModelingOperation::Sketch(base));
    let tip = point_sketch(TIP, 1500.0, (beside, 0.0));
    add(&mut pd, TIP, ModelingOperation::Sketch(tip));
    let mut line = outline(5000, &[(0.0, 0.0), (0.0, 1500.0 + past)]);
    line.plane = SketchPlane::World(Plane::XZ);
    line.entities.retain(|(line, _)| *line == id(5010));
    add(&mut pd, SPINE, ModelingOperation::Sketch(line));
    let loft = Loft {
        centerline: CurveChain {
            sketch: id(SPINE),
            curves: vec![id(5010)],
        },
        ..loft(sections)
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

#[test]
fn a_centerline_that_ends_a_rounding_error_from_the_point_ends_at_it() {
    // The kernel alone leaves a broken solid from 1e-7 on, or a sound one, by how it rounds.
    let near = [1e-9, 5e-8, 9e-8, 1.1e-7, 2e-7, 5e-7];
    for sections in [[BASE, TIP], [TIP, BASE]] {
        for past in near.into_iter().flat_map(|past| [past, -past]) {
            let volume = volume(&along_a_line(&sections, 0.0, 30.0 + past));
            assert!(close(volume, 4000.0), "{sections:?} {past}: {volume}");
            for beside in [0.0, 150.0] {
                let volume = self::volume(&large_along_a_line(&sections, beside, past));
                assert!(close(volume, 5e8), "{sections:?} {beside} {past}: {volume}");
            }
        }
        for beside in [0.0, 150.0] {
            let past = error(&large_along_a_line(&sections, beside, 2e-6));
            assert_eq!(past, ProfileError::LoftPastPoint.into(), "{beside}");
        }
    }
}

#[test]
fn a_centerline_whose_curves_meet_at_the_point_is_refused_past_it() {
    for sections in [[BASE, TIP], [TIP, BASE]] {
        let error = error(&along_lines(&sections, &[0.0, 30.0, 50.0]));
        assert_eq!(error, ProfileError::LoftPastPoint.into(), "{sections:?}");
        let volume = volume(&along_lines(&sections, &[0.0, 15.0, 30.0]));
        assert!(close(volume, 4000.0), "{sections:?}: {volume}");
    }
    let between = [FOOT, BASE, TIP];
    for heights in [
        &[-20.0, -10.0, 30.0][..],
        &[-10.0, 30.0, 40.0],
        &[-20.0, -10.0, 30.0, 40.0],
    ] {
        let error = error(&along_lines(&between, heights));
        assert_eq!(error, ProfileError::LoftPastPoint.into(), "{heights:?}");
    }
    assert_eq!(
        build(&along_lines(&between, &[-10.0, 0.0, 30.0]))
            .shape
            .faces()
            .count(),
        8
    );
}

#[test]
fn a_centerline_a_rounding_error_from_the_point_builds() {
    for off in [1e-7, -1e-7, 1e-8, -1e-5] {
        let built = build(&along_a_line(&[BASE, TIP], 0.0, 30.0 + off));
        assert_eq!(built.shape.faces().count(), 5);
        assert!((tip_at(&built, CapSide::End)[2] - 30.0).abs() < 1e-6);
    }
}

#[test]
fn a_point_beside_the_end_of_the_centerline_builds() {
    let mut pd = along_a_line(&[BASE, TIP], 0.0, 30.0);
    move_point(&mut pd, TIP, 2000, (6.0, -4.0));
    let built = build(&pd);
    assert_eq!(sides(&built), 4);
    let [x, y, z] = tip_at(&built, CapSide::End);
    assert!((x - 6.0).abs() < 1e-4 && (y + 4.0).abs() < 1e-4 && (z - 30.0).abs() < 1e-4);
}

#[test]
fn a_loft_from_point_to_point_follows_a_centerline() {
    let built = build(&along_a_line(&[FOOT, BASE, TIP], -10.0, 30.0));
    assert_eq!(built.shape.faces().count(), 4);
    assert_eq!(sides(&built), 4);
    assert!(caps(&built).is_empty());
    assert!((tip_at(&built, CapSide::Start)[2] + 10.0).abs() < 1e-4);
    assert!((tip_at(&built, CapSide::End)[2] - 30.0).abs() < 1e-4);
}

#[test]
fn a_point_with_two_regions_takes_no_centerline() {
    let error = error(&along_a_line(&[BASE, MIDDLE, TIP], 0.0, 30.0));
    assert_eq!(error, ProfileError::LoftPointRegions.into());
    assert!(error.to_string().contains("Leave out the centerline"));
}

#[test]
fn a_sketch_too_busy_for_regions_makes_no_section() {
    let mut sketch = point_sketch(TIP, 30.0, (-1.0, -1.0));
    let point = point(TIP).point;
    assert_eq!(sketch.section_point(0), Some(point));
    let mut next = 10_000;
    for i in 0..40 {
        let at = f64::from(i);
        for (a, b) in [((at, 0.0), (at, 40.0)), ((0.0, at), (40.0, at))] {
            for end in [a, b] {
                let pos = Point2D::new(end.0, end.1);
                sketch
                    .points
                    .push((id(next), SketchPoint { pos, fixed: false }));
                next += 1;
            }
            let line = SketchEntity::Line {
                start: id(next - 2),
                end: id(next - 1),
            };
            sketch.entities.push((id(next), line));
            next += 1;
        }
    }
    assert_eq!(sketch.section_point(0), None);
}

#[test]
fn a_loft_to_a_point_follows_a_centerline() {
    let mut pd = sketches();
    let mut spine = rect_sketch(SketchPlane::World(Plane::XZ), 5000, (0.0, 0.0), (1.0, 1.0));
    spine.points = [(0.0, 0.0), (0.0, 30.0), (-20.0, 15.0)]
        .into_iter()
        .zip(5000..)
        .map(|((x, y), i)| {
            let pos = Point2D::new(x, y);
            (id(i), SketchPoint { pos, fixed: false })
        })
        .collect();
    let arc = SketchEntity::Arc {
        center: id(5002),
        start: id(5000),
        end: id(5001),
    };
    spine.entities = std::iter::once((id(5010), arc)).collect();
    add(&mut pd, SPINE, ModelingOperation::Sketch(spine));
    for (sections, tip) in [([BASE, TIP], CapSide::End), ([TIP, BASE], CapSide::Start)] {
        let mut pd = pd.clone();
        let loft = Loft {
            centerline: CurveChain {
                sketch: id(SPINE),
                curves: vec![id(5010)],
            },
            ..loft(&sections)
        };
        add(&mut pd, LOFT, ModelingOperation::Loft(loft));
        let built = build(&pd);
        assert_eq!(sides(&built), 4);
        assert_eq!(caps(&built).len(), 1);
        assert!((tip_at(&built, tip)[2] - 30.0).abs() < 1e-9);
        let (min, max) = built.shape.bounding_box().unwrap();
        assert!(
            max[0] + min[0] > 0.1,
            "it leans along the arc: {min:?} {max:?}"
        );
    }
}

#[test]
fn a_point_between_sections_is_refused() {
    let error = error(&lofted(&[BASE, TIP, MIDDLE]));
    assert_eq!(error, ProfileError::LoftPointBetween.into());
    assert!(error.to_string().contains("first or the last section"));
}

#[test]
fn two_points_make_no_loft() {
    let error = error(&lofted(&[FOOT, TIP]));
    assert_eq!(error, ProfileError::LoftPointsOnly.into());
}

#[test]
fn a_point_in_the_plane_of_the_region_is_refused() {
    let mut pd = lofted(&[BASE, TIP]);
    let flat = SketchChange::SetPlane(XY);
    change(&mut pd, TIP, ModelingChange::Sketch(flat));
    assert!(matches!(error(&pd), WalkError::Profile(_)));
}

#[test]
fn a_point_in_the_plane_of_a_large_tilted_region_is_refused() {
    for (half, offset, at) in [
        (150.0, 412.7, (11.3, 200.1)),
        (500.0, 37.3, (0.0, 0.0)),
        (500.0, 412.7, (900.0, 1.7)),
    ] {
        let mut pd = PersistentData::default();
        let datum = DatumPlane {
            base: SketchPlane::World(Plane::XZ),
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::X)),
                angle: 0.7,
            },
            ..DatumPlane::default()
        };
        add(&mut pd, BLOCK, ModelingOperation::Datum(datum));
        let plane = |distance| SketchPlane::Datum(id(BLOCK)).with_offset(distance);
        let region = Sketch {
            plane: plane(offset),
            ..outline(1000, &rectangle(half, half))
        };
        add(&mut pd, BASE, ModelingOperation::Sketch(region));
        let tip = Sketch {
            plane: plane(offset),
            ..point_sketch(TIP, 0.0, at)
        };
        add(&mut pd, TIP, ModelingOperation::Sketch(tip));
        add(&mut pd, LOFT, ModelingOperation::Loft(loft(&[BASE, TIP])));
        let flat = error(&pd);
        assert_eq!(flat, ProfileError::NoVolume(ProfileFeature::Loft).into());

        let above = SketchChange::SetPlane(plane(offset + 0.01));
        change(&mut pd, TIP, ModelingChange::Sketch(above));
        let volume = volume(&pd);
        assert!(volume > 4.0 * half * half * 0.003, "{volume}");
    }
}

#[test]
fn a_deleted_point_asks_for_the_sections_again() {
    let mut pd = lofted(&[BASE, TIP]);
    let deleted = SketchChange::DeletePoint {
        id: point(TIP).point,
    };
    change(&mut pd, TIP, ModelingChange::Sketch(deleted));
    assert_eq!(error(&pd), ProfileError::MissingLoftPoint.into());
}

#[test]
fn a_sketch_without_a_region_makes_no_point_on_its_own() {
    let mut pd = lofted(&[BASE, TIP]);
    set(
        &mut pd,
        &Loft {
            points: Vec::new(),
            closed: false,
            follows_turns: false,
            ..loft(&[BASE, TIP])
        },
    );
    assert_eq!(
        error(&pd),
        ProfileError::NoRegions(ProfileFeature::Loft).into()
    );
}

#[test]
fn a_fillet_on_a_side_edge_survives_edits_of_the_point_and_the_profile() {
    for sections in [
        &[BASE, TIP][..],
        &[TIP, BASE],
        &[FOOT, BASE, TIP],
        &[BASE, MIDDLE, TIP],
    ] {
        let mut pd = lofted(sections);
        let built = build(&pd);
        let edge = if sections[0] == FOOT {
            // No corner of the base is left, so any edge from tip to tip will do.
            let sub = built
                .shape
                .edges()
                .map(|e| Shape::from_edge(&e))
                .find(|e| NameRegistry::fingerprint(e).size > 1.0)
                .unwrap();
            TopoRef {
                name: built.names.name_of(&sub).unwrap().clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            }
        } else {
            side_edge(&built, (10.0, 10.0))
        };
        add_fillet(&mut pd, vec![edge]);
        let first = build(&pd);
        assert_eq!(rounded(&first), 1, "{sections:?}");
        assert!(first.shape.volume() < built.shape.volume());

        move_point(&mut pd, TIP, 2000, (3.0, -2.0));
        let moved = build(&pd);
        assert_eq!(rounded(&moved), 1, "{sections:?}");
        assert_eq!(face_names(&moved), face_names(&first), "{sections:?}");

        // The base grows and its corner next to the rounded edge moves.
        move_point(&mut pd, BASE, 1002, (12.0, 11.0));
        move_point(&mut pd, BASE, 1003, (-9.0, 13.0));
        let grown = build(&pd);
        assert_eq!(face_names(&grown), face_names(&first), "{sections:?}");
    }
}

#[test]
fn a_fillet_on_a_side_edge_survives_a_corner_added_to_the_profile() {
    let mut pd = lofted(&[BASE, TIP]);
    let edge = side_edge(&build(&pd), (10.0, 10.0));
    add_fillet(&mut pd, vec![edge]);
    // The side opposite of the rounded edge, from (-10, 10) to (-10, -10), gets a corner in its middle.
    let corner = SketchPoint {
        pos: Point2D::new(-14.0, 0.0),
        fixed: false,
    };
    let line = |start: u128, end: u128| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    for c in [
        SketchChange::AddPoint {
            id: id(1004),
            point: corner,
        },
        SketchChange::DeleteEntity { id: id(1013) },
        SketchChange::AddEntity {
            id: id(1014),
            entity: line(1003, 1004),
        },
        SketchChange::AddEntity {
            id: id(1015),
            entity: line(1004, 1000),
        },
    ] {
        change(&mut pd, BASE, ModelingChange::Sketch(c));
    }
    let built = build(&pd);
    assert_eq!(rounded(&built), 1);
    assert_eq!(sides(&built), 5);
    let at = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| built.names.name_of(f).unwrap().tag == NameTag::FilletFace)
        .map(|f| NameRegistry::fingerprint(&f).centroid)
        .unwrap();
    assert!(at[0] > 0.0 && at[1] > 0.0, "it moved to {at:?}");
}

#[test]
fn the_tip_keeps_its_name_through_edits_and_a_corner_added_to_the_profile() {
    let mut pd = lofted(&[BASE, TIP]);
    move_point(&mut pd, TIP, 2000, (3.0, -2.0));
    let at = tip_at(&build(&pd), CapSide::End);
    assert!(
        (at[0] - 3.0).abs() < 1e-9 && (at[1] + 2.0).abs() < 1e-9,
        "{at:?}"
    );
}

#[test]
fn a_region_drawn_beside_the_point_later_leaves_the_loft() {
    let mut pd = lofted(&[BASE, TIP]);
    let before = volume(&pd);
    let other = rect_sketch(XY, 7000, (20.0, 20.0), (30.0, 30.0));
    for (id, point) in other.points.iter() {
        let c = SketchChange::AddPoint {
            id: *id,
            point: *point,
        };
        change(&mut pd, TIP, ModelingChange::Sketch(c));
    }
    for (id, entity) in other.entities.iter() {
        let c = SketchChange::AddEntity {
            id: *id,
            entity: entity.clone(),
        };
        change(&mut pd, TIP, ModelingChange::Sketch(c));
    }
    assert!(close(volume(&pd), before));
}

#[test]
fn a_loft_without_a_point_saves_as_before() {
    let saved = serde_json::to_value(loft(&[BASE, MIDDLE])).unwrap();
    assert!(saved.get("points").is_none(), "{saved}");
    let read: Loft = serde_json::from_value(saved).unwrap();
    assert_eq!(read, loft(&[BASE, MIDDLE]));
}

#[test]
fn only_a_lone_point_without_regions_is_a_section() {
    let mut sketch = point_sketch(TIP, 0.0, (1.0, 2.0));
    assert_eq!(sketch.section_point(0), Some(point(TIP).point));
    assert_eq!(sketch.section_point(1), None);
    let second = SketchPoint {
        pos: Point2D::new(4.0, 5.0),
        fixed: false,
    };
    sketch.apply_change(SketchChange::AddPoint {
        id: id(9),
        point: second,
    });
    assert_eq!(sketch.section_point(0), None);
}

#[test]
fn all_side_edges_round_up_to_the_tip() {
    let mut pd = lofted(&[BASE, TIP]);
    move_point(&mut pd, TIP, 2000, (3.0, -2.0));
    let built = build(&pd);
    let corners = [(10.0, 10.0), (-10.0, 10.0), (-10.0, -10.0), (10.0, -10.0)];
    let edges = corners.map(|corner| side_edge(&built, corner));
    add_fillet(&mut pd, edges.to_vec());
    let round = build(&pd);
    let of = |edges: usize| {
        let from = |n: &&TopoName| n.tag == NameTag::FilletFace && n.parents.len() == edges;
        names(&round).iter().filter(from).count()
    };
    assert_eq!(of(1), 4, "one along each edge");
    assert_eq!(of(4), 1, "the corner over the tip");
    assert!(round.shape.volume() < built.shape.volume() - 20.0);
}
