use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::spot_grid::SpotGrid;

/// Uniform in `[low, high)`, from a fixed-seed xorshift generator.
#[allow(clippy::cast_precision_loss)]
fn random(seed: &mut u64, low: f64, high: f64) -> f64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    ((*seed >> 11) as f64 / (1_u64 << 53) as f64).mul_add(high - low, low)
}

/// Whether the box from `min` to `max` holds one of 400 points along `a`-`b`.
fn holds_some((a, b): (Point2D, Point2D), min: Point2D, max: Point2D) -> bool {
    (0..=400).any(|i| {
        let t = f64::from(i) / 400.0;
        let (x, y) = (t.mul_add(b.x - a.x, a.x), t.mul_add(b.y - a.y, a.y));
        (min.x..=max.x).contains(&x) && (min.y..=max.y).contains(&y)
    })
}

/// Whether the segments `a`-`b` and `c`-`d` cross.
fn cross((a, b): (Point2D, Point2D), (c, d): (Point2D, Point2D)) -> bool {
    let side = |p: Point2D, q: Point2D, r: Point2D| {
        (q.x - p.x).mul_add(r.y - p.y, -((q.y - p.y) * (r.x - p.x)))
    };
    side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0
}

#[test]
fn a_grid_counts_what_looking_at_everything_does() {
    let mut seed = 0x5eed_4321;
    let (mut met, mut crossed) = (0, 0);
    for _ in 0..20 {
        let (low, high) = (Point2D::new(-40.0, -30.0), Point2D::new(50.0, 35.0));
        let cell = (random(&mut seed, 0.2, 60.0), random(&mut seed, 0.2, 60.0));
        let mut segments = SpotGrid::new(low, high, cell);
        let mut boxes = SpotGrid::new(low, high, cell);
        // Some reach beyond the grid.
        let mut point = || {
            Point2D::new(
                random(&mut seed, -60.0, 70.0),
                random(&mut seed, -45.0, 50.0),
            )
        };
        let lines: Vec<(Point2D, Point2D)> = (0..60)
            .map(|i| {
                let (a, b) = (point(), point());
                match i % 4 {
                    0 => (a, Point2D::new(b.x, a.y)),
                    1 => (a, Point2D::new(a.x, b.y)),
                    _ => (a, b),
                }
            })
            .collect();
        for &(a, b) in &lines {
            segments.insert_segment((a, b), a, b);
            let (min, max) = corners(a, b);
            boxes.insert_box((min, max), min, max);
        }
        for _ in 0..60 {
            let (min, max) = corners(point(), point());
            let max = Point2D::new(max.x.min(min.x + 12.0), max.y.min(min.y + 5.0));
            let expected = lines.iter().filter(|l| holds_some(**l, min, max)).count();
            for most in [usize::MAX, expected] {
                let count = segments.count((min, max), most, |l| holds_some(*l, min, max));
                assert_eq!(count, Some(expected));
            }
            if let Some(fewer) = expected.checked_sub(1) {
                let count = segments.count((min, max), fewer, |l| holds_some(*l, min, max));
                assert_eq!(count, None);
            }
            let overlaps = |low: Point2D, high: Point2D| {
                low.x < max.x && min.x < high.x && low.y < max.y && min.y < high.y
            };
            let expected_boxes = lines
                .iter()
                .map(|&(a, b)| corners(a, b))
                .filter(|(low, high)| overlaps(*low, *high))
                .count();
            assert_eq!(
                boxes.count((min, max), usize::MAX, |(low, high)| overlaps(*low, *high)),
                Some(expected_boxes)
            );
            met += expected;
        }
        for i in 0..60 {
            let (a, b) = (point(), point());
            let line = match i % 4 {
                0 => (a, Point2D::new(b.x, a.y)),
                1 => (a, Point2D::new(a.x, b.y)),
                // Starts on another line, so they only touch.
                2 => (lines[i].0, b),
                _ => (a, b),
            };
            let expected = lines.iter().filter(|l| cross(**l, line)).count();
            for most in [usize::MAX, expected] {
                let count = segments.count_along(line, most, |l| cross(*l, line));
                assert_eq!(count, Some(expected));
            }
            if let Some(fewer) = expected.checked_sub(1) {
                let count = segments.count_along(line, fewer, |l| cross(*l, line));
                assert_eq!(count, None);
            }
            crossed += expected;
        }
    }
    assert!(met > 1000, "{met} segments met");
    assert!(crossed > 1000, "{crossed} segments crossed");
}

fn corners(a: Point2D, b: Point2D) -> (Point2D, Point2D) {
    (
        Point2D::new(a.x.min(b.x), a.y.min(b.y)),
        Point2D::new(a.x.max(b.x), a.y.max(b.y)),
    )
}
