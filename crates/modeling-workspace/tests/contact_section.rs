//! A section on the plane where two bodies touch, a post standing on a plate, shows only the kept
//! one's face there.

use std::sync::Arc;

use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::Plane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::section_view::{SectionPlane, SectionView};
use modeling_module::topo::name::SubshapeKind;
use modeling_workspace::viewport::picking::{face_hit, Ray};
use modeling_workspace::viewport::section::cut_outline;
use module::DataSection;
use scene::clip::{section_clip, Clip};
use uuid::Uuid;

#[path = "../../scene/tests/common/mod.rs"]
mod fixture;

/// The plate at z -2 to 0 and the post on it at z 0 to 5, two parts of an assembly.
fn assembly() -> Arc<RichMesh> {
    fixture::shown(&fixture::assembled(
        &fixture::sources(),
        &[
            (1, 0, [0.0, 0.0, -2.0], [0.0; 3]),
            (2, 1, [7.0, 3.0, 0.0], [0.0; 3]),
        ],
        &[],
    ))
}

/// The same two bodies in one part.
fn part() -> Arc<RichMesh> {
    let sketch_of = |data: &PersistentData| match &data.steps()[0].operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("starts with a sketch, not {other:?}"),
    };
    let plate = sketch_of(&fixture::plate());
    let mut post = sketch_of(&fixture::post());
    for (_, point) in &mut post.points {
        point.pos.x += 7.0;
        point.pos.y += 3.0;
    }
    let extrude = |sketch: u128, depth, mode| {
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(sketch),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(mode),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        })
    };
    let mut both = PersistentData::default();
    for (id, operation) in [
        (1, ModelingOperation::Sketch(plate)),
        (2, extrude(1, -2.0, ExtrudeMode::Add)),
        (3, ModelingOperation::Sketch(post)),
        (4, extrude(3, 5.0, ExtrudeMode::NewBody)),
    ] {
        both.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let built = both.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    fixture::shown(&Arc::new(built))
}

/// A section at the contact, `offset` above it, seen from above and so keeping what lies below.
fn cut(mesh: &RichMesh, offset: f64, flip: bool) -> Clip {
    let section = SectionView {
        id: Uuid::from_u128(1),
        name: "Section 1".into(),
        plane: SectionPlane::World(Plane::XY),
        offset,
        eye: [40.0, -30.0, 30.0],
        flip,
        shown: true,
    };
    Clip::of(section_clip(&section, mesh))
}

/// The height of the face a vertical ray through `(x, y)` hits first, from above or `below`.
fn height(mesh: &RichMesh, clip: Clip, (x, y): (f32, f32), below: bool) -> Option<f32> {
    let up = if below { 1.0 } else { -1.0 };
    let ray = Ray {
        origin: Vec3::new(x, y, -20.0 * up),
        dir: Vec3::Z * up,
    };
    face_hit(mesh, &ray, clip).map(|hit| ((hit.t - 20.0) * up * 1e3).round() / 1e3 + 0.0)
}

const ON_PLATE: (f32, f32) = (1.0, 5.0);
const ON_POST: (f32, f32) = (7.5, 3.5);

#[test]
fn only_the_kept_bodys_face_picks_on_the_contact() {
    for mesh in [assembly(), part()] {
        let plate = cut(&mesh, 0.0, false);
        for at in [ON_PLATE, ON_POST] {
            assert_eq!(height(&mesh, plate, at, false), Some(0.0), "its top");
            assert_eq!(height(&mesh, plate, at, true), Some(-2.0), "its bottom");
        }
        let post = cut(&mesh, 0.0, true);
        assert_eq!(height(&mesh, post, ON_PLATE, false), None);
        assert_eq!(height(&mesh, post, ON_PLATE, true), None);
        assert_eq!(height(&mesh, post, ON_POST, false), Some(5.0));
        assert_eq!(height(&mesh, post, ON_POST, true), Some(0.0), "its foot");
    }
}

#[test]
fn a_cut_a_micrometer_into_the_plate_leaves_its_top() {
    let mesh = assembly();
    let above = cut(&mesh, -0.001, true);
    assert_eq!(height(&mesh, above, ON_PLATE, false), Some(0.0));
    let below = cut(&mesh, -0.001, false);
    assert_eq!(height(&mesh, below, ON_PLATE, false), None, "a cap");
}

#[test]
fn the_outline_on_the_contact_is_that_of_the_kept_body() {
    let length = |mesh: &RichMesh, clip: &Clip| -> f32 {
        let outline = cut_outline(mesh, clip);
        outline.iter().map(|[a, b]| a.distance(*b)).sum()
    };
    for mesh in [assembly(), part()] {
        let plate = length(&mesh, &cut(&mesh, 0.0, false));
        assert!((plate - 32.0).abs() < 0.1, "{plate}");
        let post = length(&mesh, &cut(&mesh, 0.0, true));
        assert!((post - 2.0 * std::f32::consts::TAU).abs() < 0.1, "{post}");
    }
}

#[test]
fn an_edge_on_the_contact_picks_when_its_body_is_kept() {
    use modeling_workspace::viewport::camera::{Camera, Projection, StandardView};
    use modeling_workspace::viewport::picking::pick;
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 800.0));
    for mesh in [assembly(), part()] {
        for (view, z) in [(StandardView::Top, 30.0), (StandardView::Bottom, -30.0)] {
            let (yaw, pitch) = view.yaw_pitch();
            // 10 mm across the 800 px of the view, the middle of an edge of the plate at its center.
            let camera = Camera {
                pos: Vec3::new(5.0, 0.0, z),
                yaw,
                pitch,
                aspect: 1.0,
                projection: Projection::Orthographic { height: 10.0 },
                ..Camera::default()
            };
            let hit = |flip| {
                let center = iced::Point::new(400.0, 400.0);
                pick(&mesh, &camera, center, bounds, cut(&mesh, 0.0, flip))
            };
            let kept = hit(false).expect("an edge of the plate");
            assert_eq!(kept.kind, SubshapeKind::Edge);
            assert!(hit(true).is_none(), "the plate is cut away");
        }
    }
}
