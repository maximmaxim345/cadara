//! A linkage drag gives the same bits on every platform, as recorded here natively.

use assembly_module::mechanism::{Closing, Link, Mechanism, Memory, On, Pull, Unknown};
use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use wasm_bindgen_test::wasm_bindgen_test;

/// The values of the four bar at each corner of the way, as bits. The second stops at a limit.
const RECORDED: [[u64; 4]; 4] = [
    [
        0x3fe3_5cb7_cc7a_3955,
        0xbfe7_d849_3c96_2151,
        0x3fd6_e85a_c926_e442,
        0xbfdf_df7d_a95e_b43c,
    ],
    [
        0x3ff0_9d62_ebd9_4144,
        0xbff4_0000_0000_0000,
        0x3fe5_9f28_0c37_9f64,
        0xbfec_6462_3485_1cde,
    ],
    [
        0x3fe3_52b9_e4bc_14d6,
        0xbfe7_cc75_eb10_8cda,
        0x3fd6_da93_fbe6_47c2,
        0xbfdf_ce0c_088f_37c4,
    ],
    [
        0xbc8c_13e9_f5d0_0000,
        0x3cb2_7e33_68bc_0000,
        0xbcb2_f1ff_0ab2_0000,
        0x3ca1_283e_4a28_0000,
    ],
];

#[wasm_bindgen_test(unsupported = test)]
fn a_drag_through_a_loop_gives_the_recorded_bits() {
    wasm_libc::init();
    // A turn whose numbers are exact, so all platforms start from the same bits.
    let tilt = Isometry3::from_parts(
        Translation3::new(12.0, -40.0, 7.5),
        UnitQuaternion::new_unchecked(Quaternion::new(0.5, 0.5, -0.5, 0.5)),
    );
    let pin = |x: f64, y: f64| tilt * Isometry3::translation(x, y, 0.0);
    let hinge = |parent, x, y| Link {
        parent,
        before: pin(x, y),
        after: pin(x, y).inverse(),
    };
    let unknown = |on| Unknown {
        on,
        turns: true,
        range: [-1.25, f64::INFINITY],
        held: false,
    };
    let four_bar = Mechanism::new(
        vec![
            hinge(0, 0.0, 0.0),
            hinge(1, 20.0, 35.0),
            hinge(0, 100.0, 0.0),
        ],
        vec![
            unknown(On::Link(0)),
            unknown(On::Link(1)),
            unknown(On::Link(2)),
            unknown(On::Closing(0)),
        ],
        vec![Closing {
            bodies: [2, 3],
            frames: [pin(95.0, 60.0), pin(95.0, 60.0)],
        }],
        100.0,
    );

    let mut values = vec![0.0; 4];
    let mut memory = Memory::default();
    let mut sides = Vec::new();
    let corners = [
        [55.0, 50.0],
        [30.0, 62.5],
        [10.0, 40.0],
        [40.0, 25.0],
        [55.0, 50.0],
    ];
    for side in corners.windows(2) {
        for step in 1..=32 {
            let t = f64::from(step) / 32.0;
            let to = [0, 1].map(|i| side[0][i] + (side[1][i] - side[0][i]) * t);
            let pull = Pull {
                body: 2,
                point: tilt * Point3::new(55.0, 50.0, 0.0),
                eye: tilt * Point3::new(to[0], to[1], 300.0),
                along: tilt.rotation * -Vector3::z(),
            };
            values = four_bar.pull(&values, &pull, &mut memory);
        }
        assert!(four_bar.apart(&values) < 1e-8);
        sides.push([values[0], values[1], values[2], values[3]]);
    }
    let bits: Vec<[u64; 4]> = sides.iter().map(|side| side.map(f64::to_bits)).collect();

    assert_eq!(bits, RECORDED, "{sides:?}");
}
