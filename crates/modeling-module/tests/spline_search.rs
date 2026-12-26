//! The search for the nearest place of a curve from one found before gives what searching all of it gives.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::free_curve::{Chain, Cubic, FitPoint};
use modeling_module::operation::sketch::Point2D;
use std::f64::consts::TAU;

/// Numbers that look random and are the same in every run.
struct Rng(u64);

impl Rng {
    const fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    const fn below(&mut self, count: u64) -> u64 {
        self.next() % count
    }

    /// Between -1 and 1.
    fn unit(&mut self) -> f64 {
        f64::from(u32::try_from(self.below(1 << 32)).unwrap()) / f64::from(1_u32 << 31) - 1.0
    }

    /// A whole number of steps, so that many points lie equally far from several places.
    fn step(&mut self) -> f64 {
        f64::from(u32::try_from(self.below(9)).unwrap()) - 4.0
    }
}

/// Asserts the same bits from every start.
fn check(chain: &Chain, p: Point2D, rng: &mut Rng) {
    let whole = chain.nearest(p);
    let end = chain.end();
    let starts = [
        whole.0,
        whole.0 + 1e-7 * rng.unit(),
        whole.0 + 0.1 * rng.unit(),
        end * rng.unit().abs(),
        end - whole.0,
        0.0,
        end,
        -3.0,
        2.0 * end + 5.0,
        f64::NAN,
    ];
    for start in starts {
        let (param, distance) = chain.nearest_from(p, start);
        assert_eq!(
            (param.to_bits(), distance.to_bits()),
            (whole.0.to_bits(), whole.1.to_bits()),
            "{p:?} from {start}: {:?} instead of {whole:?} on {chain:?}",
            (param, distance)
        );
    }
}

/// Points on and around `chain`, some as far from several of its places.
fn places(chain: &Chain, size: f64, middle: Point2D, rng: &mut Rng) -> Vec<Point2D> {
    let moved = |p: Point2D, x: f64, y: f64| Point2D::new(p.x + x, p.y + y);
    let on = chain.at(chain.end() * rng.unit().abs());
    let joint = chain.at((chain.end() * rng.unit().abs()).floor());
    vec![
        middle,
        on,
        joint,
        moved(on, 1e-7 * rng.unit(), 1e-7 * rng.unit()),
        moved(joint, 0.01 * size * rng.unit(), 0.01 * size * rng.unit()),
        moved(middle, size * rng.unit(), size * rng.unit()),
        moved(middle, size * rng.step() / 4.0, size * rng.step() / 4.0),
        moved(middle, 1e3 * size * rng.unit(), 1e3 * size * rng.unit()),
    ]
}

#[test]
fn a_start_changes_nothing_on_random_splines() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut closed_ones = 0;
    for round in 0..400 {
        let size = [1e-3, 1.0, 40.0, 1e4][usize::try_from(rng.below(4)).unwrap()];
        let far = [0.0, 0.0, 1e5][usize::try_from(rng.below(3)).unwrap()];
        let middle = Point2D::new(far * rng.unit(), far * rng.unit());
        let on_grid = round % 2 == 0;
        let mut place = || {
            let (x, y) = if on_grid {
                (rng.step() / 4.0, rng.step() / 4.0)
            } else {
                (rng.unit(), rng.unit())
            };
            Point2D::new(middle.x + size * x, middle.y + size * y)
        };
        let count = 2 + round % 11;
        let points: Vec<FitPoint> = (0..count)
            .map(|i| FitPoint {
                at: place(),
                arm: (round % 5 == i % 5).then(&mut place),
                back: (round % 10 == i % 10).then_some(size * 0.3),
            })
            .collect();
        let closed = round % 3 == 0;
        let Some(chain) = Chain::through(&points, closed) else {
            continue;
        };
        closed_ones += u32::from(chain.is_closed());
        for p in places(&chain, size, middle, &mut rng) {
            check(&chain, p, &mut rng);
        }
    }
    assert!(closed_ones > 80, "only {closed_ones} closed splines");
}

#[test]
fn a_start_changes_nothing_amid_an_even_ring() {
    let mut rng = Rng(7);
    for count in 3..30_u32 {
        let points: Vec<FitPoint> = (0..count)
            .map(|i| {
                let (sin, cos) = (TAU * f64::from(i) / f64::from(count)).sin_cos();
                FitPoint {
                    at: Point2D::new(20.0 * cos, 20.0 * sin),
                    arm: None,
                    back: None,
                }
            })
            .collect();
        let chain = Chain::through(&points, true).unwrap();
        for p in places(&chain, 20.0, Point2D::default(), &mut rng) {
            check(&chain, p, &mut rng);
        }
    }
}

#[test]
fn a_start_changes_nothing_where_places_lie_equally_near() {
    let mut rng = Rng(99);
    let mut ties = 0;
    for _ in 0..100 {
        let mut place = || Point2D::new(rng.step(), rng.step());
        let piece = Cubic {
            control: [place(), place(), place(), place()],
            span: 1.0,
        };
        // There and back again, so every place comes four times at the same bits or close to them.
        let pieces = vec![piece, piece.reversed(), piece, piece.reversed()];
        let chain = Chain::joined(pieces, false).unwrap();
        for p in places(&chain, 4.0, Point2D::default(), &mut rng) {
            let (param, distance) = chain.nearest(p);
            let again = chain.at(param + 2.0).distance(p);
            ties += u32::from(param < 2.0 && again.to_bits() == distance.to_bits());
            check(&chain, p, &mut rng);
        }
    }
    assert!(ties > 400, "only {ties} ties");
}
