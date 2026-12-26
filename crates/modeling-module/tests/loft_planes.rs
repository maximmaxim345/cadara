//! The flat sides of a loft, on planes since `Loft::makes_planes` and splines in one saved before it.

use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::{Loft, LoftChange, LoftPoint};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchPlane, SketchPoint};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::{Shape, SurfaceType};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const LOFT: u128 = 10;
const FILLET: u128 = 11;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// A loft through rectangles of `halves` 35 mm apart.
fn lofted(halves: &[(f64, f64)], makes_planes: bool) -> PersistentData {
    let mut pd = PersistentData::default();
    let mut sections = Vec::new();
    for (i, &(x, y)) in (0_u32..).zip(halves) {
        let plane = SketchPlane::World(Plane::XY).with_offset(35.0 * f64::from(i));
        let sketch = rect_sketch(plane, 1000 * (u128::from(i) + 1), (-x, -y), (x, y));
        add(
            &mut pd,
            u128::from(i) + 1,
            ModelingOperation::Sketch(sketch),
        );
        sections.push(id(u128::from(i) + 1));
    }
    let loft = Loft {
        sections,
        makes_planes,
        ..Loft::new()
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd
}

/// The loft of 80 x 50 to 60 x 36 mm.
fn slanted(makes_planes: bool) -> PersistentData {
    lofted(&[(40.0, 25.0), (30.0, 18.0)], makes_planes)
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid());
    built
}

fn planes(built: &BuiltModel) -> usize {
    let faces = built.shape.faces();
    faces
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .count()
}

/// Every face, edge and corner with its name and where it lies, in hundredths of a millimeter.
fn named(built: &BuiltModel) -> Vec<(TopoName, [i64; 3])> {
    let faces = built.shape.faces().map(|face| Shape::from_face(&face));
    let edges = built.shape.edges().map(|edge| Shape::from_edge(&edge));
    let corners = built.shape.vertices().map(|v| Shape::from_vertex(&v));
    let mut named: Vec<_> = faces
        .chain(edges)
        .chain(corners)
        .map(|sub| {
            let name = built.names.name_of(&sub).expect("everything has a name");
            let at = NameRegistry::fingerprint(&sub).centroid;
            (name.clone(), at.map(|c| (c * 100.0).round() as i64))
        })
        .collect();
    named.sort();
    named.dedup();
    named
}

/// `pd` with the slanted edge at +X -Y rounded by 5 mm.
fn rounded(mut pd: PersistentData) -> PersistentData {
    let built = build(&pd);
    let edge = built
        .shape
        .edges()
        .find(|edge| {
            let at = edge.centroid().unwrap();
            (at.z() - 17.5).abs() < 1e-3 && at.x() > 0.0 && at.y() < 0.0
        })
        .expect("the loft has the edge");
    let edge = built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("the edge has a name");
    let fillet = Fillet {
        radius: 5.0,
        target: FilletTarget::Edges(vec![edge]),
        end: None,
        more_sets: Vec::new(),
    };
    add(&mut pd, FILLET, ModelingOperation::Fillet(fillet));
    pd
}

#[test]
fn a_new_loft_has_planes_under_the_names_of_an_older_one() {
    for halves in [
        [(40.0, 25.0), (30.0, 18.0)].as_slice(),
        &[(40.0, 25.0), (35.0, 21.5), (30.0, 18.0)],
    ] {
        let (new, old) = (build(&lofted(halves, true)), build(&lofted(halves, false)));
        assert_eq!((planes(&new), planes(&old)), (6, 2));
        assert_eq!(named(&new), named(&old));
        assert!((new.shape.volume() - old.shape.volume()).abs() < 1e-6);
    }
}

#[test]
fn only_the_flat_sides_become_planes() {
    let halves = [(40.0, 25.0), (20.0, 25.0), (40.0, 25.0)];
    let (new, old) = (
        build(&lofted(&halves, true)),
        build(&lofted(&halves, false)),
    );
    assert_eq!((planes(&new), planes(&old)), (4, 2));
    assert_eq!(named(&new), named(&old));
}

/// `named` of the loft with planes and of the one with splines, without what both share.
fn apart(new: &BuiltModel, old: &BuiltModel) -> [Vec<TopoName>; 2] {
    let (new, old) = (named(new), named(old));
    let only = |these: &[(TopoName, [i64; 3])], those: &[(TopoName, [i64; 3])]| {
        let only = these.iter().filter(|sub| !those.contains(sub));
        only.map(|(name, _)| name.clone()).collect()
    };
    [only(&new, &old), only(&old, &new)]
}

#[test]
fn a_pyramid_on_planes_only_loses_the_edges_without_length_at_its_tip() {
    let pyramid = |makes_planes| {
        let mut pd = PersistentData::default();
        let xy = SketchPlane::World(Plane::XY);
        // The kernel makes planes itself where the point follows the only region.
        for (step, half) in [(1, (20.0, 16.0)), (2, (10.0, 8.0))] {
            let plane = xy.with_offset(15.0 * (step - 1) as f64);
            let sketch = rect_sketch(plane, 1000 * step, (-half.0, -half.1), half);
            add(&mut pd, step, ModelingOperation::Sketch(sketch));
        }
        let tip = SketchPoint {
            pos: Point2D::new(0.0, 0.0),
            fixed: false,
        };
        let above = Sketch {
            points: std::iter::once((id(3000), tip)).collect(),
            entities: std::iter::empty().collect(),
            ..rect_sketch(xy.with_offset(30.0), 0, (0.0, 0.0), (1.0, 1.0))
        };
        add(&mut pd, 3, ModelingOperation::Sketch(above));
        let loft = Loft {
            sections: (1..=3).map(id).collect(),
            points: vec![LoftPoint {
                sketch: id(3),
                point: id(3000),
            }],
            makes_planes,
            ..Loft::new()
        };
        add(&mut pd, LOFT, ModelingOperation::Loft(loft));
        build(&pd)
    };
    let (new, old) = (pyramid(true), pyramid(false));
    assert_eq!((planes(&new), planes(&old)), (5, 1));
    let [added, gone] = apart(&new, &old);
    assert_eq!(added, []);
    let at_the_tip = |name: &TopoName| {
        let tip = NameTag::LoftTip { side: CapSide::End };
        name.kind == SubshapeKind::Edge && name.parents.iter().any(|parent| parent.tag == tip)
    };
    assert_eq!(gone.len(), 4);
    assert!(gone.iter().all(at_the_tip), "{gone:?}");
}

#[test]
fn a_closed_ring_on_planes_only_loses_the_seams_of_its_flat_sides() {
    let ring = |makes_planes| {
        let mut pd = PersistentData::default();
        let sides = [
            (Plane::XZ, 16.0),
            (Plane::YZ, 16.0),
            (Plane::XZ, -24.0),
            (Plane::YZ, -24.0),
        ];
        for (step, (plane, from)) in (1..).zip(sides) {
            let (low, high) = ((from, -4.0), (from + 8.0, 4.0));
            let sketch = rect_sketch(SketchPlane::World(plane), 1000 * step, low, high);
            add(&mut pd, step, ModelingOperation::Sketch(sketch));
        }
        let loft = Loft {
            sections: (1..=4).map(id).collect(),
            closed: true,
            makes_planes,
            ..Loft::new()
        };
        add(&mut pd, LOFT, ModelingOperation::Loft(loft));
        build(&pd)
    };
    let (new, old) = (ring(true), ring(false));
    assert_eq!((planes(&new), planes(&old)), (2, 0));
    let [added, gone] = apart(&new, &old);
    let of_kind = |names: &[TopoName], kind| names.iter().filter(|name| name.kind == kind).count();
    // The four corners of the two seams are named by the edges left there.
    assert_eq!(of_kind(&added, SubshapeKind::Vertex), added.len());
    assert_eq!(of_kind(&gone, SubshapeKind::Vertex), added.len());
    assert_eq!(of_kind(&gone, SubshapeKind::Edge), 2);
    assert_eq!(of_kind(&gone, SubshapeKind::Face), 0);
}

#[test]
fn a_rounded_edge_between_flat_sides_is_a_cylinder_and_hollows() {
    let mut pd = rounded(slanted(true));
    let built = build(&pd);
    let radius = |built: &BuiltModel| {
        let mut faces = built.shape.faces();
        faces.find_map(|face| face.cylinder_radius())
    };
    let round = radius(&built).expect("the fillet is a cylinder, on which the kernel's shell ends");
    assert!((round - 5.0).abs() < 1e-9, "{round}");
    assert_eq!(radius(&build(&rounded(slanted(false)))), None);

    let foot = built
        .shape
        .faces()
        .find(|face| face.centroid().unwrap().z().abs() < 1e-6)
        .expect("the loft stands on a face");
    let foot = built
        .names
        .reference(&Shape::from_face(&foot), &built.shape)
        .expect("the foot has a name");
    let shell = Shell {
        faces: vec![foot],
        thickness: -2.5,
    };
    add(&mut pd, FILLET + 1, ModelingOperation::Shell(shell));
    let hollow = build(&pd).shape;
    assert_eq!(hollow.crosses_itself(), Some(false));
    assert!((hollow.volume() - 23_614.46).abs() < 0.1);
}

#[test]
fn a_loft_beside_a_body_merges_flat_sides_with_it() {
    // A second loft of the same outline on top of the first, whose sides go straight on.
    let mut pd = lofted(&[(40.0, 25.0), (35.0, 21.5), (30.0, 18.0)], true);
    let sections = |from: u128| vec![id(from), id(from + 1)];
    for (step, from) in [(LOFT, 1), (LOFT + 1, 2)] {
        let loft = Loft {
            sections: sections(from),
            mode: ExtrudeMode::Add,
            ..Loft::new()
        };
        if step == LOFT {
            pd.apply(ModelingTransaction::Edit {
                step_id: id(LOFT),
                change: ModelingChange::Loft(LoftChange::SetSections(sections(from))),
            });
        } else {
            add(&mut pd, step, ModelingOperation::Loft(loft));
        }
    }
    let built = build(&pd);
    assert_eq!((built.shape.faces().count(), planes(&built)), (6, 6));
}

#[test]
fn a_loft_without_the_mark_saves_as_before() {
    let saved = |loft: &Loft| serde_json::to_value(loft).expect("the loft serializes");
    assert!(saved(&Loft::default()).get("makes_planes").is_none());
    let new = Loft::new();
    assert_eq!(saved(&new)["makes_planes"], true);
    let read: Loft = serde_json::from_value(saved(&new)).expect("the loft reads");
    assert_eq!(read, new);
}
