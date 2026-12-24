//! A solve ends after a count of multiplications known from the structure of its equations, so
//! every device stops at the same place (`docs/specs/saved-format.md` section 11).

use sketch_solver::{Constraint, Plan, PointHandle, ScalarHandle, SolveStatus, System, MAX_WORK};

/// A point computed through `levels` mirror images, each about a line starting at the one before.
fn image(sys: &mut System, levels: u32, at: f64) -> PointHandle {
    let mut point = sys.add_point(at, 1.0);
    for level in 0..levels {
        let height = f64::from(level);
        let line = (sys.add_point(at + 3.0, height), sys.add_point(at, 9.0));
        let through = sys.add_mirrored_point(point, line);
        point = sys.add_mirrored_point(line.0, (through, point));
    }
    point
}

/// Two points that read hundreds of others, held apart by `repeats` equal distances.
fn heavy(repeats: usize) -> System {
    let mut sys = System::new();
    let (a, b) = (image(&mut sys, 6, 0.0), image(&mut sys, 6, 50.0));
    for _ in 0..repeats {
        sys.constrain(Constraint::Distance(a, b, 40.0));
    }
    sys
}

#[test]
fn a_solve_too_large_ends_before_it_starts_and_moves_nothing() {
    let mut sys = heavy(20_000);
    let before = format!("{sys:?}");
    let started = std::time::Instant::now();
    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::TooLarge);
    assert!(result.work < MAX_WORK / 10, "it is judged by its structure");
    assert_eq!(format!("{sys:?}"), before);
    assert!(sys.conflicts(&[0, 1], &[]).is_empty());
    assert!(started.elapsed().as_secs() < 30);
}

#[test]
fn a_plan_stops_where_a_solve_does() {
    let mut plan = Plan::default();
    for repeats in [20, 20_000, 20_000, 20] {
        let (mut sys, mut planned) = (heavy(repeats), heavy(repeats));
        let (result, by_plan) = (sys.solve(), plan.solve(&mut planned));
        assert_eq!(by_plan.status, result.status);
        assert_eq!(format!("{planned:?}"), format!("{sys:?}"));
    }
}

#[test]
fn the_same_system_with_fewer_constraints_solves() {
    let mut sys = heavy(20);
    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::Converged);
    assert!(result.work > 0 && result.work < MAX_WORK / 10);
}

#[test]
fn the_work_of_a_solve_is_the_same_every_time() {
    let count = || {
        let mut sys = heavy(20);
        sys.solve().work
    };
    assert_eq!(count(), count());
}

#[test]
fn a_point_that_reads_too_many_others_holds_still() {
    let mut sys = System::new();
    let base = sys.add_point(1.0, 0.0);
    let mut chain = vec![base];
    for _ in 0..200 {
        let last = chain[chain.len() - 1];
        // Turned about the one before it, which itself reads two.
        let center = chain[chain.len().saturating_sub(2)];
        chain.push(sys.add_rotated_point(last, center, 0.5));
    }
    let far = *chain.last().expect("the chain has points");
    let (before, near) = (sys.point(far), sys.point(chain[2]));
    let target = sys.add_fixed_point(5.0, 5.0);
    sys.constrain(Constraint::Coincident(base, target));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_ne!(sys.point(chain[2]), near);
    assert_eq!(sys.point(far), before);
}

/// `length` scalars, each a little more than the one before.
fn sums(sys: &mut System, length: usize) -> Vec<ScalarHandle> {
    let mut sums = vec![sys.add_scalar(1.0)];
    while sums.len() < length {
        sums.push(sys.add_offset_scalar(sums[sums.len() - 1], 0.01));
    }
    sums
}

/// Far more than the stack of a thread holds, were each read through the one before.
#[test]
fn a_scalar_that_reads_too_many_others_holds_still() {
    let mut sys = System::new();
    let sums = sums(&mut sys, 100_000);
    let last = sums[sums.len() - 1];
    let (before, near) = (sys.scalar(last), sys.scalar(sums[999]));
    assert!((before - 1000.99).abs() < 1e-6, "{before}");
    sys.constrain(Constraint::ScalarValue(sums[0], 5.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!((sys.scalar(sums[999]) - near - 4.0).abs() < 1e-6);
    assert_eq!(sys.scalar(last).to_bits(), before.to_bits());
}

#[test]
fn a_scalar_counts_as_often_as_it_reads() {
    let work = |at: usize| {
        let mut sys = System::new();
        let sums = sums(&mut sys, 1_000);
        sys.constrain(Constraint::ScalarValue(sums[at], 20.0));
        sys.solve().work
    };
    assert!(work(999) > 100 * work(0));
}
