//! A linkage drag and a loop that closes give the same bits on every platform, as recorded here
//! natively.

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

/// The values at which five bars in one line fold to close their loop, those with the first one
/// turned and those where a limit stops it, as bits.
const CLOSED: [[u64; 6]; 3] = [
    [
        0x3ff0_5801_24de_689f,
        0x3fb2_b17b_8b66_c179,
        0xbff4_0000_0000_0000,
        0xbff4_0000_0000_0000,
        0xbff1_797d_24dc_07c7,
        0xc003_fb32_23a3_9989,
    ],
    [
        0x3ff3_3333_3333_3333,
        0xbfbb_ab16_d33f_835c,
        0xbff4_0000_0000_0000,
        0xbff2_a820_9677_4e35,
        0xbff0_d7ae_5926_680d,
        0xc003_03a6_94cf_3da2,
    ],
    [
        0x3feb_a6e8_a3fa_a860,
        0x3fc6_1702_e7a7_4dd2,
        0xbff4_0000_0000_0000,
        0xbff4_0000_0000_0000,
        0xbff3_ffe3_1c60_a341,
        0xc005_b4c7_36b7_32ab,
    ],
];

#[wasm_bindgen_test(unsupported = test)]
fn a_loop_that_closes_gives_the_recorded_bits() {
    wasm_libc::init();
    let pin = |x: f64, y: f64| Isometry3::translation(x, y, 0.0);
    let unknown = |on| Unknown {
        on,
        turns: true,
        range: [-1.25, 1.25],
        held: false,
    };
    let links = (0_u8..5).map(|i| {
        let at = pin(30.0 * f64::from(i), 0.0);
        Link {
            parent: usize::from(i),
            before: at,
            after: at.inverse(),
        }
    });
    let bars = Mechanism::new(
        links.collect(),
        (0..5)
            .map(On::Link)
            .chain([On::Closing(0)])
            .map(unknown)
            .map(|unknown| Unknown {
                range: match unknown.on {
                    On::Closing(_) => [f64::NEG_INFINITY, f64::INFINITY],
                    On::Link(_) => unknown.range,
                },
                ..unknown
            })
            .collect(),
        vec![Closing {
            bodies: [5, 0],
            frames: [pin(150.0, 0.0), pin(40.0, 0.0)],
        }],
        150.0,
    );

    // Bars in one line fold, then the first one turned takes the others along, as far as the
    // limit of another one lets them.
    let straight = [0.0; 6];
    let folded = bars.closed(&straight, &[], &[], 8);
    let folded = folded.expect("the bars reach the end");
    let mut unknowns = bars.unknowns().to_vec();
    unknowns[0].held = true;
    let held = bars.with_unknowns(unknowns);
    let mut to = folded.clone();
    to[0] = 1.2;
    let turned = held.settle(&folded, &to).expect("the others follow");
    to[0] = 0.5;
    let stopped = held.reach(&folded, &to);

    for (values, recorded) in [&folded, &turned, &stopped].into_iter().zip(CLOSED) {
        assert!(held.apart(values) < 1e-8);
        let bits: Vec<u64> = values.iter().map(|value| value.to_bits()).collect();
        assert_eq!(bits, recorded, "{values:?} {bits:#x?}");
    }
}
