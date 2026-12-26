//! `placement` gives back the rotation it reads, also with the X axis up or down.

use modeling_module::occurrence::{isometry, placement, rotation_deg};
use modeling_module::placement::Placement;
use nalgebra::{Isometry3, Rotation3, Translation3, UnitQuaternion, Vector3};

fn turn(axis: usize, degrees: f64) -> UnitQuaternion<f64> {
    UnitQuaternion::from_axis_angle(&Vector3::ith_axis(axis), degrees.to_radians())
}

/// The angle in radians between `rotation` and the one its angles make.
fn error(rotation: &UnitQuaternion<f64>) -> f64 {
    let rotation_deg = rotation_deg(rotation);
    let read = Placement {
        translation: [0.0; 3],
        rotation_deg,
    };
    isometry(&read).rotation.angle_to(rotation)
}

#[test]
fn an_upright_x_axis_keeps_every_whole_degree() {
    for y in [-90.0, 90.0, 270.0] {
        for degrees in (0..360).map(f64::from) {
            let about_itself = turn(1, y) * turn(0, degrees);
            let around_z = turn(2, degrees) * turn(1, y);
            let rounded = around_z
                .to_rotation_matrix()
                .matrix()
                .map(|entry| (entry * 1e15).round() / 1e15);
            let as_a_file_holds_it =
                UnitQuaternion::from_rotation_matrix(&Rotation3::from_matrix_unchecked(rounded));
            for rotation in [about_itself, around_z, as_a_file_holds_it] {
                assert!(error(&rotation) < 1e-12, "{y} and {degrees} degrees");
                let [_, y, z] = rotation_deg(&rotation);
                assert_eq!((y.abs(), z), (90.0, 0.0));
            }
        }
    }
}

#[test]
fn an_x_axis_almost_upright_keeps_its_lean() {
    for lean in [1e-9, 0.9e-8, 1.1e-8, 1e-7, 1e-6, 1e-4_f64] {
        for degrees in (0..360).map(f64::from) {
            for y in [90.0 - lean.to_degrees(), lean.to_degrees() - 90.0] {
                let rotation = turn(2, 17.0) * turn(1, y) * turn(0, degrees);
                assert!(error(&rotation) < 3e-8, "{lean} at {degrees} degrees");
            }
        }
    }
}

#[test]
fn any_other_rotation_reads_as_nalgebra_reads_it() {
    for x in (-170..=180).step_by(25).map(f64::from) {
        for y in (-85..=85).step_by(17).map(f64::from) {
            for z in (-170..=180).step_by(35).map(f64::from) {
                let rotation = turn(2, z) * turn(1, y) * turn(0, x);
                let nalgebra: [f64; 3] = rotation.euler_angles().into();
                assert_eq!(rotation_deg(&rotation), nalgebra.map(f64::to_degrees));
                assert!(error(&rotation) < 1e-12);
            }
        }
    }
}

#[test]
fn a_placement_goes_through_its_isometry_and_back() {
    let at = Isometry3::from_parts(Translation3::new(1.0, -2.0, 3.0), turn(1, 90.0));
    assert_eq!(
        placement(&at),
        Placement {
            translation: [1.0, -2.0, 3.0],
            rotation_deg: [0.0, 90.0, 0.0],
        }
    );
}
