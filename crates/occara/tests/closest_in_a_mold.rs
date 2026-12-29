//! `Shape::closest` of lofts in their molds, evenly apart but for one tight spot at a random place.

use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Loft, Shape, Vertex, Wire};
use wasm_bindgen_test::*;

/// Numbers from 0 to 1, the same for the same seed.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let high = u32::try_from((z ^ (z >> 31)) >> 32).expect("half of the bits are left");
        f64::from(high) / f64::from(u32::MAX)
    }

    fn range(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the product is from 0 to `count`"
    )]
    fn below(&mut self, count: u8) -> u8 {
        (self.next() * f64::from(count)) as u8 % count
    }
}

/// A circle of a loft: its radius and its center.
type Section = (f64, [f64; 3]);

fn loft(sections: &[Section]) -> Shape {
    let wires: Vec<Wire> = sections
        .iter()
        .map(|&(radius, [x, y, z])| {
            let circle = Edge::circle(&Point::new(x, y, z), &Direction::z(), radius).unwrap();
            Wire::new(&[&circle]).unwrap()
        })
        .collect();
    let mut loft = Loft::new_solid();
    loft.add_wires(&wires.iter().collect::<Vec<_>>());
    loft.build().unwrap()
}

/// A block around the axis from just above `z` = 0 to just below `top`.
fn block(half: f64, top: f64) -> Shape {
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)]
        .map(|(x, y)| Point::new(x, y, 0.01));
    let sides: [Edge; 4] =
        std::array::from_fn(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap());
    Wire::new(&[&sides[0], &sides[1], &sides[2], &sides[3]])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, top - 0.02))
        .unwrap()
}

/// The faces of `shape`, since the kernel can take a point beside a solid for one inside it.
fn skin(shape: &Shape) -> Shape {
    let mut faces = Compound::builder();
    for face in shape.faces() {
        faces.add(&Shape::from_face(&face));
    }
    faces.build()
}

/// How far `point` is from `shape`, and its closest point.
fn project(point: [f64; 3], shape: &Shape) -> (f64, [f64; 3]) {
    let vertex = Vertex::from_point(&Point::new(point[0], point[1], point[2]));
    let found = Shape::from_vertex(&vertex).distance(shape).unwrap();
    (found.value, found.on_other)
}

/// The distance near `point`, found by going back and forth between the shapes.
fn distance_near(point: [f64; 3], a: &Shape, b: &Shape) -> f64 {
    let mut at = project(point, a).1;
    let mut best = f64::INFINITY;
    for turn in 0..60 {
        let (distance, next) = project(at, if turn % 2 == 0 { b } else { a });
        let settled = best - distance < 1e-5;
        best = best.min(distance);
        if turn > 4 && settled {
            break;
        }
        at = next;
    }
    best
}

/// The distance from 800 points all over `a`, refined from the closest eight.
fn distance_all_over(a: &Shape, b: &Shape) -> f64 {
    let mesh = a.deep_copy().unwrap().mesh_mapped(0.05).unwrap();
    let points = mesh.vertices();
    let mut found: Vec<(f64, [f64; 3])> = points
        .iter()
        .step_by((points.len() / 800).max(1))
        .map(|p| [p[0], p[1], p[2]])
        .map(|p| (project(p, b).0, p))
        .collect();
    found.sort_by(|x, y| x.0.total_cmp(&y.0));
    found
        .iter()
        .take(8)
        .map(|&(_, p)| distance_near(p, a, b))
        .fold(f64::INFINITY, f64::min)
}

/// Compares the search on lofts of 4 to `most_sections` circles with the distance at the tight
/// spot, and `all_over` the shapes.
fn check(seed: u64, most_sections: u8, all_over: bool) {
    let mut random = Random(seed);
    let count = 4 + random.below(most_sections - 3);
    let (radius, height) = (random.range(5.0, 40.0), random.range(5.0, 15.0));
    let plug: Vec<Section> = (0..count)
        .map(|i| {
            let mut off = || radius * random.range(-0.1, 0.1);
            let center = [off(), off(), f64::from(i) * height];
            (radius + 2.0 * off(), center)
        })
        .collect();
    let gap = random.range(0.05, 0.4);
    let mut mold: Vec<Section> = plug.iter().map(|&(r, at)| (r + gap, at)).collect();
    let tight = usize::from(random.below(count));
    let (sin, cos) = random.range(0.0, std::f64::consts::TAU).sin_cos();
    let closer = gap * random.range(0.05, 0.9);
    mold[tight].1[0] -= closer * cos;
    mold[tight].1[1] -= closer * sin;
    let (tight_radius, [x, y, z]) = plug[tight];
    let spot = [x + tight_radius * cos, y + tight_radius * sin, z];

    let top = plug.last().unwrap().1[2];
    let plug = loft(&plug);
    let mold = block(4.0 * radius, top).subtract(&loft(&mold)).unwrap();
    let copies = [&plug, &mold].map(|shape| shape.deep_copy().unwrap());
    let found = copies[0].closest(&copies[1]).unwrap();

    let (plug, mold) = (skin(&plug), skin(&mold));
    let mut truth = distance_near(spot, &plug, &mold);
    if all_over {
        truth = truth.min(distance_all_over(&plug, &mold));
    }
    let distance = found.distance.value;
    assert!(
        distance <= truth + 0.001,
        "seed {seed}: {distance} instead of {truth}"
    );
    assert!((found.least - distance).abs() < 1e-12, "seed {seed}");
}

#[wasm_bindgen_test(unsupported = test)]
fn tight_spot_in_an_even_gap_is_found() {
    wasm_libc::init();
    for seed in 0..3 {
        check(seed, 4, false);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod tight_spot_in_an_even_gap_is_found_in_300_cases {
    // Let the test runner share the cores and time each batch separately.
    macro_rules! batches {
        ($($name:ident: $seeds:expr,)*) => {
            $(
                #[test]
                #[ignore = "searching the whole mold takes several minutes"]
                fn $name() {
                    for seed in $seeds {
                        super::check(seed, 17, true);
                    }
                }
            )*

            #[test]
            fn every_seed_runs_once() {
                assert!([$($seeds),*].into_iter().flatten().eq(0..300));
            }
        };
    }

    batches! {
        seeds_000_to_014: 0..=14,
        seeds_015_to_029: 15..=29,
        seeds_030_to_044: 30..=44,
        seeds_045_to_059: 45..=59,
        seeds_060_to_074: 60..=74,
        seeds_075_to_089: 75..=89,
        seeds_090_to_104: 90..=104,
        seeds_105_to_119: 105..=119,
        seeds_120_to_134: 120..=134,
        seeds_135_to_149: 135..=149,
        seeds_150_to_164: 150..=164,
        seeds_165_to_179: 165..=179,
        seeds_180_to_194: 180..=194,
        seeds_195_to_209: 195..=209,
        seeds_210_to_224: 210..=224,
        seeds_225_to_239: 225..=239,
        seeds_240_to_254: 240..=254,
        seeds_255_to_269: 255..=269,
        seeds_270_to_284: 270..=284,
        seeds_285_to_299: 285..=299,
    }
}
