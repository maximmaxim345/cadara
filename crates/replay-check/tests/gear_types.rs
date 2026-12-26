//! The teeth of rings and racks have the bits recorded natively on every platform and on the web,
//! and a gear turns in every ring and along every rack without an overlap and with the play asked
//! for.
//!
//! Saved rings and racks build from these outlines (`docs/specs/gear.md`), so
//! `data/gear-type-outlines.txt` never changes. A native run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p replay-check --test gear_types`) writes it and then
//! fails, so a recording run never passes.

// Pairs are checked with the platform's math, whose rounding is far below what the checks allow.
#![allow(clippy::disallowed_methods)]

use modeling_module::gear_ring::RingTooth;
use modeling_module::gear_tooth::{GearTooth, OutlineCurve};
use modeling_module::operation::gear::{Gear, GearType};
use std::f64::consts::{PI, TAU};
use wasm_bindgen_test::wasm_bindgen_test;

const PLAY: f64 = 0.4;
/// Half the play, with what rounding and the 5 mm chords between checked points leave.
const SIDE: std::ops::Range<f64> = PLAY / 2.0 - 1e-6..PLAY / 2.0 + 0.02;

/// 20 rings and 20 racks over the whole range of teeth and modules, with and without play and turn.
fn recorded() -> impl Iterator<Item = Gear> {
    const SIZES: [(f64, f64, f64); 4] = [
        (2.0, 0.4, 0.0),
        (0.5, 0.1, 0.3),
        (1.25, 0.0, -1.7),
        (20.0, 2.0, 4.0),
    ];
    let rings = [20, 21, 40, 101, 200].map(|teeth| (GearType::Ring, teeth));
    let racks = [8, 9, 40, 101, 200].map(|teeth| (GearType::Rack, teeth));
    rings.into_iter().chain(racks).flat_map(|(kind, teeth)| {
        SIZES.into_iter().map(move |(module, play, turn)| Gear {
            kind,
            teeth,
            module,
            play,
            turn,
            ..Gear::default()
        })
    })
}

fn outline(gear: &Gear) -> Vec<OutlineCurve> {
    match gear.kind {
        GearType::Outside => gear.tooth().outline(gear.turn).into_flattened(),
        GearType::Ring => gear.ring_tooth().outline(gear.turn).into_flattened(),
        GearType::Rack => gear.rack_tooth().outline(gear.back, gear.turn),
    }
}

/// The outline of `gear` as a hash of the bits of all its numbers.
fn bits(gear: &Gear) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |number: f64| {
        for byte in number.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for curve in outline(gear) {
        match curve {
            OutlineCurve::Spline(pieces) => {
                for (points, span) in pieces {
                    points.into_iter().flatten().for_each(&mut add);
                    add(span);
                }
            }
            OutlineCurve::Arc(points) => points.into_iter().flatten().for_each(&mut add),
            OutlineCurve::Line(points) => points.into_iter().flatten().for_each(&mut add),
        }
    }
    format!(
        "{:?} teeth {} module {} play {} turn {}: outline {hash:016x}",
        gear.kind, gear.teeth, gear.module, gear.play, gear.turn
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn outlines_have_the_recorded_bits() {
    let now: Vec<String> = recorded().map(|gear| bits(&gear)).collect();
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/gear-type-outlines.txt"
        );
        std::fs::write(path, now.join("\n") + "\n").expect("the record is writable");
        panic!("Wrote gear-type-outlines.txt, run again without CADARA_RECORD to check it.");
    }
    let recorded: Vec<&str> = include_str!("data/gear-type-outlines.txt")
        .lines()
        .collect();
    assert_eq!(now, recorded);
}

/// Points around the first tooth of a gear, as radius and angle.
fn tooth_points(tooth: &GearTooth) -> Vec<(f64, f64)> {
    const STEPS: u32 = 4;
    let outline = tooth.outline(0.0);
    let mut points = Vec::new();
    for curve in outline[0].iter().chain(&outline[1][..1]) {
        match curve {
            OutlineCurve::Spline(pieces) => {
                for ([a, b, c, d], _) in pieces {
                    points.extend((0..=STEPS).map(|k| {
                        let t = f64::from(k) / f64::from(STEPS);
                        let s = 1.0 - t;
                        [0, 1].map(|k| {
                            s * s * s * a[k]
                                + 3.0 * s * s * t * b[k]
                                + 3.0 * s * t * t * c[k]
                                + t * t * t * d[k]
                        })
                    }));
                }
            }
            OutlineCurve::Arc(ends) => points.extend(ends),
            OutlineCurve::Line(_) => panic!("a gear has no straight edges"),
        }
    }
    let polar = |[x, y]: [f64; 2]| (x.hypot(y), y.atan2(x));
    points.into_iter().map(polar).collect()
}

/// The least room a gear has to either side along the pitch circle and at its tips, over a whole pitch.
#[derive(Debug)]
struct Room {
    below: f64,
    above: f64,
    tips: f64,
}

/// Turns the partner of `first` through a pitch while `first` moves along, and measures the room
/// between them. `half_tooth` gives where a point at x and y lies from the middle of the nearest
/// tooth of `first`, half that tooth and how deep it lies above the bottom of the gap, all in mm
/// along the pitch circle, `None` past the tips.
fn room(
    first: &Gear,
    teeth: u32,
    points: &[(f64, f64)],
    steps: u32,
    half_tooth: impl Fn(&Gear, [f64; 2]) -> Option<[f64; 3]>,
) -> Room {
    let pitch = TAU / f64::from(teeth);
    let mut room = Room {
        below: f64::INFINITY,
        above: f64::INFINITY,
        tips: f64::INFINITY,
    };
    for step in 0..steps {
        let part = f64::from(step) / f64::from(steps);
        let moved = Gear {
            turn: TAU / f64::from(first.teeth) * part,
            ..first.clone()
        };
        // A rack slides where a ring turns.
        let (place, slide) = match first.kind {
            GearType::Rack => (first.partner(teeth), first.rack_tooth().pitch() * part),
            _ => (moved.partner(teeth), 0.0),
        };
        for n in 0..teeth {
            for (radius, angle) in points {
                let (sin, cos) = (angle
                    + place.turn
                    + f64::from(n) * pitch
                    + slide / place_radius(first, teeth))
                .sin_cos();
                let at = match first.kind {
                    GearType::Rack => [radius * cos - slide, place.distance + radius * sin],
                    _ => [place.distance + radius * cos, radius * sin],
                };
                let Some([off, half, tips]) = half_tooth(&moved, at) else {
                    continue;
                };
                room.tips = room.tips.min(tips);
                if off < 0.0 {
                    room.below = room.below.min(-off - half);
                } else {
                    room.above = room.above.min(off - half);
                }
            }
        }
    }
    room
}

fn place_radius(gear: &Gear, teeth: u32) -> f64 {
    gear.module * f64::from(teeth) / 2.0
}

/// How far `x` lies from the nearest whole number of `pitch`.
fn off(x: f64, pitch: f64) -> f64 {
    x - pitch * (x / pitch).round()
}

fn check(first: &Gear, teeth: u32, room: &Room) {
    let name = format!("{:?} {} and {teeth}: {room:?}", first.kind, first.teeth);
    assert!(
        SIDE.contains(&room.below) && SIDE.contains(&room.above),
        "{name}"
    );
    assert!(room.tips > 0.25 * first.module - 1e-6, "{name}");
}

fn check_rings(rings: impl Iterator<Item = u32>) {
    for teeth in rings {
        let ring = Gear {
            kind: GearType::Ring,
            teeth,
            play: PLAY,
            ..Gear::default()
        };
        let most = teeth - RingTooth::FEWER_INSIDE;
        let scattered = 8 + teeth * 89 % (most - 7);
        let radius = place_radius(&ring, teeth);
        for other in [8, most, most.midpoint(8), scattered] {
            let gear = Gear {
                teeth: other,
                ..Gear::default()
            };
            let tooth = ring.ring_tooth();
            let found = room(
                &ring,
                other,
                &tooth_points(&gear.tooth()),
                6,
                |ring, [x, y]| {
                    let from = x.hypot(y);
                    (from > tooth.tip_radius()).then(|| {
                        let off = off(y.atan2(x) - ring.turn, TAU / f64::from(teeth));
                        let half = tooth.half_angle(from);
                        [off * radius, half * radius, tooth.root_radius() - from]
                    })
                },
            );
            check(&ring, other, &found);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn gears_turn_in_small_rings_with_the_play_asked_for() {
    check_rings(RingTooth::FEWEST..90);
}

#[wasm_bindgen_test(unsupported = test)]
fn gears_turn_in_large_rings_with_the_play_asked_for() {
    check_rings((90..=Gear::MOST_TEETH).step_by(3));
}

#[wasm_bindgen_test(unsupported = test)]
fn gears_roll_along_racks_with_the_play_asked_for() {
    for teeth in Gear::FEWEST_TEETH..=Gear::MOST_TEETH {
        let rack = Gear {
            kind: GearType::Rack,
            teeth: 40 + teeth % 2,
            play: PLAY,
            ..Gear::default()
        };
        let gear = Gear {
            teeth,
            ..Gear::default()
        };
        let tooth = rack.rack_tooth();
        // Teeth stand on the middle of the bar when their number is odd.
        let first = if rack.teeth % 2 == 1 {
            0.0
        } else {
            tooth.pitch() / 2.0
        };
        let found = room(
            &rack,
            teeth,
            &tooth_points(&gear.tooth()),
            6,
            |_, [x, y]| {
                (y < tooth.tip()).then(|| {
                    [
                        off(x - first, tooth.pitch()),
                        tooth.half_width(y),
                        y - tooth.root(),
                    ]
                })
            },
        );
        check(&rack, teeth, &found);
    }
    assert!(
        (Gear {
            kind: GearType::Rack,
            ..Gear::default()
        }
        .size()
            - 40.0 * PI)
            .abs()
            < 1e-9
    );
}
