use std::sync::Arc;

use glam::Vec3;
use modeling_module::operation::sketch::Plane;
use modeling_module::section_view::{SectionPlane, SectionView};
use scene::clip::section_clip;
use scene::{Clip, Geometry, Scene, NO_BODY};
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
