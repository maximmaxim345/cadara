//! Subshapes numbered by their position keep their names and picks when
//! their coordinates change by rounding noise, as a solver or kernel change
//! or another platform's arithmetic can do.

mod common;

use common::{add, rect_sketch};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, Point2D, SketchEntity, SketchPlane, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{ExtentError, FilletError, ProfileError, ShellError, WalkError};
use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Shape, ShapeHistory, Wire};
use uuid::Uuid;

const STEP: Uuid = Uuid::from_u128(1);

fn face_name(id: u128) -> TopoName {
    TopoName {
        step: STEP,
        kind: SubshapeKind::Face,
        tag: NameTag::FaceAmong {
            index: u32::try_from(id).expect("a small id"),
        },
        parents: vec![],
    }
}

/// A 20 x 10 x 5 box moved by `dy` along y, with its back left corner moved by `ulps` along x and one name for its four sides, so its top edges and corners are numbered among each other.
fn mirrored_box(ulps: i64, dy: f64) -> (Shape, NameRegistry) {
    let back_left = f64::from_bits((-10.0_f64).to_bits().wrapping_add_signed(ulps));
    let corners = [
        Point::new(-10.0, dy - 5.0, 0.0),
        Point::new(10.0, dy - 5.0, 0.0),
        Point::new(10.0, dy + 5.0, 0.0),
        Point::new(back_left, dy + 5.0, 0.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).expect("the corners differ"))
        .collect();
    let face = Wire::new(&[&edges[0], &edges[1], &edges[2], &edges[3]])
        .expect("the edges close a loop")
        .face()
        .expect("the loop is planar");
    let op = face.extrude_op(&Vector::new(0.0, 0.0, 5.0));
    let solid = op.shape().expect("the box extrudes");
    let mut names = NameRegistry::default();
    for edge in face.edges() {
        for side in op.generated(&Shape::from_edge(&edge)) {
            names.insert(face_name(0), side);
        }
    }
    names.insert(face_name(1), op.first_shape().expect("a bottom"));
    names.insert(face_name(2), op.last_shape().expect("a top"));
    names.name_unnamed(STEP, &solid);
    (solid, names)
}

/// The edge of `solid` along x at `y` on the top.
fn top_edge(solid: &Shape, y: f64) -> Shape {
    solid
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let [_, ey, ez] = NameRegistry::fingerprint(e).centroid;
            (ey - y).abs() < 1e-9 && (ez - 5.0).abs() < 1e-9
        })
        .expect("the box has that edge")
}

#[test]
fn mirrored_edges_keep_their_names_and_picks_through_rounding_noise() {
    let (before, before_names) = mirrored_box(-4, 0.0);
    let (after, after_names) = mirrored_box(4, 0.0);
    let x = |solid, y| NameRegistry::fingerprint(&top_edge(solid, y)).centroid[0];
    assert!(x(&before, 5.0) > x(&before, -5.0) && x(&after, 5.0) < x(&after, -5.0));
    for y in [-5.0, 5.0] {
        assert_eq!(
            before_names.name_of(&top_edge(&before, y)),
            after_names.name_of(&top_edge(&after, y)),
            "the top edge at y = {y}"
        );
    }
    let front = before_names
        .reference(&top_edge(&before, -5.0), &before)
        .expect("the edge has a name");
    let resolved = after_names
        .resolve_single(&front)
        .expect("the pick resolves");
    assert!(resolved.is_same(&top_edge(&after, -5.0)));
}

#[test]
fn a_pick_numbered_by_rounding_noise_resolves_by_its_fingerprint() {
    let (solid, names) = mirrored_box(4, 0.0);
    let front = top_edge(&solid, -5.0);
    let back = top_edge(&solid, 5.0);
    let mut pick: TopoRef = names
        .reference(&front, &solid)
        .expect("the edge has a name");
    let back_name = names.name_of(&back).expect("the edge has a name");
    pick.name.tag = back_name.tag.clone();
    let resolved = names.resolve_single(&pick).expect("the pick resolves");
    assert!(resolved.is_same(&front));
    assert!(names.found_by_fingerprint(&pick));
}

#[test]
fn a_pick_whose_box_moved_by_its_spacing_never_moves_to_a_sibling_silently() {
    let corner = |solid: &Shape, y: f64| {
        solid
            .vertices()
            .map(|v| Shape::from_vertex(&v))
            .find(|v| {
                let [x, vy, z] = NameRegistry::fingerprint(v).centroid;
                (x + 10.0).abs() < 1e-9 && (vy - y).abs() < 1e-9 && (z - 5.0).abs() < 1e-9
            })
            .expect("the box has that corner")
    };
    let (before, before_names) = mirrored_box(0, 0.0);
    let pick = before_names
        .reference(&corner(&before, -5.0), &before)
        .expect("the corner has a name");
    let (after, after_names) = mirrored_box(0, -10.0);
    let resolved = after_names
        .resolve_single(&pick)
        .expect("the pick resolves");
    assert!(
        after_names.found_by_fingerprint(&pick) || resolved.is_same(&corner(&after, -15.0)),
        "the pick took the corner of another name without saying so"
    );
}

const BOX: u128 = 1;
const HOLE: u128 = 3;
const FILLET: u128 = 5;

/// A 20 x 10 x 5 box with a cylinder of radius 2 along y, 1 above its top, cut through it, so the cylinder meets the top in two lines numbered among each other, and a fillet on the line at x = `x`.
fn grooved_box(x: f64) -> (PersistentData, TopoRef) {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOX,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            100,
            (-10.0, -5.0),
            (10.0, 5.0),
        )),
    );
    let extrude = |sketch: u128, extent, mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent,
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        })
    };
    add(
        &mut pd,
        BOX + 1,
        extrude(BOX, ExtrudeExtent::Blind { depth: 5.0 }, ExtrudeMode::Add),
    );
    let center = Uuid::from_u128(300);
    let mut circle = rect_sketch(SketchPlane::World(Plane::XZ), 200, (0.0, 0.0), (1.0, 1.0));
    circle.points = vec![(
        center,
        SketchPoint {
            pos: Point2D::new(0.0, 6.0),
            fixed: false,
        },
    )];
    circle.entities = vec![(
        Uuid::from_u128(301),
        SketchEntity::Circle {
            center,
            radius: 2.0,
        },
    )];
    add(&mut pd, HOLE, ModelingOperation::Sketch(circle));
    add(
        &mut pd,
        HOLE + 1,
        extrude(
            HOLE,
            ExtrudeExtent::Symmetric { depth: 30.0 },
            ExtrudeMode::Subtract,
        ),
    );
    let built = pd.build();
    let line = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let [ex, _, ez] = NameRegistry::fingerprint(e).centroid;
            (ex - x).abs() < 1e-6 && (ez - 5.0).abs() < 1e-6
        })
        .expect("the cylinder meets the top at x");
    let pick = built
        .names
        .reference(&line, &built.shape)
        .expect("the line has a name");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet::new(0.5, FilletTarget::Edges(vec![pick.clone()]))),
    );
    (pd, pick)
}

#[test]
fn a_pick_numbered_like_its_sibling_warns_until_it_looks_right() {
    let (mut pd, pick) = grooved_box(3.0_f64.sqrt());
    let (_, sibling) = grooved_box(-(3.0_f64.sqrt()));
    assert!(pick.name.holds_order_index() && pick.name.alike_but_order(&sibling.name));
    assert_ne!(pick.name, sibling.name);
    let volume = pd.build().shape.volume();
    let mut renumbered = pick.clone();
    renumbered.name = sibling.name;
    pd.apply(ModelingTransaction::ReplaceReferences {
        step_id: Uuid::from_u128(FILLET),
        replacements: vec![(pick.clone(), renumbered)],
    });
    let built = pd.build_until(Rollback::End);
    assert!((built.shape.volume() - volume).abs() < 1e-9);
    let [warning] = built.warnings.as_slice() else {
        panic!("one warning, got {:?}", built.warnings);
    };
    assert_eq!(warning.step, Uuid::from_u128(FILLET));
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Fillet(FilletError::MissingTarget))
    );
    let accept = warning.accept.clone();
    assert!(!accept.is_empty(), "Looks right keeps the pick");
    accept.into_iter().for_each(|tx| pd.apply(tx));
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!((built.shape.volume() - volume).abs() < 1e-9);
}

#[test]
fn a_repaired_pick_of_a_shell_or_an_end_face_picks_its_field_again() {
    let (_, pick) = grooved_box(3.0_f64.sqrt());
    let shell = ModelingOperation::Shell(Shell {
        thickness: 1.0,
        faces: vec![pick.clone()],
    });
    assert_eq!(
        shell.pick_again(&pick),
        Some(WalkError::Shell(ShellError::MissingFace))
    );
    let extrude = ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(HOLE),
        extent: ExtrudeExtent::UpToFace(Box::new(pick.clone())),
        picked_mode: None,
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    });
    assert_eq!(
        extrude.pick_again(&pick),
        Some(WalkError::Profile(ProfileError::Extent(
            ExtentError::MissingEndFace
        )))
    );
}
