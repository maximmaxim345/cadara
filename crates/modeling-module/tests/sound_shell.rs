//! A Shell leaves a closed body that is open where it was picked, or a message.

use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::thread_step::{ThreadSize, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{ShellError, WalkError};
use modeling_module::VIEW_DEFLECTION;
use occara::geom::Point;
use occara::shape::{Compound, MappedMesh, Shape, Vertex};
use std::collections::HashMap;
use uuid::Uuid;

mod common;
use common::add;
use common::hollow::{self, face_to, reference, DOWN, RIGHT, UP};
use common::threads::{extrude, rod, threaded};

/// `pd` hollowed with walls of `wall`, open at the furthest flat faces that look `open`.
fn hollowed(pd: &PersistentData, wall: f64, open: &[[f64; 3]]) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let faces = open.iter();
    let faces = faces.map(|out| reference(&built, &Shape::from_face(&face_to(&built, *out))));
    let shell = Shell {
        thickness: -wall,
        faces: faces.collect(),
    };
    let mut pd = pd.clone();
    add(&mut pd, 950, ModelingOperation::Shell(shell));
    pd.build()
}

fn errors(built: &BuiltModel) -> Vec<WalkError> {
    built.errors.iter().map(|e| e.error.clone()).collect()
}

/// The place of corner `i` of `mesh`, the same for all corners within a file's precision.
fn place(mesh: &MappedMesh, i: usize) -> [i64; 3] {
    #[allow(clippy::cast_possible_truncation)]
    mesh.vertices()[i].map(|c| (c * 1e5).round() as i64)
}

/// How many sides of the triangles of `mesh` have none beside them that runs the other way, as a reader of an STL counts.
fn open_sides(mesh: &MappedMesh) -> usize {
    let mut sides: HashMap<_, i32> = HashMap::new();
    for triangle in mesh.indices().as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| place(mesh, i));
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if from != to {
                let way = if from < to { 1 } else { -1 };
                *sides.entry((from.min(to), from.max(to))).or_default() += way;
            }
        }
    }
    sides.values().filter(|ways| **ways != 0).count()
}

/// The volume inside the triangles of `mesh`.
fn mesh_volume(mesh: &MappedMesh) -> f64 {
    let cone = |triangle: &[usize; 3]| {
        let [a, b, c] = triangle.map(|i| nalgebra::Vector3::from(mesh.vertices()[i]));
        a.dot(&b.cross(&c)) / 6.0
    };
    mesh.indices().as_chunks::<3>().0.iter().map(cone).sum()
}

/// An upright rod with the metric thread `size` on its whole round side.
fn threaded_rod(radius: f64, length: f64, size: &str) -> PersistentData {
    let mut pd = rod(radius, length);
    let mut thread = ThreadStep::default();
    thread.pick_size(Some(ThreadSize::metric(size)));
    let built = threaded(&mut pd, thread);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    pd
}

/// Checks that `pd` hollowed from its top at height `top` gets walls of `wall` everywhere and a closed mesh.
#[track_caller]
fn assert_hollows(pd: &PersistentData, top: f64, wall: f64) {
    let solid = pd.build().shape;
    let built = hollowed(pd, wall, &[UP]);
    assert_eq!(errors(&built), []);
    let mesh = built.shape.mesh_mapped(VIEW_DEFLECTION).unwrap();
    assert_eq!(open_sides(&mesh), 0);
    let volume = built.shape.volume();
    assert!((mesh_volume(&mesh) - volume).abs() < 0.005 * volume);

    // Below the chamfer at the top, whose wall runs on to the opening, the hollow is what lies further than the wall
    // from every face, so its faces lie at the wall.
    let mut outside = Compound::builder();
    for face in solid.faces() {
        let at_top = |p: &Vertex| (p.point().z() - top).abs() < 1e-6;
        let face = Shape::from_face(&face);
        if !face.vertices().all(|corner| at_top(&corner)) {
            outside.add(&face);
        }
    }
    let outside = outside.build();
    let gaps: Vec<f64> = (mesh.vertices().iter().step_by(mesh.vertices().len() / 600))
        .filter(|at| at[2] < top - wall)
        .filter_map(|&[x, y, z]| {
            let at = Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)));
            at.distance(&outside).map(|gap| gap.value)
        })
        .filter(|gap| *gap > 1e-3)
        .collect();
    assert!(gaps.len() > 50, "{}", gaps.len());
    let off = gaps.iter().find(|gap| (*gap - wall).abs() > 0.01 * wall);
    assert_eq!(off, None, "an inner wall lies elsewhere");
}

#[test]
fn an_m24_rod_hollows_all_the_way() {
    assert_hollows(&threaded_rod(12.0, 30.0, "M24"), 30.0, 3.0);
}

#[test]
fn an_m12_rod_hollows_all_the_way() {
    assert_hollows(&threaded_rod(6.0, 24.0, "M12"), 24.0, 2.5);
}

/// An ellipse of 60 x 30 pulled up by 10, its top edge rounded with 2.
fn rounded_ellipse() -> PersistentData {
    let id = Uuid::from_u128;
    let at = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let ellipse = SketchEntity::Ellipse {
        center: id(1),
        major: id(2),
        minor: 15.0,
    };
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: vec![(id(1), at(0.0, 0.0)), (id(2), at(30.0, 0.0))],
        entities: vec![(id(3), ellipse)],
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    extrude(&mut pd, 200, sketch, 10.0, ExtrudeMode::Add);
    let built = pd.build();
    let top = reference(&built, &Shape::from_face(&face_to(&built, UP)));
    let fillet = Fillet::new(2.0, FilletTarget::Face(Box::new(top)));
    add(&mut pd, 300, ModelingOperation::Fillet(fillet));
    pd
}

#[test]
fn a_rounded_ellipse_opened_at_its_smooth_top_says_so() {
    let pd = rounded_ellipse();
    let solid = pd.build().shape.volume();
    for wall in [0.4, 1.2, 1.9] {
        for open in [&[UP][..], &[UP, DOWN]] {
            let built = hollowed(&pd, wall, open);
            let smooth = WalkError::Shell(ShellError::SmoothOpening);
            assert_eq!(errors(&built), [smooth], "walls of {wall}");
            assert!((built.shape.volume() - solid).abs() < 1e-6);
        }
    }
    let built = hollowed(&pd, 1.2, &[DOWN]);
    assert_eq!(errors(&built), []);
    assert!(built.shape.volume() < 0.5 * solid);
}

#[test]
fn walls_around_a_channel_leave_the_end_of_its_leg_open() {
    // The kernel's history gives the rim around the picked end turned around.
    let channel = [
        (0.0, 0.0),
        (37.0, 0.0),
        (37.0, 26.0),
        (28.0, 26.0),
        (28.0, 8.0),
        (11.0, 8.0),
        (11.0, 26.0),
        (0.0, 26.0),
    ];
    let pd = hollow::solid(Plane::XZ, &channel, 30.0);
    let built = pd.build();
    let ends = built.shape.faces().filter(|face| {
        let middle = face.centroid().expect("a face has a middle");
        (middle.z() - 26.0).abs() < 1e-6
    });
    let ends: Vec<Shape> = ends.map(|end| Shape::from_face(&end)).collect();
    assert_eq!(ends.len(), 2);
    for end in ends {
        let mut pd = pd.clone();
        let shell = Shell {
            thickness: 3.5,
            faces: vec![reference(&built, &end)],
        };
        add(&mut pd, 950, ModelingOperation::Shell(shell));
        let walls = pd.build();
        assert_eq!(errors(&walls), []);
        let mesh = walls.shape.mesh_mapped(VIEW_DEFLECTION).unwrap();
        assert_eq!(open_sides(&mesh), 0);
        // A box closed all around would hold the channel as a hollow.
        assert_eq!(walls.shape.hollows(), 0);
    }
}

#[test]
fn a_picked_face_the_hollow_does_not_reach_asks_for_a_smaller_thickness() {
    // A block of 20 with a tongue of 3 beside it, whose end is opened too.
    let block = [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)];
    let tongue = [(40.0, 0.0), (70.0, 0.0), (70.0, 30.0), (40.0, 30.0)];
    let mut pd = hollow::solid(Plane::XY, &block, 20.0);
    hollow::extrude(&mut pd, 20, (Plane::XY, &tongue), 3.0, ExtrudeMode::Add);
    let built = hollowed(&pd, 2.0, &[UP, RIGHT]);
    assert_eq!(errors(&built), [WalkError::Shell(ShellError::TooThick)]);
    assert_eq!(errors(&hollowed(&pd, 1.0, &[UP, RIGHT])), []);
}

#[test]
fn a_cup_hollowed_again_from_its_floor_says_it_cannot() {
    // Every try of the kernel lays two discs onto each other where the floor should open.
    for (radius, wall, skin) in [(10.0, 2.0, 0.4), (10.0, 4.0, 1.5), (6.0, 4.0, 1.8)] {
        let mut pd = rod(radius, 12.0);
        let built = pd.build();
        let bottom = reference(&built, &Shape::from_face(&face_to(&built, DOWN)));
        let cup = Shell {
            thickness: -wall,
            faces: vec![bottom],
        };
        add(&mut pd, 300, ModelingOperation::Shell(cup));
        let built = pd.build();
        assert_eq!(errors(&built), []);
        let floor = built.shape.faces().find(|face| {
            let middle = face.centroid().expect("a face has a middle");
            (middle.z() - (12.0 - wall)).abs() < 1e-6 && face.surface().as_plane().is_some()
        });
        let floor = Shape::from_face(&floor.expect("the cup has a floor"));
        let again = Shell {
            thickness: -skin,
            faces: vec![reference(&built, &floor)],
        };
        add(&mut pd, 400, ModelingOperation::Shell(again));
        let kernel = WalkError::Shell(ShellError::Kernel);
        assert_eq!(errors(&pd.build()), [kernel], "a skin of {skin}");
    }
}
