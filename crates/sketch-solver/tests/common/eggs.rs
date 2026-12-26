//! A closed curve that is no ellipse, for what a system asks of any curve.

use sketch_solver::{Curve, PlacedCurve};
use std::f64::consts::TAU;

/// An egg around its first point, `wide` and `high`.
#[derive(Debug)]
pub struct Egg {
    pub wide: f64,
    pub high: f64,
}

struct PlacedEgg {
    center: (f64, f64),
    size: (f64, f64),
}

impl Curve for Egg {
    fn placed(&self, points: &[(f64, f64)], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        Some(Box::new(PlacedEgg {
            center: points[0],
            size: (self.wide, self.high),
        }))
    }
}

impl PlacedCurve for PlacedEgg {
    fn end(&self) -> f64 {
        TAU
    }

    fn is_closed(&self) -> bool {
        true
    }

    fn at(&self, param: f64) -> [(f64, f64); 3] {
        let ((sin, cos), (wide, high)) = (param.sin_cos(), self.size);
        let blunt = 1.0 + 0.2 * cos;
        [
            (
                self.center.0 + wide * cos,
                self.center.1 + high * sin * blunt,
            ),
            (-wide * sin, high * (cos * blunt - 0.2 * sin * sin)),
            (-wide * cos, -high * sin * (1.0 + 0.8 * cos)),
        ]
    }

    fn nearest(&self, p: (f64, f64)) -> f64 {
        let far = |param: f64| {
            let [(x, y), ..] = self.at(param);
            (x - p.0).hypot(y - p.1)
        };
        let nearer = |a: &f64, b: &f64| far(*a).total_cmp(&far(*b));
        let step = TAU / 256.0;
        let spread = (0..256).map(|i| f64::from(i) * step);
        let mut nearest = spread.min_by(nearer).unwrap_or_default();
        let mut reach = step / 2.0;
        for _ in 0..40 {
            let both = [nearest - reach, nearest, nearest + reach];
            nearest = both.into_iter().min_by(nearer).unwrap_or_default();
            reach /= 2.0;
        }
        nearest.rem_euclid(TAU)
    }
}
