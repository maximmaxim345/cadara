//! A drilled Hole whose End face an earlier step split into pieces.

use modeling_module::body::BodyId;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::{Drill, Hole, HoleTip};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::placement::Placement;
use modeling_module::step_error::HoleError;
use modeling_module::topo::name::TopoRef;
use occara::shape::{Shape, SurfaceType};
use std::f64::consts::PI;

mod common;
use common::add;
use common::split::{
    assert_silent, assert_volumes, before_picking, block, create, cut, cut_box, disc, tops, CUT,
    PICKING, SECOND_CUT,
};

const TIPS: [HoleTip; 2] = [
    HoleTip::Flat,
    HoleTip::Angle {
        angle: Hole::DRILL_TIP_ANGLE,
    },
];

/// Holes of 4 across drilled up from the ground at each x of `centers`, to `end`.
fn drill_up(pd: &mut PersistentData, centers: &[f64], tip: HoleTip, end: TopoRef) {
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: centers.iter().map(|x| Point2D::new(*x, 0.0)).collect(),
        extent: ExtrudeExtent::UpToFace(Box::new(end)),
        drill: Some(Drill {
            tip,
            flipped: true,
            oriented: true,
            both_ways: false,
        }),
        ..Hole::new(4.0)
    };
    add(pd, PICKING, ModelingOperation::Hole(hole));
}

#[test]
fn a_hole_ends_on_the_plane_of_a_flat_face_in_pieces() {
    for tip in TIPS {
        let mut pd = block();
        let top = tops(&pd.build()).remove(0);
        drill_up(&mut pd, &[-30.0, 12.0], tip, top);
        let bore = PI * 4.0;
        assert_volumes(&pd.build(), &[67500.0 - 2.0 * 15.0 * bore]);
        cut(&mut pd, CUT, (5.0, 20.0), Some(8.0));
        assert_eq!(tops(&pd.build()).len(), 2);
        let built = pd.build();
        assert_silent(&built);
        // The second hole opens into the slot, whose floor lies 7 above the ground.
        assert_volumes(&built, &[61500.0 - (15.0 + 7.0) * bore]);
    }
}

#[test]
fn a_hole_to_pieces_on_different_planes_fails() {
    for tip in TIPS {
        let mut pd = block();
        let top = tops(&pd.build()).remove(0);
        drill_up(&mut pd, &[-30.0], tip, top);
        // The slot leaves two pieces alike on the front part. The strip behind holds a third one and moves up.
        cut_box(&mut pd, CUT, (-10.0, -40.0), (0.0, 24.0), Some(8.0));
        cut_box(&mut pd, SECOND_CUT, (-60.0, 22.0), (60.0, 26.0), None);
        let parts = pd.build().bodies;
        assert_eq!(parts.len(), 2);
        let strip = parts
            .iter()
            .min_by(|a, b| a.shape.volume().total_cmp(&b.shape.volume()))
            .map(|part| part.id.clone())
            .expect("the cut leaves two parts");
        assert_silent(&pd.build());
        move_up(&mut pd, strip);
        let built = pd.build();
        assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
        assert_eq!(built.errors[0].error, HoleError::MissingEndFace.into());
    }
}

#[test]
fn a_hole_past_a_curved_face_fails_whole_and_in_pieces() {
    let mut pd = disc();
    let built = pd.build();
    let side = built
        .shape
        .faces()
        .find(|face| matches!(face.surface_type(), Some(SurfaceType::Cylinder { .. })))
        .and_then(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .expect("the disc has a round side");
    drill_up(&mut pd, &[0.0], HoleTip::Flat, side);
    let error = |pd: &PersistentData| {
        let errors = pd.build().errors;
        assert_eq!(errors.len(), 1, "{errors:?}");
        errors[0].error.clone()
    };
    assert_eq!(error(&pd), HoleError::NeverMeetsEndFace.into());
    cut_box(&mut pd, CUT, (-2.0, 12.0), (2.0, 40.0), None);
    cut_box(&mut pd, SECOND_CUT, (-2.0, -40.0), (2.0, -12.0), None);
    assert_eq!(error(&pd), HoleError::MissingEndFace.into());
}

fn move_up(pd: &mut PersistentData, body: BodyId) {
    let up = MoveBody {
        body: Some(body),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0, 0.0, 5.0],
            ..Placement::default()
        },
        align: None,
    };
    let before = before_picking(pd);
    create(pd, 40, before, ModelingOperation::Move(up));
}
