//! A linkage drag gives the same bits on every platform, as recorded here natively.

use assembly_module::mechanism::{Ball, Closing, Link, Mechanism, Memory, On, Pull, Unknown};
use assembly_module::swing::{BallTurn, Swing};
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

/// A turn whose numbers are exact, so all platforms start from the same bits.
const fn third() -> UnitQuaternion<f64> {
    UnitQuaternion::new_unchecked(Quaternion::new(0.5, 0.5, -0.5, 0.5))
}

#[wasm_bindgen_test(unsupported = test)]
fn a_drag_through_a_loop_gives_the_recorded_bits() {
    wasm_libc::init();
    let tilt = Isometry3::from_parts(Translation3::new(12.0, -40.0, 7.5), third());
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

/// Tilt, direction and angle of the rod's foot, then of its head, at each corner of the way, as
/// bits. The last corner is past the most the foot tilts.
const RECORDED_ROD: [[u64; 6]; 3] = [
    [
        0x4031_8b25_720a_5614,
        0x405c_bfd1_c14b_f1e0,
        0x402a_3fb8_db57_e282,
        0x4031_8b25_720a_5615,
        0x405c_bfd1_c14b_f1de,
        0x402a_3fb8_db57_e278,
    ],
    [
        0x4039_1404_f3cf_ec17,
        0x405f_784d_9f40_3f3f,
        0x4032_a11e_96b5_be93,
        0x4039_1404_f3cf_ec17,
        0x405f_784d_9f40_3f3f,
        0x4032_a11e_96b5_be90,
    ],
    [
        0x4045_7c65_15b6_fa30,
        0x4063_14d0_f66e_b2fa,
        0x403e_fe4b_b149_052a,
        0x4045_7c65_15b6_fa2d,
        0x4063_14d0_f66e_b2fa,
        0x403e_fe4b_b149_0526,
    ],
];

#[wasm_bindgen_test(unsupported = test)]
fn a_rod_with_a_ball_at_each_end_gives_the_recorded_bits() {
    wasm_libc::init();
    let tilt = Isometry3::from_parts(Translation3::new(12.0, -40.0, 7.5), third());
    let at = |x: f64, y: f64, z: f64| tilt * Isometry3::translation(x, y, z);
    let slide = |parent, along: UnitQuaternion<f64>| Link {
        parent,
        before: tilt * along,
        after: along.inverse() * tilt.inverse(),
    };
    let unknown = |on, turns| Unknown {
        on,
        turns,
        range: [f64::NEG_INFINITY, f64::INFINITY],
        held: false,
    };
    // A rod from the origin to a block that slides 80 mm above it, 60 mm aside.
    let ball = |first, most_tilt: f64| Ball {
        unknowns: [first, first + 1, first + 2],
        start: UnitQuaternion::identity(),
        reversed: false,
        most_tilt,
        angles: [-1.0, 1.0],
        angle: 0.0,
    };
    let rod = Mechanism::new(
        vec![
            Link {
                parent: 0,
                before: at(0.0, 0.0, 0.0),
                after: at(0.0, 0.0, 0.0).inverse(),
            },
            // Z onto Y, then Z onto X.
            slide(0, third()),
            slide(2, third().inverse()),
        ],
        vec![
            unknown(On::Link(0), true),
            unknown(On::Link(0), true),
            unknown(On::Link(0), true),
            unknown(On::Link(1), false),
            unknown(On::Link(2), false),
            unknown(On::Closing(0), true),
            unknown(On::Closing(0), true),
            unknown(On::Closing(0), true),
        ],
        vec![Closing {
            bodies: [1, 3],
            frames: [at(60.0, 0.0, 80.0), at(60.0, 0.0, 80.0)],
        }],
        100.0,
    )
    .with_balls(vec![ball(0, 0.75), ball(5, 3.0)]);

    let mut values = vec![0.0; 8];
    let mut memory = Memory::default();
    let mut corners = Vec::new();
    let mut turns = [BallTurn::default(); 2];
    for [x, y] in [[48.0, 36.0], [36.0, 48.0], [-60.0, 0.0]] {
        for _ in 0..4 {
            let pull = Pull {
                body: 3,
                point: tilt * Point3::new(60.0, 0.0, 80.0),
                eye: tilt * Point3::new(x, y, 300.0),
                along: tilt.rotation * -Vector3::z(),
            };
            values = rod.pull(&values, &pull, &mut memory);
        }
        assert!(rod.apart(&values) < 1e-8);
        for (turn, ball) in turns.iter_mut().zip(rod.balls()) {
            *turn = BallTurn::near(&ball.turn(&values), turn);
        }
        let end = tilt.inverse() * rod.poses(&values)[3] * tilt * Point3::new(60.0, 0.0, 80.0);
        corners.push((end, turns));
    }
    let reached = [[48.0, 36.0], [36.0, 48.0]];
    for ((end, _), [x, y]) in corners.iter().zip(reached) {
        assert!((end - Point3::new(x, y, 80.0)).norm() < 1e-6, "{end:?}");
    }
    let held = corners[2].1[0].swing.tilt_deg;
    assert!((held - 0.75f64.to_degrees()).abs() < 0.1, "{held}");
    let bits: Vec<[u64; 6]> = corners.iter().map(|(_, turns)| ball_bits(turns)).collect();

    assert_eq!(bits, RECORDED_ROD, "{corners:?}");
}

fn ball_bits(turns: &[BallTurn; 2]) -> [u64; 6] {
    let [a, b] = turns.map(|turn| {
        [
            turn.swing.tilt_deg.to_bits(),
            turn.swing.direction_deg.to_bits(),
            turn.angle_deg.to_bits(),
        ]
    });
    [a[0], a[1], a[2], b[0], b[1], b[2]]
}

/// Tilt, direction and angle a free roll and one along the most tilt end at, as bits.
const RECORDED_ROLLS: [u64; 6] = [
    0x4059_7934_1f28_d88f,
    0x4034_2241_e8b1_e121,
    0x407a_9151_96bb_6b40,
    0x4039_0000_0000_0000,
    0x4002_d3ba_667e_d11f,
    0x4079_3eef_ee70_4d9c,
];

#[wasm_bindgen_test(unsupported = test)]
fn a_rolled_ball_gives_the_recorded_bits() {
    wasm_libc::init();
    let start = BallTurn {
        swing: Swing {
            tilt_deg: 20.0,
            direction_deg: 100.0,
        },
        angle_deg: 400.0,
    };
    // 106 degrees about Y.
    let by = UnitQuaternion::new_unchecked(Quaternion::new(0.6, 0.0, 0.8, 0.0));
    let ends = [180.0, 25.0].map(|most| start.rolled(&by, most));
    assert_eq!(ends[1].swing.tilt_deg, 25.0);

    assert_eq!(ball_bits(&ends), RECORDED_ROLLS, "{ends:?}");
}
