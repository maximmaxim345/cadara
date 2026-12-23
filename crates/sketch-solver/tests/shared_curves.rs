//! What is measured on one curve shares the work of placing and searching it, with the same result.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{Constraint, Contact, Curve, PlacedCurve, SolveStatus, System, Touched};
use std::collections::HashSet;
use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

type Vec2 = (f64, f64);

/// The parabola y = x² moved to its first point, which notes the points it was placed from.
#[derive(Debug, Default)]
struct Noted(Mutex<Vec<[u64; 2]>>);

struct Placed(Vec2);

impl Curve for Noted {
    fn placed(&self, points: &[Vec2], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        let (x, y) = points[0];
        self.0.lock().unwrap().push([x.to_bits(), y.to_bits()]);
        Some(Box::new(Placed(points[0])))
    }
}

impl PlacedCurve for Placed {
    fn end(&self) -> f64 {
        20.0
    }

    fn is_closed(&self) -> bool {
        false
    }

    fn at(&self, param: f64) -> [Vec2; 3] {
        let x = param - 10.0;
        let at = (self.0 .0 + x, self.0 .1 + x * x);
        [at, (1.0, 2.0 * x), (0.0, 2.0)]
    }

    /// Straight above or below, which is the nearest place for a point on the curve and serves to hold others.
    fn nearest(&self, p: Vec2) -> f64 {
        (p.0 - self.0 .0 + 10.0).clamp(0.0, 20.0)
    }
}

#[test]
fn points_on_one_curve_share_its_placements() {
    let noted = Arc::new(Noted::default());
    let mut sys = System::new();
    let foot = sys.add_point(0.0, 0.0);
    let curve = sys.add_curve(vec![foot], vec![], Arc::clone(&noted) as Arc<dyn Curve>);
    let held: Vec<_> = (0..10)
        .map(|i| sys.add_point(f64::from(i) / 4.0, 1.0 + f64::from(i % 3)))
        .collect();
    for &p in &held {
        let (at, ahead) = sys.add_contact(curve, Contact::Nearest(p));
        sys.constrain(Constraint::PointOnLine {
            point: p,
            a: at,
            b: ahead,
        });
    }
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let foot = sys.point(foot);
    for &p in &held {
        let p = sys.point(p);
        let off = p.1 - foot.1 - (p.0 - foot.0) * (p.0 - foot.0);
        assert!(off.abs() < 1e-6, "{p:?} lies {off} off");
    }
    let calls = noted.0.lock().unwrap();
    let different: HashSet<_> = calls.iter().collect();
    assert!(
        calls.len() <= 2 * different.len(),
        "placed {} times at {} places",
        calls.len(),
        different.len()
    );
}

/// An egg around its first point, `wide` and `high`.
#[derive(Debug)]
struct Egg {
    wide: f64,
    high: f64,
}

struct PlacedEgg {
    center: Vec2,
    size: Vec2,
}

impl Curve for Egg {
    fn placed(&self, points: &[Vec2], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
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

    fn at(&self, param: f64) -> [Vec2; 3] {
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

    fn nearest(&self, _: Vec2) -> f64 {
        0.0
    }
}

#[test]
fn one_search_finds_both_contacts_of_two_curves() {
    let mut touching = 0;
    for step in 0..60 {
        let angle = f64::from(step) * 0.7;
        let out = 9.0 + f64::from(step % 7);
        let solved = [false, true].map(|apart| {
            let mut sys = System::new();
            let a = sys.add_point(0.1, -0.2);
            let b = sys.add_point(out * angle.cos(), out * angle.sin());
            let egg: Arc<dyn Curve> = Arc::new(Egg {
                wide: 6.0,
                high: 4.0,
            });
            let other: Arc<dyn Curve> = Arc::new(Egg {
                wide: 3.0,
                high: 5.0,
            });
            let first = sys.add_curve(vec![a], vec![], egg);
            let second = sys.add_curve(vec![b], vec![], Arc::clone(&other));
            let [on_first, on_second] = sys.touching(first, second);
            let contact = sys.add_contact(first, on_first);
            // The same curve a second time isn't known to be the other of the contact, so it is searched by itself.
            let own = if apart {
                sys.add_curve(vec![b], vec![], other)
            } else {
                second
            };
            let (p, q) = sys.add_contact(own, on_second);
            let other = Touched::Contact(p, q);
            sys.constrain(Constraint::Touch { contact, other });
            let status = sys.solve().status;
            touching += u32::from(status == SolveStatus::Converged);
            let bits = |(x, y): Vec2| [x.to_bits(), y.to_bits()];
            (
                status,
                [a, b, contact.0, contact.1, p, q].map(|h| bits(sys.point(h))),
            )
        });
        assert_eq!(solved[0], solved[1], "from {angle} and {out} out");
    }
    assert!(touching > 100, "only {touching} solved");
}
