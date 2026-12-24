//! Systems made of plain arithmetic and `sketch_solver::math`, so they hold the same numbers on every platform.
#![allow(clippy::suboptimal_flops)]

use super::Random;
use sketch_solver::math;
use sketch_solver::{Constraint, OffsetCurve, PointHandle, ScalarHandle, System};

/// Uniform in `[low, high)`.
fn range(random: &mut Random, low: f64, high: f64) -> f64 {
    low + random.unit() * (high - low)
}

pub struct Sample {
    pub sys: System,
    pub points: Vec<PointHandle>,
    pub scalars: Vec<ScalarHandle>,
}

impl Sample {
    /// The values of every point and scalar, as bits.
    pub fn bits(&self) -> Vec<u64> {
        self.points
            .iter()
            .flat_map(|&p| <[f64; 2]>::from(self.sys.point(p)))
            .chain(self.scalars.iter().map(|&s| self.sys.scalar(s)))
            .map(f64::to_bits)
            .collect()
    }
}

/// Points and scalars of every kind near where `at` puts them.
fn geometry(at: &mut Random) -> Sample {
    let mut sys = System::new();
    let mut points = vec![sys.add_fixed_point(0.0, 0.0)];
    for k in 0..7 {
        let x = 5.0 * f64::from(k % 3) + range(at, -1.0, 1.0);
        let y = 5.0 * f64::from(k / 3) + range(at, -1.0, 1.0);
        points.push(sys.add_point(x, y));
    }
    let line = (points[1], points[2]);
    points.push(sys.add_translated_point(points[3], line, 4.0));
    points.push(sys.add_rotated_point(points[4], points[1], 0.7));
    points.push(sys.add_mirrored_point(points[5], line));
    points.push(sys.add_line_offset_point(points[1], line, 0.5));
    points.push(sys.add_radial_offset_point(points[6], points[3], 0.5));
    points.push(sys.add_corner_point(
        points[2],
        OffsetCurve::Line {
            a: points[1],
            b: points[2],
            distance: 0.4,
        },
        OffsetCurve::Line {
            a: points[2],
            b: points[5],
            distance: 0.4,
        },
    ));
    let mut scalars = vec![sys.add_scalar(range(at, 1.0, 3.0)), sys.add_scalar(2.0)];
    scalars.push(sys.add_offset_scalar(scalars[0], 0.3));
    Sample {
        sys,
        points,
        scalars,
    }
}

/// The constraint of `kind`, below [`KINDS`], on what `pick` chooses, its values from `at`.
fn constraint(kind: usize, sample: &Sample, pick: &mut Random, at: &mut Random) -> Constraint {
    let mut chosen: Vec<PointHandle> = vec![];
    while chosen.len() < 4 {
        let p = sample.points[pick.below(sample.points.len())];
        if !chosen.contains(&p) {
            chosen.push(p);
        }
    }
    let [p, q, a, b] = chosen[..] else {
        unreachable!("four points are chosen")
    };
    let radius = sample.scalars[pick.below(3)];
    let internal = pick.below(2) == 0;
    let value = range(at, 1.0, 6.0);
    let (first, second) = ((p, q), (a, b));
    match kind {
        0 => Constraint::Coincident(p, q),
        1 => Constraint::Horizontal(p, q),
        2 => Constraint::Vertical(p, q),
        3 => Constraint::Distance(p, q, value),
        4 => Constraint::HorizontalDistance(p, q, value),
        5 => Constraint::VerticalDistance(p, q, value),
        6 => Constraint::PointAtRadius {
            center: p,
            point: q,
            radius,
        },
        7 => Constraint::ScalarValue(radius, value),
        8 => Constraint::EqualScalar(sample.scalars[0], sample.scalars[1]),
        9 => Constraint::PointOnLine { point: p, a, b },
        10 => Constraint::PointLineDistance {
            point: p,
            a,
            b,
            value,
        },
        11 => Constraint::Parallel {
            a: first,
            b: second,
        },
        12 => Constraint::Perpendicular {
            a: first,
            b: second,
        },
        13 => Constraint::Angle {
            a: first,
            b: second,
            radians: value - 3.0,
        },
        14 => Constraint::EqualLength {
            a: first,
            b: second,
        },
        15 => Constraint::TangentLineCircle {
            a,
            b,
            center: p,
            radius,
        },
        16 => Constraint::TangentCircles {
            c1: p,
            r1: sample.scalars[0],
            c2: q,
            r2: sample.scalars[1],
            internal,
        },
        17 => Constraint::Symmetric { p, q, a, b },
        18 => Constraint::Midpoint { p, a, b },
        _ => Constraint::Drag {
            p,
            target: (value, range(at, -6.0, 12.0)),
            weight: 0.05,
        },
    }
}

pub const KINDS: usize = 20;

/// How many structures [`mixed`] tells apart, together holding every constraint kind.
pub const STRUCTURES: u64 = 60;

/// Up to twelve constraints on points and scalars of every kind. `structure` sets what they read, `values` their numbers.
pub fn mixed(structure: u64, values: u64) -> Sample {
    let mut at = Random::new(0x5eed_0a7a + 1000 * structure + values);
    let mut pick = Random::new(0x5eed_91ce + structure);
    let mut sample = geometry(&mut at);
    for k in 0..=pick.below(12) {
        let kind = (usize::try_from(structure).expect("a small number") + 7 * k) % KINDS;
        let c = constraint(kind, &sample, &mut pick, &mut at);
        sample.sys.constrain(c);
    }
    sample
}

/// A closed chain of lines and tangent arcs, one point pulled away while the far end of its arc stands still, which descends in small steps to the last try.
pub fn creeping(step: u32) -> Sample {
    let target = (-20.0 - f64::from(step), 1.5 * f64::from(step) - 1.0);
    let mut sys = System::new();
    let mut scalars = vec![];
    let mut points = vec![];
    for k in 0..12 {
        let turn = f64::from(k) * std::f64::consts::TAU / 12.0;
        let (sin, cos) = math::sin_cos(turn);
        let corner = (20.0 * cos, 20.0 * sin);
        let place = |by: f64| (corner.0 - by * sin, corner.1 + by * cos);
        let (from, to) = (place(-1.0), place(1.0));
        points.push(if k == 6 {
            sys.add_fixed_point(from.0, from.1)
        } else {
            sys.add_point(from.0, from.1)
        });
        points.push(sys.add_point(to.0, to.1));
        points.push(sys.add_point(corner.0 * 0.8, corner.1 * 0.8));
        scalars.push(sys.add_scalar(4.0));
    }
    let at = |k: usize, part: usize| points[3 * (k % 12) + part];
    for (k, &radius) in scalars.iter().enumerate() {
        for part in [0, 1] {
            sys.constrain(Constraint::PointAtRadius {
                center: at(k, 2),
                point: at(k, part),
                radius,
            });
        }
        for (center, end) in [(at(k, 2), at(k, 1)), (at(k + 1, 2), at(k + 1, 0))] {
            sys.constrain(Constraint::Angle {
                a: (center, end),
                b: (at(k, 1), at(k + 1, 0)),
                radians: std::f64::consts::FRAC_PI_2,
            });
        }
        sys.constrain(Constraint::EqualScalar(radius, scalars[(k + 1) % 12]));
    }
    sys.constrain(Constraint::ScalarValue(scalars[0], 4.0));
    sys.constrain(Constraint::Drag {
        p: at(6, 1),
        target,
        weight: 0.05,
    });
    Sample {
        sys,
        points,
        scalars,
    }
}
