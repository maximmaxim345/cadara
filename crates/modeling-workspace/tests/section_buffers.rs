//! A section draws the edges of all placed parts together, in as many buffers as the graphics
//! card's limit asks for.
#![cfg(not(target_arch = "wasm32"))]

mod common;

#[path = "../../scene/tests/common/mod.rs"]
mod fixture;

use std::sync::Arc;

use common::gpu::Gpu;
use glam::Vec3;
use modeling_module::operation::sketch::Plane;
use modeling_module::section_view::{SectionPlane, SectionView};
use modeling_workspace::viewport::{
    camera::{Camera, StandardView},
    overlays::OverlayContent,
    scene_nodes::SceneGeometryNode,
    state::ModelingViewportState,
    RenderPrimitive,
};
use scene::clip::{section_clip, Clip};
use scene::{Projection, Scene};
use uuid::Uuid;

/// 1000 plates in rows, cut through their middle and seen from above.
fn cut_plates() -> RenderPrimitive {
    let plates: Vec<_> = (0..1000)
        .map(|n| {
            let at = [f64::from(n % 40) * 12.0, f64::from(n / 40) * 8.0, 0.0];
            (1 + n as u128, 0, at, [0.0; 3])
        })
        .collect();
    let mesh = fixture::shown(&fixture::assembled(&fixture::sources(), &plates, &[]));
    let section = SectionView {
        id: Uuid::from_u128(1),
        name: "Section 1".into(),
        plane: SectionPlane::World(Plane::XY),
        offset: 1.0,
        eye: [40.0, -30.0, 30.0],
        flip: false,
        shown: true,
    };
    let clip = Clip::of(section_clip(&section, &mesh));
    assert!(!clip.planes().is_empty(), "the section cuts");
    let mut state = ModelingViewportState::default();
    let (yaw, pitch) = StandardView::Top.yaw_pitch();
    let target = Vec3::new(240.0, 80.0, 0.0);
    state.view.camera = Camera {
        pos: target + Vec3::Z * 100.0,
        target,
        yaw,
        pitch,
        projection: Projection::Orthographic { height: 240.0 },
        near: 1.0,
        far: 200.0,
        ..Camera::default()
    };
    let geometry = SceneGeometryNode {}.run(&mesh).0;
    RenderPrimitive {
        scene: Scene {
            materials: vec![None; geometry.body_count() as usize].into(),
            geometry,
            view: state.view.camera.view(),
            clip,
            backdrop: None,
            light: glam::DQuat::IDENTITY,
        },
        appearance: state.view.appearance.clone(),
        overlays: OverlayContent {
            state,
            mesh,
            before_draft: None,
            sketch: Arc::default(),
            images: Default::default(),
            others: Default::default(),
        },
    }
}

/// The 8000 cut edges take 224 kB, more than the smaller device allows in one buffer. Its limit still
/// fits the 205 kB of the image read back.
#[test]
fn a_section_of_more_edges_than_a_buffer_holds_looks_the_same() {
    let (Some(mut roomy), Some(mut tight)) = (Gpu::rasterizer(), Gpu::with_buffers_of(208 * 1024))
    else {
        return;
    };
    let plates = cut_plates();
    roomy.prepare(&plates);
    let image = roomy.pixels(&plates);
    tight.prepare(&plates);
    assert!(tight.pixels(&plates) == image);
}
