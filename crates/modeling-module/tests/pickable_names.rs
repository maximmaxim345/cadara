use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{PlaneError, SketchError};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::TAU;
use uuid::Uuid;

mod common;
use common::{add, cube, rect_sketch};

/// Every face, edge and vertex of the built model has a name.
fn assert_all_named(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let subshapes = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .chain(built.shape.vertices().map(|v| Shape::from_vertex(&v)));
    for sub in subshapes {
        assert!(
            built.names.name_of(&sub).is_some(),
            "unnamed subshape at {:?}",
            NameRegistry::fingerprint(&sub).centroid
        );
    }
}

/// The vertical edge of `cube(_, _, 1)` where lines `a` and `b` of its sketch meet.
fn spine(a: u128, b: u128) -> TopoName {
    let key = |entity| CurveFragmentKey {
        entity: Uuid::from_u128(entity),
        start: FragmentStart::Own,
    };
    TopoName {
        step: Uuid::from_u128(2),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [key(a), key(b)],
        },
        parents: vec![],
    }
}

fn reference(built: &BuiltModel, name: TopoName) -> TopoRef {
    TopoRef {
        fingerprint: built.names.resolve(&name)[0].fingerprint,
        name,
        selector: RefSelector::Single,
        adjacency: vec![],
    }
}

fn unit_cube() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    pd
}

/// A unit cube with its vertical edge at (1, 0) filleted.
fn filleted_cube() -> PersistentData {
    let mut pd = unit_cube();
    let target = reference(&pd.build(), spine(110, 111));
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet::new(0.2, FilletTarget::Edges(vec![target]))),
    );
    pd
}

fn top_cap(built: &BuiltModel) -> TopoRef {
    let face = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            built.names.name_of(f).is_some_and(|n| {
                matches!(
                    n.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::End,
                        ..
                    }
                )
            })
        })
        .expect("the cube has a top cap");
    reference(built, built.names.name_of(&face).cloned().unwrap())
}

fn circle_sketch(center: (f64, f64), radius: f64, id_base: u128) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(
            Uuid::from_u128(id_base),
            SketchPoint {
                pos: Point2D::new(center.0, center.1),
                fixed: false,
            },
        )],
        entities: vec![(
            Uuid::from_u128(id_base + 10),
            SketchEntity::Circle {
                center: Uuid::from_u128(id_base),
                radius,
            },
        )],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
    }
}

/// A unit cube with a round through-all cut at (0.3, 0.5).
fn cube_with_through_cut() -> PersistentData {
    let mut pd = unit_cube();
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(circle_sketch((0.3, 0.5), 0.1, 300)),
    );
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// The through cut repeated twice more along X.
fn cube_with_patterned_cut() -> PersistentData {
    let mut pd = cube_with_through_cut();
    add(
        &mut pd,
        5,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(3), Uuid::from_u128(4)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 0.25,
        }),
    );
    pd
}

#[test]
fn fillet_keeps_the_names_of_untouched_edges() {
    let built = filleted_cube().build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let far = built.names.resolve(&spine(112, 113));
    assert_eq!(far.len(), 1, "the far spine edge keeps its extrude name");
    let c = far[0].fingerprint.centroid;
    assert!(c[0].abs() < 1e-9 && (c[1] - 1.0).abs() < 1e-9, "{c:?}");
}

#[test]
fn everything_named_after_fillet() {
    assert_all_named(&filleted_cube().build());
}

#[test]
fn everything_named_after_shell() {
    let mut pd = unit_cube();
    let top = top_cap(&pd.build());
    add(
        &mut pd,
        3,
        ModelingOperation::Shell(Shell {
            thickness: -0.1,
            faces: vec![top],
        }),
    );
    assert_all_named(&pd.build());
}

#[test]
fn everything_named_after_loft() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (-0.5, -0.5),
            (0.5, 0.5),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(1.0),
            200,
            (-0.25, -0.25),
            (0.25, 0.25),
        )),
    );
    add(
        &mut pd,
        3,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain::default(),
            points: Vec::new(),
            closed: false,
            follows_turns: false,
        }),
    );
    assert_all_named(&pd.build());
}

#[test]
fn a_loft_along_three_centerline_curves_names_every_side_face() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (-0.25, -0.25),
            (0.25, 0.25),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::YZ).with_offset(2.0),
            200,
            (-0.2, 1.8),
            (0.2, 2.2),
        )),
    );
    // Up world Z, a quarter arc over to +X, then along +X to the second section.
    let point = |id: u128, x: f64, z: f64| {
        (
            Uuid::from_u128(id),
            SketchPoint {
                pos: Point2D::new(x, z),
                fixed: false,
            },
        )
    };
    let line = |start: u128, end: u128| SketchEntity::Line {
        start: Uuid::from_u128(start),
        end: Uuid::from_u128(end),
    };
    let centerline = Sketch {
        points: [
            point(30, 0.0, 0.0),
            point(31, 0.0, 1.0),
            point(32, 1.0, 1.0),
            point(33, 1.0, 2.0),
            point(34, 2.0, 2.0),
        ]
        .into_iter()
        .collect(),
        entities: [
            (Uuid::from_u128(40), line(30, 31)),
            (
                Uuid::from_u128(41),
                SketchEntity::Arc {
                    center: Uuid::from_u128(32),
                    start: Uuid::from_u128(33),
                    end: Uuid::from_u128(31),
                },
            ),
            (Uuid::from_u128(42), line(33, 34)),
        ]
        .into_iter()
        .collect(),
        ..rect_sketch(SketchPlane::World(Plane::XZ), 300, (0.0, 0.0), (1.0, 1.0))
    };
    add(&mut pd, 3, ModelingOperation::Sketch(centerline));
    add(
        &mut pd,
        4,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain {
                sketch: Uuid::from_u128(3),
                curves: (40..43).map(Uuid::from_u128).collect(),
            },
            points: Vec::new(),
            closed: false,
            follows_turns: false,
        }),
    );
    let built = pd.build();
    assert_all_named(&built);
    let sides = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)))
        .filter(|n| {
            let shared = n
                .parents
                .first()
                .filter(|_| matches!(n.tag, NameTag::Twin { .. }));
            matches!(shared.unwrap_or(n).tag, NameTag::LoftSide { .. })
        })
        .count();
    assert_eq!(sides, 12);
}

#[test]
fn everything_named_after_through_all_cut() {
    assert_all_named(&cube_with_through_cut().build());
}

#[test]
fn everything_named_after_linear_pattern_of_a_cut() {
    assert_all_named(&cube_with_patterned_cut().build());
}

#[test]
fn everything_named_after_body_mirror() {
    let mut pd = unit_cube();
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY).with_offset(1.0),
            300,
            (0.5, 0.25),
            (1.0, 0.75),
        )),
    );
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::Blind { depth: 0.3 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    add(
        &mut pd,
        5,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Features(vec![Uuid::from_u128(3), Uuid::from_u128(4)]),
            plane: SketchPlane::World(Plane::YZ).with_offset(1.0),
        }),
    );
    assert_all_named(&pd.build());
}

/// A unit square extruded half a unit to each side of the XY plane.
fn symmetric_extrude() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (0.0, 0.0),
            (1.0, 1.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Symmetric { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

#[test]
fn two_sided_extrude_is_one_prism_with_extrude_names() {
    let built = symmetric_extrude().build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let tag = |sub: Shape| built.names.name_of(&sub).expect("named").tag.clone();
    let faces: Vec<NameTag> = built
        .shape
        .faces()
        .map(|f| tag(Shape::from_face(&f)))
        .collect();
    let edges: Vec<NameTag> = built
        .shape
        .edges()
        .map(|e| tag(Shape::from_edge(&e)))
        .collect();
    let count =
        |tags: &[NameTag], hit: fn(&NameTag) -> bool| tags.iter().filter(|t| hit(t)).count();
    assert_eq!(faces.len(), 6);
    assert_eq!(
        count(&faces, |t| matches!(t, NameTag::ExtrudeSide { .. })),
        4
    );
    assert_eq!(
        count(&faces, |t| matches!(t, NameTag::ExtrudeCap { .. })),
        2
    );
    assert_eq!(edges.len(), 12);
    assert_eq!(
        count(&edges, |t| matches!(t, NameTag::ExtrudeSpineEdge { .. })),
        4
    );
    assert_eq!(
        count(&edges, |t| matches!(t, NameTag::ExtrudeCapEdge { .. })),
        8
    );
}

#[test]
fn pattern_copy_edges_are_named_after_their_source() {
    let built = cube_with_patterned_cut().build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let copies: Vec<TopoName> = built
        .shape
        .edges()
        .filter_map(|e| built.names.name_of(&Shape::from_edge(&e)).cloned())
        .filter(|n| matches!(n.tag, NameTag::PatternInstance { .. }))
        .collect();
    assert_eq!(copies.len(), 6, "two rims and a seam per copy: {copies:?}");
    assert!(copies
        .iter()
        .all(|n| n.parents[0].kind == SubshapeKind::Edge));
}

#[test]
fn face_extrude_of_a_whole_face_merges_the_sides() {
    let mut pd = unit_cube();
    let top = top_cap(&pd.build());
    add(
        &mut pd,
        3,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![]),
            faces: vec![top],
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.shape.faces().count(), 6, "no seam around the sides");
    let side = TopoName {
        step: Uuid::from_u128(2),
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeSide {
            boundary: CurveFragmentKey {
                entity: Uuid::from_u128(110),
                start: FragmentStart::Own,
            },
        },
        parents: vec![],
    };
    let live = built.names.resolve(&side);
    assert_eq!(live.len(), 1);
    assert!(
        (live[0].fingerprint.size - 1.5).abs() < 1e-9,
        "the side spans both heights"
    );
}

#[test]
fn full_revolve_names_its_flat_rings_after_their_profile_edges() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (1.0, 0.0),
            (2.0, 1.0),
        )),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(1),
            axis: Some(Axis::world(WorldAxis::Y)),
            angle: TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let sides = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| matches!(n.tag, NameTag::ExtrudeSide { .. }))
        .count();
    assert_eq!(sides, 4, "both rings and both walls");
}

/// A closed polygon on XY, point ids from 100 and line ids from 110 (point `i` to `i + 1`).
fn polygon_sketch(corners: &[(f64, f64)]) -> Sketch {
    let n = corners.len() as u128;
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..n)
            .zip(corners)
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(100 + i),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..n)
            .map(|i| {
                (
                    Uuid::from_u128(110 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(100 + i),
                        end: Uuid::from_u128(100 + (i + 1) % n),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
    }
}

#[test]
fn fillet_boundary_edge_pick_stays_on_its_neighbor_after_reordering() {
    // Moving the first corner turns line 110, so the fillet's edge along it
    // passes the edge along line 111 in fingerprint order.
    let mut pd = PersistentData::default();
    let corners = [(-0.2, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(polygon_sketch(&corners)),
    );
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let target = reference(&pd.build(), spine(110, 111));
    add(
        &mut pd,
        3,
        ModelingOperation::Fillet(Fillet::new(0.4, FilletTarget::Edges(vec![target]))),
    );
    let first = pd.build();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    // The straight boundary edge of the fillet face below the X axis runs along line 110.
    let along_110 = |built: &BuiltModel| {
        built
            .shape
            .edges()
            .find(|e| {
                let fp = NameRegistry::fingerprint(&Shape::from_edge(e));
                (fp.size - 1.0).abs() < 1e-9 && fp.centroid[1] < -0.05 && fp.centroid[0] > 0.5
            })
            .map(|e| Shape::from_edge(&e))
            .expect("the fillet face has a straight edge along line 110")
    };
    let edge = along_110(&first);
    let pick = TopoRef {
        name: first.names.name_of(&edge).cloned().unwrap(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    };
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(100),
            pos: Point2D::new(0.4, -1.0),
        }),
    });
    let moved = pd.build();
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    let resolved = moved
        .names
        .resolve_single(&pick)
        .expect("the pick resolves");
    assert!(resolved.is_same(&along_110(&moved)));
}

/// A 4 x 1 x 1 bar extruded from its picked region and cut in two by a slot
/// from x 1 to 1.5 (sketch 3, cut 4).
fn slotted_bar() -> PersistentData {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(xy.clone(), 100, (0.0, 0.0), (4.0, 1.0))),
    );
    let extrude = picked_extrude(&pd.build(), 1, 1.0);
    add(&mut pd, 2, extrude);
    add(
        &mut pd,
        3,
        ModelingOperation::Sketch(rect_sketch(xy, 300, (1.0, -1.0), (1.5, 2.0))),
    );
    add(
        &mut pd,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::ThroughAll,
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

#[test]
fn split_pieces_keep_their_names_when_their_sizes_swap() {
    // The slot moves so the smaller piece becomes the larger.
    let mut pd = slotted_bar();
    let first = pd.build();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let bottom_left = first
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let c = NameRegistry::fingerprint(f).centroid;
            c[2].abs() < 1e-9 && c[0] < 1.0
        })
        .expect("the left piece has a bottom face");
    let name = first.names.name_of(&bottom_left).cloned().unwrap();
    for (id, (x, y)) in (300..).zip([(2.5, -1.0), (3.0, -1.0), (3.0, 2.0), (2.5, 2.0)]) {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(3),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos: Point2D::new(x, y),
            }),
        });
    }
    let moved = pd.build();
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    let live = moved.names.resolve(&name);
    assert_eq!(live.len(), 1);
    assert!(
        live[0].fingerprint.centroid[0] < 2.5,
        "the name stays on the left piece"
    );
}

/// The piece side, left of the slot or not, of `name`'s face and of `body`.
fn sides(
    built: &BuiltModel,
    name: &TopoName,
    body: &modeling_module::body::BodyId,
) -> (bool, bool) {
    let live = built.names.resolve(name);
    assert_eq!(live.len(), 1);
    let body = built
        .bodies
        .iter()
        .find(|b| b.id == *body)
        .expect("the body survives");
    let left = |shape: &Shape| shape.bounding_box().is_some_and(|(_, max)| max[0] < 1.2);
    (left(&live[0].shape), left(&body.shape))
}

#[test]
fn a_hole_in_one_piece_keeps_names_and_bodies_on_their_pieces() {
    let mut pd = slotted_bar();
    let first = pd.build();
    // The bottom cap name and the body the extrude made, wherever the split left them.
    let name = first
        .shape
        .faces()
        .filter_map(|f| first.names.name_of(&Shape::from_face(&f)).cloned())
        .find(|n| {
            matches!(
                n.tag,
                NameTag::ExtrudeCap {
                    side: CapSide::Start,
                    ..
                }
            )
        })
        .expect("one piece keeps the bottom cap name");
    let body = first
        .bodies
        .iter()
        .find(|b| b.id.step == Uuid::from_u128(2))
        .expect("one piece keeps the extrude's body")
        .id
        .clone();
    let (name_left, body_left) = sides(&first, &name, &body);
    assert_eq!(
        name_left, body_left,
        "the names and the body follow each other"
    );
    pd.apply(ModelingTransaction::Create(
        modeling_module::persistent_data::Create {
            // Sorts before every other step id, so names ordered by id would move.
            id: Uuid::nil(),
            before: Some(Uuid::from_u128(3)),
            name: "Hole".into(),
            operation: ModelingOperation::Hole(modeling_module::operation::hole::Hole {
                plane: SketchPlane::World(Plane::XY),
                centers: vec![Point2D::new(0.5, 0.5)],
                kind: modeling_module::operation::hole::HoleKind::Simple { diameter: 0.2 },
                extent: ExtrudeExtent::ThroughAll,
                points: None,
                references: Vec::new(),
                drill: None,
                ..modeling_module::operation::hole::Hole::default()
            }),
            part_number: None,
            folder: None,
        },
    ));
    let holed = pd.build();
    assert!(holed.errors.is_empty(), "{:?}", holed.errors);
    assert_eq!(sides(&holed, &name, &body), (name_left, body_left));
}

#[test]
fn a_notch_on_one_piece_keeps_names_and_bodies_on_their_pieces() {
    let mut pd = slotted_bar();
    let first = pd.build();
    let name = first
        .shape
        .faces()
        .filter_map(|f| first.names.name_of(&Shape::from_face(&f)).cloned())
        .find(|n| {
            n.tag
                == NameTag::ExtrudeSide {
                    boundary: CurveFragmentKey {
                        entity: Uuid::from_u128(110),
                        start: FragmentStart::Own,
                    },
                }
        })
        .expect("one piece keeps the name of the front side");
    let body = first
        .bodies
        .iter()
        .find(|b| b.id.step == Uuid::from_u128(2))
        .expect("one piece keeps the extrude's body")
        .id
        .clone();
    let before = sides(&first, &name, &body);
    // Replace the left end with a notch whose line ids sort before every other line.
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(change),
    };
    pd.apply(edit(SketchChange::DeleteEntity {
        id: Uuid::from_u128(113),
    }));
    let notch = [(0.0, 0.7), (0.3, 0.7), (0.3, 0.3), (0.0, 0.3)];
    for (id, (x, y)) in (60..).zip(notch) {
        pd.apply(edit(SketchChange::AddPoint {
            id: Uuid::from_u128(id),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        }));
    }
    for (id, (start, end)) in (50..).zip([(103, 60), (60, 61), (61, 62), (62, 63), (63, 100)]) {
        pd.apply(edit(SketchChange::AddEntity {
            id: Uuid::from_u128(id),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        }));
    }
    let notched = pd.build();
    assert!(notched.errors.is_empty(), "{:?}", notched.errors);
    assert_eq!(sides(&notched, &name, &body), before);
}

/// A line across sketch `sketch` from (`x`, -1) to (`x`, 2), point ids from `id`, line id `id + 10`.
fn add_crossing(pd: &mut PersistentData, sketch: u128, id: u128, x: f64) {
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(sketch),
        change: ModelingChange::Sketch(change),
    };
    for (i, y) in [(0, -1.0), (1, 2.0)] {
        pd.apply(edit(SketchChange::AddPoint {
            id: Uuid::from_u128(id + i),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        }));
    }
    pd.apply(edit(SketchChange::AddEntity {
        id: Uuid::from_u128(id + 10),
        entity: SketchEntity::Line {
            start: Uuid::from_u128(id),
            end: Uuid::from_u128(id + 1),
        },
    }));
}

#[test]
fn a_crossing_added_before_another_keeps_the_later_side_names() {
    let mut pd = PersistentData::default();
    let sketch = rect_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), (4.0, 1.0));
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    add_crossing(&mut pd, 1, 200, 3.0);
    let built = pd.build();
    let (_, sketch) = built
        .sketches
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(1))
        .unwrap();
    let right = modeling_module::profile::build_profile(Uuid::from_u128(1), sketch)
        .regions
        .into_iter()
        .find(|r| {
            r.key
                .boundary
                .iter()
                .any(|k| k.entity == Uuid::from_u128(111))
        })
        .expect("the region right of the crossing");
    add(
        &mut pd,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![modeling_module::profile::RegionRef {
                boundary: right.key.boundary.clone(),
                key: right.key,
                probe: right.probe,
                pattern: None,
                accepted: Vec::new(),
            }]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let front = |built: &BuiltModel| {
        built
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .find(|f| NameRegistry::fingerprint(f).centroid[1].abs() < 1e-9)
            .expect("the extrude has a front face")
    };
    let first = pd.build();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let name = first.names.name_of(&front(&first)).cloned().unwrap();
    add_crossing(&mut pd, 1, 300, 1.0);
    let crossed = pd.build();
    assert!(crossed.errors.is_empty(), "{:?}", crossed.errors);
    let live = crossed.names.resolve(&name);
    assert_eq!(live.len(), 1, "the front face keeps its name");
    assert!(live[0].shape.is_same(&front(&crossed)));
}

/// The extrude of the one region of sketch `sketch`, picked by its stored key.
fn picked_extrude(built: &BuiltModel, sketch: u128, depth: f64) -> ModelingOperation {
    let (_, solved) = built
        .sketches
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(sketch))
        .unwrap();
    let [region] = modeling_module::profile::build_profile(Uuid::from_u128(sketch), solved)
        .regions
        .try_into()
        .expect("the sketch has one region");
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::Regions(vec![modeling_module::profile::RegionRef {
            boundary: region.key.boundary.clone(),
            key: region.key,
            probe: region.probe,
            pattern: None,
            accepted: Vec::new(),
        }]),
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

#[test]
fn a_notch_in_the_base_sketch_keeps_a_sketch_on_the_cap() {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(xy, 100, (0.0, 0.0), (4.0, 2.0))),
    );
    let extrude = picked_extrude(&pd.build(), 1, 1.0);
    add(&mut pd, 2, extrude);
    let built = pd.build();
    let cap = top_cap(&built);
    let cap_name = cap.name.clone();
    let mut on_cap = rect_sketch(SketchPlane::World(Plane::XY), 200, (0.5, 0.5), (1.0, 1.0));
    on_cap.plane = SketchPlane::Face {
        reference: Box::new(cap),
        frame_hint: modeling_module::operation::sketch::PlaneFrame::new(
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        ),
    };
    add(&mut pd, 3, ModelingOperation::Sketch(on_cap));
    assert!(pd.build().errors.is_empty());

    // Replace the top edge with a notch one unit wide and deep.
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(change),
    };
    pd.apply(edit(SketchChange::DeleteEntity {
        id: Uuid::from_u128(112),
    }));
    let notch = [(2.5, 2.0), (2.5, 1.0), (1.5, 1.0), (1.5, 2.0)];
    for (id, (x, y)) in (104..).zip(notch) {
        pd.apply(edit(SketchChange::AddPoint {
            id: Uuid::from_u128(id),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        }));
    }
    for (id, (start, end)) in
        (120..).zip([(102, 104), (104, 105), (105, 106), (106, 107), (107, 103)])
    {
        pd.apply(edit(SketchChange::AddEntity {
            id: Uuid::from_u128(id),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        }));
    }
    let notched = pd.build();
    assert!(notched.errors.is_empty(), "{:?}", notched.errors);
    assert_eq!(
        notched.shape.faces().count(),
        10,
        "the notch reaches the body"
    );
    assert_eq!(
        notched.names.resolve(&cap_name).len(),
        1,
        "the cap keeps its name"
    );
}

/// Every face of `built`, picked from the solid the way the viewport picks it,
/// repairs onto itself once its name is gone.
fn assert_every_face_repairs(built: &BuiltModel) {
    for face in built.shape.faces().map(|f| Shape::from_face(&f)) {
        let dead = TopoRef {
            name: TopoName {
                step: Uuid::from_u128(999),
                kind: SubshapeKind::Face,
                tag: NameTag::FaceAmong { index: 0 },
                parents: vec![],
            },
            selector: RefSelector::Single,
            fingerprint: NameRegistry::fingerprint(&face),
            adjacency: vec![],
        };
        let repaired = built.names.resolve_single(&dead);
        assert!(
            repaired.is_some_and(|r| r.is_same(&face)),
            "face at {:?} does not repair onto itself",
            NameRegistry::fingerprint(&face).centroid
        );
    }
}

#[test]
fn faces_picked_from_the_solid_repair_by_fingerprint() {
    assert_every_face_repairs(&unit_cube().build());
}

#[test]
fn faces_merged_from_two_named_faces_repair_by_fingerprint() {
    let mut pd = unit_cube();
    cube(&mut pd, 1.0, 3);
    let built = pd.build();
    assert_eq!(
        built.shape.faces().count(),
        6,
        "the cubes merge into one box"
    );
    assert_every_face_repairs(&built);
}

/// A sketch on a cube's top through a dead-named pick, then the cube made three times as tall.
fn sketch_on_a_moved_top() -> PersistentData {
    let mut pd = unit_cube();
    let built = pd.build();
    let top = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| NameRegistry::fingerprint(f).centroid[2] > 0.99)
        .expect("the cube has a top");
    let mut pick = built.names.reference(&top, &built.shape).unwrap();
    assert_eq!(pick.adjacency.len(), 4, "the sides touch the top");
    // A name its step no longer gives, only the neighbors and the fingerprint are left.
    pick.name.parents.push(pick.name.clone());
    let mut on_top = rect_sketch(SketchPlane::World(Plane::XY), 300, (0.2, 0.2), (0.4, 0.4));
    on_top.plane = SketchPlane::Face {
        reference: Box::new(pick),
        frame_hint: modeling_module::operation::sketch::PlaneFrame::new(
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        ),
    };
    add(&mut pd, 3, ModelingOperation::Sketch(on_top));
    // Three times as tall: the top moves far beyond what fingerprint repair accepts.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(
            modeling_module::operation::extrude::ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 3.0,
            }),
        ),
    });
    pd
}

#[test]
fn a_face_pick_with_a_dead_name_follows_its_neighbors_far() {
    let pd = sketch_on_a_moved_top();
    let tall = pd.build();
    assert!(tall.errors.is_empty(), "{:?}", tall.errors);
    let (_, frame) = tall
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(3))
        .unwrap();
    assert!(
        (frame.origin.z - 3.0).abs() < 1e-9,
        "on the moved top: {:?}",
        frame.origin
    );
    let warning = tall
        .warnings
        .iter()
        .find(|w| w.step == Uuid::from_u128(3))
        .expect("the repair shows a warning");
    assert_eq!(
        warning.pick_again,
        Some(SketchError::Plane(PlaneError::MissingFace).into()),
        "the repair offers to pick the plane again"
    );
}

#[test]
fn a_draft_outside_the_preview_still_warns_about_its_repaired_pick() {
    let pd = sketch_on_a_moved_top();
    let step = pd
        .steps()
        .iter()
        .find(|s| s.id == Uuid::from_u128(3))
        .cloned()
        .unwrap();
    let session = SessionData {
        draft: Some(Draft {
            item: step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: false,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    assert!(
        built
            .warnings
            .iter()
            .any(|w| w.step == Uuid::from_u128(3) && !w.accept.is_empty()),
        "the repair stays acceptable while picking: {:?}",
        built.warnings
    );
}

#[test]
fn accepting_a_neighbor_repair_makes_the_pick_resolve_by_name() {
    let mut pd = sketch_on_a_moved_top();
    let accept = pd
        .build()
        .warnings
        .into_iter()
        .find(|w| w.step == Uuid::from_u128(3))
        .map(|w| w.accept)
        .expect("the repair is reported");
    assert!(!accept.is_empty(), "the repair can be accepted");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let accepted = pd.build();
    assert!(accepted.errors.is_empty(), "{:?}", accepted.errors);
    assert!(
        accepted.warnings.is_empty(),
        "no repair left: {:?}",
        accepted.warnings
    );
    let (_, frame) = accepted
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(3))
        .unwrap();
    assert!(
        (frame.origin.z - 3.0).abs() < 1e-9,
        "still on the moved top: {:?}",
        frame.origin
    );
}

#[test]
fn trimming_an_overhang_keeps_the_line_its_constraints_and_its_side_face() {
    use modeling_module::operation::sketch::SketchConstraint;
    use modeling_module::operation::sketch_edit::trim_changes;
    let id = Uuid::from_u128;
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    // A 4 x 1 rectangle whose bottom line 110 runs on past the right side to x 5.
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![
            (id(100), point(0.0, 0.0)),
            (id(101), point(5.0, 0.0)),
            (id(102), point(4.0, -0.5)),
            (id(103), point(4.0, 1.0)),
            (id(104), point(0.0, 1.0)),
        ],
        entities: vec![
            (id(110), line(100, 101)),
            (id(111), line(102, 103)),
            (id(112), line(103, 104)),
            (id(113), line(104, 100)),
        ],
        constraints: vec![(id(120), SketchConstraint::Horizontal { line: id(110) })],
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch.clone()));
    let extrude = picked_extrude(&pd.build(), 1, 1.0);
    add(&mut pd, 2, extrude);
    let first = pd.build();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let front = |built: &BuiltModel| {
        built
            .shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .find(|f| NameRegistry::fingerprint(f).centroid[1].abs() < 1e-9)
            .expect("the extrude has a front face")
    };
    let name = first.names.name_of(&front(&first)).cloned().unwrap();
    let mut fresh = 200;
    let changes = trim_changes(&sketch, id(110), Point2D::new(4.5, 0.0), || {
        fresh += 1;
        id(fresh)
    })
    .expect("the overhang is trimmable");
    for change in changes {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(1),
            change: ModelingChange::Sketch(change),
        });
    }
    let trimmed = pd.build();
    assert!(trimmed.errors.is_empty(), "{:?}", trimmed.errors);
    let (_, solved) = trimmed.sketches.iter().find(|(s, _)| *s == id(1)).unwrap();
    let Some((_, SketchEntity::Line { start, end })) =
        solved.entities.iter().find(|(e, _)| *e == id(110))
    else {
        panic!("the line keeps its id");
    };
    assert_eq!(*start, id(100));
    let end = solved.point_position(*end).unwrap();
    assert!((end.x - 4.0).abs() < 1e-9 && end.y.abs() < 1e-9, "{end:?}");
    assert!(
        solved.points.iter().all(|(p, _)| *p != id(101)),
        "the loose end is gone"
    );
    assert!(
        solved.constraints.iter().any(|(c, _)| *c == id(120)),
        "the line keeps its constraint"
    );
    assert_eq!(
        trimmed.names.resolve(&name).len(),
        1,
        "the front face keeps its name"
    );
}

#[test]
fn a_notch_in_the_middle_of_the_bottom_keeps_the_picked_region() {
    let mut pd = PersistentData::default();
    let xy = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        1,
        ModelingOperation::Sketch(rect_sketch(xy, 100, (0.0, 0.0), (4.0, 2.0))),
    );
    let extrude = picked_extrude(&pd.build(), 1, 1.0);
    add(&mut pd, 2, extrude);
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(change),
    };
    // Replace the bottom edge with a notch one unit wide and deep in its middle.
    pd.apply(edit(SketchChange::DeleteEntity {
        id: Uuid::from_u128(110),
    }));
    let notch = [(1.5, 0.0), (1.5, 1.0), (2.5, 1.0), (2.5, 0.0)];
    for (id, (x, y)) in (104..).zip(notch) {
        pd.apply(edit(SketchChange::AddPoint {
            id: Uuid::from_u128(id),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        }));
    }
    for (id, (start, end)) in
        (120..).zip([(100, 104), (104, 105), (105, 106), (106, 107), (107, 101)])
    {
        pd.apply(edit(SketchChange::AddEntity {
            id: Uuid::from_u128(id),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(start),
                end: Uuid::from_u128(end),
            },
        }));
    }
    let notched = pd.build();
    assert!(notched.errors.is_empty(), "{:?}", notched.errors);
    assert_eq!(
        notched.shape.faces().count(),
        10,
        "the notched outline is extruded"
    );
}

#[test]
fn a_sketch_on_a_removed_riser_stays_off_the_outer_face() {
    let id = Uuid::from_u128;
    let point = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    // An L whose riser line 113 at x 1 faces +x like the outer line 111 at x 3.
    let l_profile = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: [
            (100, (0.0, 0.0)),
            (101, (3.0, 0.0)),
            (102, (3.0, 1.0)),
            (103, (1.0, 1.0)),
            (104, (1.0, 3.0)),
            (105, (0.0, 3.0)),
        ]
        .into_iter()
        .map(|(i, (x, y))| (id(i), point(x, y)))
        .collect(),
        entities: vec![
            (id(110), line(100, 101)),
            (id(111), line(101, 102)),
            (id(112), line(102, 103)),
            (id(113), line(103, 104)),
            (id(114), line(104, 105)),
            (id(115), line(105, 100)),
        ],
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(l_profile));
    let extrude = picked_extrude(&pd.build(), 1, 1.0);
    add(&mut pd, 2, extrude);
    let built = pd.build();
    let riser = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let c = NameRegistry::fingerprint(f).centroid;
            (c[0] - 1.0).abs() < 1e-9 && (c[1] - 2.0).abs() < 1e-9
        })
        .expect("the L has a riser");
    let pick = built.names.reference(&riser, &built.shape).unwrap();
    let mut on_riser = rect_sketch(SketchPlane::World(Plane::YZ), 300, (1.5, 0.2), (2.5, 0.8));
    on_riser.plane = SketchPlane::Face {
        reference: Box::new(pick),
        frame_hint: modeling_module::operation::sketch::PlaneFrame::new(
            [1.0, 2.0, 0.5],
            [0.0, 1.0, 0.0],
        ),
    };
    add(&mut pd, 3, ModelingOperation::Sketch(on_riser));
    assert!(pd.build().errors.is_empty());
    let edit = |change| ModelingTransaction::Edit {
        step_id: id(1),
        change: ModelingChange::Sketch(change),
    };
    // Cut the inner corner off diagonally: the riser and the step go, only the caps among the
    // riser's old neighbors touch the outer face.
    for change in [
        SketchChange::DeleteEntity { id: id(112) },
        SketchChange::DeleteEntity { id: id(113) },
        SketchChange::DeletePoint { id: id(103) },
        SketchChange::AddEntity {
            id: id(116),
            entity: line(102, 104),
        },
    ] {
        pd.apply(edit(change));
    }
    let cut = pd.build();
    let moved = cut
        .sketch_frames
        .iter()
        .find(|(step, _)| *step == id(3))
        .is_some_and(|(_, frame)| (frame.origin.x - 3.0).abs() < 1e-9);
    assert!(!moved, "the sketch does not jump to the outer face");
    assert!(
        cut.errors.iter().any(|e| e.step == id(3)),
        "the lost face shows as an error: {:?}",
        cut.errors
    );
}
