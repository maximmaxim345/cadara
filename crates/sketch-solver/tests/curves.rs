//! Points held on a curve of free shape and lines, circles and other curves that touch one.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{
    Constraint, Contact, Curve, OffsetCurve, PlacedCurve, Plan, SolveStatus, System, Touched,
};
use std::sync::Arc;

type Vec2 = (f64, f64);

/// The parabola y = x² / 4 moved to its first point, from 6 left of it to 6 right.
#[derive(Debug)]
struct Bowl;

struct Placed(Vec2);

impl Curve for Bowl {
    fn placed(&self, points: &[Vec2], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        Some(Box::new(Placed(points[0])))
    }
}

impl PlacedCurve for Placed {
    fn end(&self) -> f64 {
        12.0
    }

    fn is_closed(&self) -> bool {
        false
    }

    fn at(&self, param: f64) -> [Vec2; 3] {
        let x = param - 6.0;
        let at = (self.0 .0 + x, self.0 .1 + x * x / 4.0);
        [at, (1.0, x / 2.0), (0.0, 0.5)]
    }

    fn nearest(&self, p: Vec2) -> f64 {
        let gap = |param: f64| {
            let [at, ..] = self.at(param);
            (at.0 - p.0).hypot(at.1 - p.1)
        };
        let mut best = (0..=1200)
            .map(|i| f64::from(i) / 100.0)
            .min_by(|a, b| gap(*a).total_cmp(&gap(*b)))
            .expect("not empty");
        for _ in 0..20 {
            let [at, first, second] = self.at(best);
            let off = (at.0 - p.0, at.1 - p.1);
            let slope = off.0 * first.0 + off.1 * first.1;
            let turn = first.0 * first.0 + first.1 * first.1 + off.1 * second.1;
            best = (best - slope / turn).clamp(0.0, 12.0);
        }
        best
    }
}

fn settle(sys: &mut System) {
    assert_eq!(sys.solve().status, SolveStatus::Converged);
}

#[test]
fn a_point_settles_on_the_curve() {
    let mut sys = System::new();
    let bottom = sys.add_fixed_point(1.0, 2.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let point = sys.add_point(3.0, 5.0);
    let (a, b) = sys.add_contact(bowl, Contact::Nearest(point));
    sys.constrain(Constraint::PointOnLine { point, a, b });
    settle(&mut sys);
    let (x, y) = sys.point(point);
    assert!((y - 2.0 - (x - 1.0).powi(2) / 4.0).abs() < 1e-8);
}

#[test]
fn a_curve_moves_to_a_fixed_point() {
    let mut sys = System::new();
    let bottom = sys.add_point(0.0, 0.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let point = sys.add_fixed_point(2.0, 4.0);
    let (a, b) = sys.add_contact(bowl, Contact::Nearest(point));
    sys.constrain(Constraint::PointOnLine { point, a, b });
    settle(&mut sys);
    let (x, y) = sys.point(bottom);
    assert!((4.0 - y - (2.0 - x).powi(2) / 4.0).abs() < 1e-8);
}

#[test]
fn a_line_touches_the_curve() {
    let mut sys = System::new();
    let bottom = sys.add_fixed_point(0.0, 0.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let a = sys.add_fixed_point(1.0, -2.0);
    let b = sys.add_point(6.0, 3.0);
    let contact = sys.touching_line(bowl, a, b);
    let (point, _) = sys.add_contact(bowl, contact);
    sys.constrain(Constraint::PointOnLine { point, a, b });
    settle(&mut sys);
    let (a, b) = (sys.point(a), sys.point(b));
    // y = m x + c touches y = x² / 4 where c = -m².
    let m = (b.1 - a.1) / (b.0 - a.0);
    let c = m.mul_add(-a.0, a.1);
    assert!(m.mul_add(m, c).abs() < 1e-8, "{m} {c}");
}

#[test]
fn a_circle_touches_the_curve() {
    let mut sys = System::new();
    let bottom = sys.add_fixed_point(0.0, 0.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let center = sys.add_fixed_point(0.0, -3.0);
    let radius = sys.add_scalar(2.0);
    let contact = sys.touching_circle(bowl, center, radius);
    let (point, _) = sys.add_contact(bowl, contact);
    sys.constrain(Constraint::PointAtRadius {
        center,
        point,
        radius,
    });
    settle(&mut sys);
    assert!((sys.scalar(radius) - 3.0).abs() < 1e-8);
}

#[test]
fn a_corner_lies_where_the_curve_meets_a_line_moved_aside() {
    let mut sys = System::new();
    let bottom = sys.add_fixed_point(0.0, 0.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    // The bowl ends at (6, 9), going up 3 per unit.
    let near = sys.add_fixed_point(6.0, 9.0);
    let far = sys.add_fixed_point(20.0, 9.0);
    let end = OffsetCurve::Free {
        curve: bowl,
        end: true,
    };
    for (distance, x) in [(-5.0, 4.0), (3.0, 7.0)] {
        let line = OffsetCurve::Line {
            a: near,
            b: far,
            distance,
        };
        for (first, second) in [(end, line), (line, end)] {
            let corner = sys.add_corner_point(near, first, second);
            let at = sys.point(corner);
            assert!((at.0 - x).abs() < 1e-9, "{at:?}");
            assert!((at.1 - 9.0 - distance).abs() < 1e-9, "{at:?}");
        }
    }
}

#[test]
fn a_corner_of_two_curves_follows_both() {
    let mut sys = System::new();
    let left = sys.add_fixed_point(0.0, 0.0);
    let right = sys.add_point(8.0, 0.0);
    let bowls = [left, right].map(|p| sys.add_curve(vec![p], vec![], Arc::new(Bowl)));
    let near = sys.add_fixed_point(4.0, 4.0);
    let corner = sys.add_corner_point(
        near,
        OffsetCurve::Free {
            curve: bowls[0],
            end: true,
        },
        OffsetCurve::Free {
            curve: bowls[1],
            end: false,
        },
    );
    let at = sys.point(corner);
    assert!((at.0 - 4.0).abs() < 1e-9 && (at.1 - 4.0).abs() < 1e-9);
    // Held elsewhere, the corner pulls the free curve along.
    let held = sys.add_fixed_point(3.0, 2.25);
    sys.constrain(Constraint::Coincident(corner, held));
    settle(&mut sys);
    let (x, y) = sys.point(right);
    let rise = (3.0 - x) * (3.0 - x) / 4.0 + y;
    assert!((rise - 2.25).abs() < 1e-6, "{x} {y}");
}

#[test]
fn the_end_of_a_curve_moves_with_it() {
    let mut sys = System::new();
    let bottom = sys.add_point(1.0, 2.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let (start, _) = sys.add_contact(bowl, Contact::End(false));
    let (end, ahead) = sys.add_contact(bowl, Contact::End(true));
    assert_eq!(sys.point(start), (-5.0, 11.0));
    assert_eq!(sys.point(end), (7.0, 11.0));
    let further = sys.point(ahead);
    assert!((further.1 - 11.0) / (further.0 - 7.0) - 3.0 < 1e-12);
    let held = sys.add_fixed_point(9.0, 12.0);
    sys.constrain(Constraint::Coincident(end, held));
    settle(&mut sys);
    let (x, y) = sys.point(bottom);
    assert!((x - 3.0).abs() < 1e-9 && (y - 3.0).abs() < 1e-9);
}

/// The bowl runs no steeper than 3, so an upright line has nowhere to touch it.
#[test]
fn a_line_steeper_than_an_open_curve_touches_nowhere() {
    let mut sys = System::new();
    let bottom = sys.add_fixed_point(0.0, 0.0);
    let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
    let a = sys.add_point(4.0, -2.0);
    let b = sys.add_point(4.0, 3.0);
    let touching = sys.touching_line(bowl, a, b);
    let contact = sys.add_contact(bowl, touching);
    let other = Touched::Line(a, b);
    sys.constrain(Constraint::Touch { contact, other });
    let mut free = sys.clone();
    sys.constrain(Constraint::Vertical(a, b));
    assert_eq!(sys.solve().status, SolveStatus::Inconsistent);

    settle(&mut free);
    let (a, b) = (free.point(a), free.point(b));
    let slope = (b.1 - a.1) / (b.0 - a.0);
    assert!(slope.abs() < 3.0 + 1e-6, "{slope}");
    let x = 2.0 * slope;
    let off = slope.mul_add(x - a.0, a.1) - x * x / 4.0;
    assert!(off.abs() < 1e-7, "{off}");
}

#[test]
fn a_plan_solves_a_curve_through_another_point() {
    let build = |through_second: bool| {
        let mut sys = System::new();
        let bottoms = [sys.add_point(0.0, 0.0), sys.add_point(1.0, 0.0)];
        let bottom = bottoms[usize::from(through_second)];
        let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
        let point = sys.add_fixed_point(2.0, 4.0);
        let (a, b) = sys.add_contact(bowl, Contact::Nearest(point));
        sys.constrain(Constraint::PointOnLine { point, a, b });
        (sys, bottoms)
    };
    let mut plan = Plan::default();
    for through_second in [false, true] {
        let ((mut fresh, bottoms), (mut planned, _)) =
            (build(through_second), build(through_second));
        settle(&mut fresh);
        assert_eq!(plan.solve(&mut planned).status, SolveStatus::Converged);
        for bottom in bottoms {
            assert_eq!(fresh.point(bottom), planned.point(bottom));
        }
    }
}

/// Coordinates near the largest number there is give no number for an angle, which must not keep the search going.
#[test]
fn a_line_out_of_all_bounds_ends_the_search() {
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut sys = System::new();
        let bottom = sys.add_fixed_point(0.0, 0.0);
        let bowl = sys.add_curve(vec![bottom], vec![], Arc::new(Bowl));
        let a = sys.add_point(-1e308, -1e308);
        let b = sys.add_point(1e308, 1e307);
        let touching = sys.touching_line(bowl, a, b);
        let contact = sys.add_contact(bowl, touching);
        let other = Touched::Line(a, b);
        sys.constrain(Constraint::Touch { contact, other });
        done.send(sys.solve().status)
    });
    let status = ended.recv_timeout(std::time::Duration::from_secs(10));
    assert_eq!(status, Ok(SolveStatus::Inconsistent));
}
