//! The teeth of a gear have the bits recorded natively on every platform and on the web, and a
//! pair of gears turns through a whole pitch without an overlap and with the play asked for.
//!
//! Saved gears build from this outline (`docs/specs/gear.md`), so `data/gear-outlines.txt` never
//! changes. A native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test gear`) writes it and then fails, so
//! a recording run never passes.

// Pairs are checked with the platform's math, whose rounding is far below what the checks allow.
#![allow(clippy::disallowed_methods)]

use modeling_module::gear_tooth::{GearTooth, OutlineCurve};
use modeling_module::operation::gear::Gear;
use modeling_module::operation::sketch::{PlaneFrame, ResolvedFrame};
use std::f64::consts::TAU;
use wasm_bindgen_test::wasm_bindgen_test;

const FEWEST: u32 = 8;
const MOST: u32 = 200;
/// The bits of frames on faces. Saved gears and sketches are placed by them, so they never change.
const FRAMES: [u64; 8] = [
    0xe601_1ca0_889c_7a38,
    0xed28_292c_53b2_e338,
    0x65de_7ca8_b812_3b78,
    0x650a_62f6_b821_7878,
    0xf3d8_ca5c_aca8_f784,
    0x23d0_455c_a704_171f,
    0x2e75_3e2d_870c_0011,
    0x3397_0dbb_9ecd_c333,
];

/// 40 gears over the whole range of teeth and modules, with and without play and turn.
fn recorded_gears() -> impl Iterator<Item = Gear> {
    const TEETH: [u32; 10] = [FEWEST, 9, 12, 16, 17, 18, 25, 40, 101, MOST];
    const SIZES: [(f64, f64, f64); 4] = [
        (2.0, 0.4, 0.0),
        (0.5, 0.1, 0.3),
        (1.25, 0.0, -1.7),
        (20.0, 2.0, 4.0),
    ];
    TEETH.into_iter().flat_map(|teeth| {
        SIZES.into_iter().map(move |(module, play, turn)| Gear {
            teeth,
            module,
            play,
            turn,
            ..Gear::default()
        })
    })
}

/// A hash of the bits of `numbers`.
fn hash(numbers: impl IntoIterator<Item = f64>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in numbers.into_iter().flat_map(|n| n.to_bits().to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The outline of `gear` as a hash of the bits of all its numbers, and the bits of its tips' width.
fn bits(gear: &Gear) -> String {
    let tooth = gear.tooth();
    let mut numbers = Vec::new();
    for curve in tooth.outline(gear.turn).iter().flatten() {
        match curve {
            OutlineCurve::Spline(pieces) => {
                for (points, span) in pieces {
                    numbers.extend(points.iter().flatten());
                    numbers.push(*span);
                }
            }
            OutlineCurve::Arc(points) => numbers.extend(points.iter().flatten()),
            OutlineCurve::Line(points) => numbers.extend(points.iter().flatten()),
        }
    }
    let hash = hash(numbers);
    format!(
        "teeth {} module {} play {} turn {}: outline {hash:016x} tip {:016x}",
        gear.teeth,
        gear.module,
        gear.play,
        gear.turn,
        tooth.tip_width().to_bits()
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn outlines_have_the_recorded_bits() {
    let now: Vec<String> = recorded_gears().map(|gear| bits(&gear)).collect();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gear-outlines.txt");
        std::fs::write(path, now.join("\n") + "\n").expect("the record is writable");
        panic!("Wrote gear-outlines.txt, run again without CADARA_RECORD to check it.");
    }
    let recorded: Vec<&str> = include_str!("data/gear-outlines.txt").lines().collect();
    assert_eq!(now, recorded);
}

/// The first tooth of a gear on a face or a round edge points along the X of this frame.
#[wasm_bindgen_test(unsupported = test)]
fn frames_on_faces_have_the_recorded_bits() {
    let normals = [
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [3.0, 0.0, 2.0],
        [0.1, -0.7, 0.3],
        [1e-7, -2e-7, 1.0],
        [-1e-5, 3e-5, 0.7],
    ];
    let center = [12.3, -4.56, 7.89];
    let now = normals.map(|normal| {
        let hint = PlaneFrame::new(center, [1.0, 0.0, 0.0]);
        let frame = ResolvedFrame::on_plane(center.into(), normal.into(), &hint);
        assert_eq!([frame.origin.x, frame.origin.y, frame.origin.z], center);
        let axes = [frame.x_axis, frame.y_axis, frame.normal];
        hash(axes.iter().flat_map(|axis| [axis.x, axis.y, axis.z]))
    });
    assert_eq!(now, FRAMES, "{now:#018x?}");
}

/// Points along the first tooth and the roots on both sides of it, as radius and angle.
fn tooth_points(tooth: &GearTooth) -> Vec<(f64, f64)> {
    const STEPS: u32 = 4;
    let outline = tooth.outline(0.0);
    let on = |[a, b, c, d]: [[f64; 2]; 4], t: f64| {
        let s = 1.0 - t;
        [0, 1].map(|k| {
            s * s * s * a[k] + 3.0 * s * s * t * b[k] + 3.0 * s * t * t * c[k] + t * t * t * d[k]
        })
    };
    let [root, right, tip, left] = &outline[0];
    let mut points = Vec::new();
    for curve in [root, right, left, &outline[1][0]] {
        let OutlineCurve::Spline(pieces) = curve else {
            panic!("sides and roots are splines");
        };
        for (piece, _) in pieces {
            points.extend((0..=STEPS).map(|k| on(*piece, f64::from(k) / f64::from(STEPS))));
        }
    }
    let OutlineCurve::Arc(ends) = tip else {
        panic!("tips are arcs");
    };
    points.extend(ends);
    points
        .into_iter()
        .map(|[x, y]| (x.hypot(y), y.atan2(x)))
        .collect()
}

/// The play of a pair along the pitch circle, from one flank to the other, and the air at the
/// tips of the first gear, each the least over a whole pitch.
struct Pair {
    below: f64,
    above: f64,
    air: f64,
}

/// Turns `first` through a pitch, with a second gear of `teeth` teeth where the calculator puts it.
fn turn_pair(first: &Gear, points: &[(f64, f64)], teeth: u32, steps: u32) -> Pair {
    let second = Gear {
        teeth,
        ..first.clone()
    };
    let (tooth, other) = (first.tooth(), second.tooth());
    let (pitch, other_pitch) = (TAU / f64::from(first.teeth), TAU / f64::from(teeth));
    // As many teeth to either side as reach into the second gear's tips, up to half a turn.
    let depth = first.partner(teeth).distance - other.tip_radius();
    let across = (tooth.tip_radius().powi(2) - depth.max(0.0).powi(2)).sqrt();
    let reach = (across.atan2(depth) / pitch).ceil() + 1.0;
    #[allow(clippy::cast_possible_truncation)]
    let reach = reach.min(f64::from(first.teeth) / 2.0) as i32;
    let mut pair = Pair {
        below: f64::INFINITY,
        above: f64::INFINITY,
        air: f64::INFINITY,
    };
    for step in 0..steps {
        let turn = pitch * f64::from(step) / f64::from(steps);
        let place = Gear {
            turn,
            ..first.clone()
        }
        .partner(teeth);
        for n in -reach..=reach {
            for (radius, angle) in points {
                let (sin, cos) = (angle + turn + f64::from(n) * pitch).sin_cos();
                let (x, y) = (radius * cos - place.distance, radius * sin);
                let from_other = x.hypot(y);
                if from_other >= other.tip_radius() {
                    continue;
                }
                // How far the point lies from the middle of the second gear's nearest gap.
                let off = y.atan2(x) - place.turn - other_pitch / 2.0;
                let off = off - other_pitch * (off / other_pitch).round();
                let gap = other_pitch / 2.0 - other.half_angle(from_other);
                pair.below = pair.below.min((gap + off) * other.pitch_radius());
                pair.above = pair.above.min((gap - off) * other.pitch_radius());
                pair.air = pair.air.min(from_other - other.root_radius());
            }
        }
    }
    pair
}

/// Pairs of every number of teeth of `teeth`, each with the fewest, as many, 40 and the most
/// teeth and with a number that runs through all others.
fn check_pairs(teeth: impl Iterator<Item = u32>) {
    const PLAY: f64 = 0.4;
    for teeth in teeth {
        let gear = Gear {
            teeth,
            play: PLAY,
            ..Gear::default()
        };
        let points = tooth_points(&gear.tooth());
        let scattered = FEWEST + teeth * 89 % (MOST - FEWEST + 1);
        for other in [FEWEST, teeth, 40, MOST, scattered] {
            let pair = turn_pair(&gear, &points, other, 12);
            // Few teeth let go of each other for a moment, which leaves a little more.
            let expected = PLAY / 2.0 - 1e-6..PLAY / 2.0 + 0.02;
            assert!(
                expected.contains(&pair.below) && expected.contains(&pair.above),
                "{teeth} and {other} teeth have {} and {} mm of play to the sides",
                pair.below,
                pair.above
            );
            assert!(
                pair.air > 0.25 * gear.module - 1e-6,
                "{teeth} and {other} teeth leave {} mm at the tips",
                pair.air
            );
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn small_gears_turn_with_the_play_asked_for() {
    check_pairs(FEWEST..72);
}

#[wasm_bindgen_test(unsupported = test)]
fn middle_gears_turn_with_the_play_asked_for() {
    check_pairs(72..136);
}

#[wasm_bindgen_test(unsupported = test)]
fn large_gears_turn_with_the_play_asked_for() {
    check_pairs(136..=MOST);
}
