use std::sync::Arc;

use glam::Vec3;
use scene::{Clip, ClipPlane, Geometry, Look, Material, Scene};

mod common;
use common::{assembly, looking_from, shown, sources};

#[test]
fn the_revision_changes_with_what_a_renderer_reads_and_only_then() {
    let built = assembly(&sources());
    let geometry = Arc::new(Geometry::of(&shown(&built)));
    let scene = Scene {
        materials: vec![None; geometry.body_count() as usize].into(),
        geometry: Arc::clone(&geometry),
        clip: Clip::default(),
        view: looking_from(Vec3::new(40.0, -30.0, 30.0)),
    };
    let same = Scene {
        materials: vec![None; geometry.body_count() as usize].into(),
        ..scene.clone()
    };
    let moved = Scene {
        view: looking_from(Vec3::new(40.0, -30.0, 31.0)),
        ..scene.clone()
    };
    let cut = Scene {
        clip: Clip::of([ClipPlane {
            normal: Vec3::Z,
            distance: 1.0,
        }]),
        ..scene.clone()
    };
    let mut materials = vec![None; geometry.body_count() as usize];
    materials[1] = Some(Material {
        id: uuid::Uuid::from_u128(7),
        name: "Steel".into(),
        look: Look {
            base_color: [0.6, 0.6, 0.6],
            base_metalness: 1.0,
            specular_roughness: 0.3,
        },
    });
    let steel = Scene {
        materials: materials.into(),
        ..scene.clone()
    };
    let rebuilt = Scene {
        geometry: Arc::new(Geometry::of(&shown(&built))),
        ..scene.clone()
    };

    assert_eq!(scene.revision(), same.revision());
    for changed in [moved, cut, steel, rebuilt] {
        assert_ne!(scene.revision(), changed.revision());
    }
}
