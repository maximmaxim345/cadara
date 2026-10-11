use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{Plane, PlaneFrame, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, Fingerprint, FragmentStart, GeometryKey, NameTag, RefSelector,
    RegionKey, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use nalgebra::Point3;
use uuid::Uuid;

mod common;
use common::{add, cube};

const IMAGE: u128 = 900;

fn image(plane: SketchPlane) -> ReferenceImage {
    ReferenceImage {
        image: project::AttachmentId::of(b"image"),
        pixels: [400, 200],
        plane,
        center: [0.0, 0.0],
        rotation_deg: 0.0,
        width: 2.0,
        flipped: false,
        opacity: 50.0,
    }
}

fn corners(pd: &PersistentData) -> [Point3<f64>; 4] {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (step, placed) = built.images.first().expect("the image step walked");
    assert_eq!(*step, Uuid::from_u128(IMAGE));
    placed.corners
}

fn assert_near(actual: Point3<f64>, expected: [f64; 3]) {
    assert!(
        (actual - Point3::from(expected)).norm() < 1e-9,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn placement_turns_and_mirrors_the_image_in_its_plane() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMAGE,
        ModelingOperation::ReferenceImage(ReferenceImage {
            center: [5.0, 0.0],
            rotation_deg: 90.0,
            flipped: true,
            ..image(SketchPlane::Offset {
                base: Plane::XY,
                distance: 3.0,
            })
        }),
    );
    // A quarter turn runs the 2 x 1 image's width along Y, the flip puts its left edge at +Y.
    let [bottom_left, bottom_right, top_right, top_left] = corners(&pd);
    assert_near(bottom_left, [5.5, 1.0, 3.0]);
    assert_near(bottom_right, [5.5, -1.0, 3.0]);
    assert_near(top_right, [4.5, -1.0, 3.0]);
    assert_near(top_left, [4.5, 1.0, 3.0]);
}

#[test]
fn image_on_a_face_follows_the_face() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let mut boundary: Vec<CurveFragmentKey> = (0..4u128)
        .map(|i| CurveFragmentKey {
            entity: Uuid::from_u128(110 + i),
            start: FragmentStart::Own,
        })
        .collect();
    boundary.sort_unstable();
    let top = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(2),
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeCap {
                region: RegionKey {
                    sketch: Uuid::from_u128(1),
                    boundary,
                    ordinal: 0,
                },
                side: CapSide::End,
            },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.5, 0.5, 1.0],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    add(
        &mut pd,
        IMAGE,
        ModelingOperation::ReferenceImage(image(SketchPlane::Face {
            reference: Box::new(top),
            frame_hint: PlaneFrame {
                origin_hint: [0.5, 0.5, 1.0],
                x_hint: [1.0, 0.0, 0.0],
            },
        })),
    );
    assert_near(corners(&pd)[0], [-0.5, 0.0, 1.0]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 3.0,
        })),
    });
    assert_near(corners(&pd)[0], [-0.5, 0.0, 3.0]);
}
