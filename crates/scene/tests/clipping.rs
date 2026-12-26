use std::sync::Arc;

use glam::Vec3;
use modeling_module::operation::sketch::Plane;
use modeling_module::section_view::{SectionPlane, SectionView};
use scene::clip::section_clip;
use scene::{Clip, ClipPlane, Geometry, Scene, NO_BODY};
use uuid::Uuid;

mod common;
use common::{assembly, looking_from, shown, sources};

fn section(offset: f64, flip: bool) -> SectionView {
    SectionView {
        id: Uuid::from_u128(1),
        name: "Section 1".into(),
        plane: SectionPlane::World(Plane::XY),
        offset,
        eye: [40.0, -30.0, 30.0],
        flip,
        shown: true,
    }
}

#[test]
fn a_section_of_an_assembly_hides_the_side_its_eye_saw() {
    let world = shown(&assembly(&sources()));
    let clip = Clip::of(section_clip(&section(1.0, false), &world));
    let flipped = Clip::of(section_clip(&section(1.0, true), &world));
    let (below, above) = (Vec3::new(5.0, 3.0, 0.5), Vec3::new(5.0, 3.0, 1.5));

    assert_eq!(clip.planes().len(), 1);
    assert!(clip.keeps(below) && !clip.keeps(above));
    assert!(!flipped.keeps(below) && flipped.keeps(above));
}

#[test]
fn a_renderer_reads_a_sectioned_assembly_from_its_source_meshes() {
    let world = shown(&assembly(&sources()));
    let geometry = Geometry::of(&world);
    let scene = Scene {
        materials: vec![None; geometry.body_count() as usize].into(),
        geometry: Arc::new(geometry),
        clip: Clip::of(section_clip(&section(1.0, false), &world)),
        view: looking_from(Vec3::new(40.0, -30.0, 30.0)),
        backdrop: None,
        light: glam::DQuat::IDENTITY,
    };

    let occurrences = scene.geometry.occurrences();
    assert_eq!(occurrences.len(), 3, "the hidden instance is left out");
    assert_eq!(
        occurrences[0].mesh, occurrences[1].mesh,
        "the plate placed twice"
    );
    let world_positions = scene.geometry.world_positions();
    let (mut drawn, mut kept) = (0, 0);
    for occurrence in occurrences {
        let mesh = &scene.geometry.meshes()[occurrence.mesh];
        let placed = &world_positions[occurrence.world.vertices.clone()];
        for triangle in mesh.indices().chunks(3) {
            let corners: Vec<Vec3> = triangle
                .iter()
                .map(|&i| {
                    let local = mesh.positions()[i as usize].as_dvec3();
                    let moved = occurrence.transform.transform_point3(local).as_vec3();
                    assert!(
                        moved.distance(placed[i as usize]) < 1e-4,
                        "{moved} placed off its world vertex"
                    );
                    moved
                })
                .collect();
            let body = mesh.bodies()[triangle[0] as usize];
            assert!(body != NO_BODY);
            assert!(scene.materials[(occurrence.first_body + body) as usize].is_none());
            drawn += 1;
            if corners.iter().all(|&p| scene.clip.keeps(p)) {
                kept += 1;
            }
        }
    }
    assert_eq!(drawn * 3, world.mesh.indices.len());
    assert!(kept > 0 && kept < drawn, "{kept} of {drawn}");
}

/// A frame turned about two axes far from the origin, where rounding leaves points off its plane.
fn tilted() -> (glam::Affine3A, ClipPlane) {
    let frame = glam::Affine3A::from_rotation_translation(
        glam::Quat::from_euler(glam::EulerRot::XYZ, 0.7, 0.4, 1.9),
        Vec3::new(310.0, -250.0, 470.0),
    );
    let normal = frame.transform_vector3(Vec3::Z);
    let distance = normal.dot(frame.transform_point3(Vec3::ZERO));
    (frame, ClipPlane { normal, distance })
}

#[test]
fn a_face_on_a_plane_shows_when_its_body_is_kept() {
    let (frame, plane) = tilted();
    let clip = Clip::of([plane]);
    for i in 0..400_i16 {
        let on = Vec3::new(f32::from(i % 20) * 7.3, f32::from(i / 20) * 5.1, 0.0);
        let p = frame.transform_point3(on);
        assert!(clip.keeps(p), "{on} is on the plane");
        assert!(clip.keeps_face(p, plane.normal), "its body is kept");
        assert!(!clip.keeps_face(p, -plane.normal), "its body is removed");
    }
}

#[test]
fn a_plane_a_micrometer_off_a_face_cuts_there() {
    let top = Vec3::new(30.0, 20.0, 10.0);
    for (distance, below, above) in [(10.001, true, true), (9.999, false, false)] {
        let normal = Vec3::Z;
        let clip = Clip::of([ClipPlane { normal, distance }]);
        assert_eq!(clip.keeps_face(top, normal), below, "of the body below");
        assert_eq!(clip.keeps_face(top, -normal), above, "of the body above");
    }
}

#[test]
fn a_sketch_slice_keeps_every_face_on_its_plane() {
    let (frame, plane) = tilted();
    let double = |v: Vec3| nalgebra::Vector3::from(v.as_dvec3().to_array());
    let clip = Clip::slice(&modeling_module::operation::sketch::ResolvedFrame {
        origin: nalgebra::Point3::from(double(Vec3::from(frame.translation))),
        x_axis: double(frame.transform_vector3(Vec3::X)),
        y_axis: double(frame.transform_vector3(Vec3::Y)),
        normal: double(plane.normal),
    });
    let p = frame.transform_point3(Vec3::new(40.0, 9.0, 0.0));
    assert!(clip.keeps_face(p, plane.normal) && clip.keeps_face(p, -plane.normal));
}

#[test]
fn a_triangle_touching_a_plane_from_beyond_reaches_nothing_kept() {
    let (frame, plane) = tilted();
    let clip = Clip::of([plane]);
    let at = |x: f32, y: f32, z: f32| frame.transform_point3(Vec3::new(x, y, z));
    let (a, b) = (at(0.0, 0.0, 0.0), at(50.0, 0.0, 0.0));
    assert!(clip.touches([a, b]) && !clip.touches([a, at(0.0, 0.0, 1.0)]));

    let across = frame.transform_vector3(Vec3::NEG_Y);
    assert!(clip.reaches([a, b, at(0.0, 0.0, -20.0)], across));
    assert!(!clip.reaches([a, b, at(0.0, 0.0, 20.0)], across));
    // A wall narrowing upward faces the way of the plane though its body stands beyond it.
    let narrowing = frame.transform_vector3(Vec3::new(0.0, -0.5, 0.9));
    assert!(!clip.reaches([a, b, at(0.0, 20.0, 11.0)], narrowing));

    let flat = [a, b, at(0.0, 30.0, 0.0)];
    assert!(clip.reaches(flat, plane.normal));
    assert!(!clip.reaches(flat, -plane.normal));
}
