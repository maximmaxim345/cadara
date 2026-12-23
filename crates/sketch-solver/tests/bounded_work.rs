//! A solve ends after a count of multiplications known from the structure of its equations, so
//! every device stops at the same place (`docs/specs/saved-format.md` section 11).

use sketch_solver::{Constraint, PointHandle, SolveStatus, System, MAX_WORK};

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
