//! Lofts whose centerline is a closed circle.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::loft::{Loft, LoftEnd};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{ProfileError, WalkError};
use nalgebra::Point3;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const RING: f64 = 20.0;
const CENTERLINE: u128 = 500;
const LOFT: u128 = 600;

fn circle_sketch(plane: SketchPlane, base: u128, center: Point2D, radius: f64) -> Sketch {
    let center_id = Uuid::from_u128(base);
    Sketch {
        points: std::iter::once((
            center_id,
            SketchPoint {
                pos: center,
                fixed: false,
            },
        ))
        .collect(),
        entities: std::iter::once((
            Uuid::from_u128(base + 1),
            SketchEntity::Circle {
                center: center_id,
                radius,
            },
        ))
        .collect(),
        ..rect_sketch(plane, base, (0.0, 0.0), (1.0, 1.0))
    }
}

/// A loft through circles of `radii` spread evenly around a circle on XY that is its centerline.
fn ring(radii: &[f64]) -> BuiltModel {
    let mut pd = PersistentData::default();
    let angles: Vec<f64> = (0..radii.len())
        .map(|i| (360.0 * i as f64 / radii.len() as f64).to_radians())
        .collect();
    for (id, angle) in (1..).zip(&angles) {
        let datum = DatumPlane {
            base: SketchPlane::World(Plane::XZ),
            kind: DatumKind::Angle {
                axis: Some(Axis::world(WorldAxis::Z)),
                angle: *angle,
            },
            ..DatumPlane::default()
        };
        add(&mut pd, id, ModelingOperation::Datum(datum));
    }
    let planes = pd.build();
    let first = ResolvedFrame::world(Plane::XZ);
    for ((id, angle), radius) in (1..).zip(&angles).zip(radii) {
        let datum = Uuid::from_u128(id);
        let (_, frame) = planes
            .datum_frames
            .iter()
            .find(|(step, _)| *step == datum)
            .expect("every datum builds");
        let center = Point3::new(RING * angle.cos(), RING * angle.sin(), 0.0);
        // The first section lies on an origin plane as one drawn in the app does, so its circle starts elsewhere than the others.
        let (plane, frame) = if id == 1 {
            (SketchPlane::World(Plane::XZ), &first)
        } else {
            (SketchPlane::Datum(datum), frame)
        };
        let sketch = circle_sketch(plane, 1000 * id, frame.project(center), *radius);
        add(&mut pd, 100 + id, ModelingOperation::Sketch(sketch));
    }
    let origin = Point2D::new(0.0, 0.0);
    let around = circle_sketch(SketchPlane::World(Plane::XY), CENTERLINE, origin, RING);
    add(&mut pd, CENTERLINE, ModelingOperation::Sketch(around));
    let loft = Loft {
        owns_faces: false,
        points: Vec::new(),
        sections: (1..)
            .take(radii.len())
            .map(|id: u128| Uuid::from_u128(100 + id))
            .collect(),
        mode: ExtrudeMode::Add,
        centerline: CurveChain {
            sketch: Uuid::from_u128(CENTERLINE),
            curves: vec![Uuid::from_u128(CENTERLINE + 1)],
        },
        closed: false,
        follows_turns: false,
        start: LoftEnd::Free,
        end: LoftEnd::Free,
        makes_planes: false,
    };
    add(&mut pd, LOFT, ModelingOperation::Loft(loft));
    pd.build()
}

#[test]
fn a_broken_ring_fails_with_its_reason() {
    let refused = WalkError::Profile(ProfileError::LoftClosedCenterline);
    let mut failed = 0;
    // Rounding decides whether the kernel breaks one of these, the last gets no volume.
    for radii in [
        &[5.0, 3.0, 4.0, 6.0, 5.0, 3.0][..],
        &[3.0, 2.0, 6.0, 3.0, 2.0, 6.0],
        &[4.0, 7.0, 3.0, 10.0, 5.0, 7.0],
        &[6.0, 5.0, 5.0, 5.0, 5.0, 3.0],
        &[5.0, 3.0, 4.0, 6.0, 5.0, 3.0, 4.0, 5.0, 3.0, 4.0, 6.0, 5.0],
    ] {
        let built = ring(radii);
        if built.errors.is_empty() {
            assert!(built.shape.is_valid(), "{radii:?} is broken without a word");
        } else {
            assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
            assert_eq!(built.errors[0].error, refused, "{radii:?}");
            failed += 1;
        }
    }
    assert!(
        failed > 0,
        "no ring broke, so the kernel no longer does this"
    );
}

#[test]
fn a_sound_ring_still_builds() {
    for radii in [
        &[5.0, 5.0, 5.0][..],
        &[5.0, 3.0, 4.0],
        &[5.0, 5.0, 3.0, 4.0],
    ] {
        let built = ring(radii);
        assert!(built.errors.is_empty(), "{radii:?}: {:?}", built.errors);
        assert!(built.shape.is_valid(), "{radii:?}");
    }
    let torus = 2.0 * PI * RING * PI * 25.0;
    let volume = ring(&[5.0, 5.0, 5.0]).shape.volume();
    assert!((volume - torus).abs() < 1e-3 * torus, "{volume}");
}
