//! Fillets on two edges that end at one sharp corner, a straight one and a curved one.

use occara::geom::{Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use std::f64::consts::PI;
use std::time::Instant;
use wasm_bindgen_test::*;

const HEIGHT: f64 = 20.0;

/// A smooth curve through `points`, straight on at its ends.
fn smooth(points: &[(f64, f64)]) -> Edge {
    let slope = |i: usize| {
        let (from, to) = (i.saturating_sub(1), (i + 1).min(points.len() - 1));
        let span = 3.0 * (to - from) as f64;
        (
            (points[to].0 - points[from].0) / span,
            (points[to].1 - points[from].1) / span,
        )
    };
    let pieces: Vec<([Point; 4], f64)> = points
        .windows(2)
        .enumerate()
        .map(|(i, ends)| {
            let ((ax, ay), (bx, by)) = (slope(i), slope(i + 1));
            let poles = [
                ends[0],
                (ends[0].0 + ax, ends[0].1 + ay),
                (ends[1].0 - bx, ends[1].1 - by),
                ends[1],
            ];
            (poles.map(|(x, y)| Point::new(x, y, 0.0)), 1.0)
        })
        .collect();
    Edge::spline(&pieces).unwrap()
}

/// A plate between a wave and the straight line between its ends, with the wave's middle point at `middle`.
fn plate(middle: (f64, f64)) -> Shape {
    let wave = smooth(&[(0.0, 0.0), (10.0, 8.0), middle, (30.0, 12.0), (41.0, 0.0)]);
    let back = Edge::line(&Point::new(41.0, 0.0, 0.0), &Point::new(0.0, 0.0, 0.0)).unwrap();
    Wire::new(&[&wave as &dyn AddableToWire, &back])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, HEIGHT))
        .unwrap()
}

/// A straight side for no `bulge`, else an arc whose middle lies `bulge` outside the line from `a` to `b`, seen from a plate on its left.
fn side(a: (f64, f64), b: (f64, f64), bulge: f64) -> Edge {
    let (from, to) = (Point::new(a.0, a.1, 0.0), Point::new(b.0, b.1, 0.0));
    if bulge == 0.0 {
        return Edge::line(&from, &to).unwrap();
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let out = bulge / dx.hypot(dy);
    let middle = Point::new(
        f64::midpoint(a.0, b.0) + dy * out,
        f64::midpoint(a.1, b.1) - dx * out,
        0.0,
    );
    Edge::arc_of_circle(&from, &middle, &to).unwrap()
}

/// A plate with these corners, the side after each corner bulging out as far as given with it.
fn arc_plate(corners: &[((f64, f64), f64)]) -> Shape {
    let sides: Vec<Edge> = corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .map(|((from, bulge), (to, _))| side(*from, *to, *bulge))
        .collect();
    let sides: Vec<&dyn AddableToWire> = sides.iter().map(|s| s as &dyn AddableToWire).collect();
    Wire::new(&sides)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, HEIGHT))
        .unwrap()
}

/// Rounds both edges around the top of `plate` of volume `whole`, or says what is wrong with the result.
fn round_top(plate: &Shape, whole: f64, radius: f64) -> Result<(), String> {
    let mut fillet = plate.fillet().unwrap();
    let mut length = 0.0;
    for edge in plate.edges() {
        let (centroid, along) = edge.centroid_and_length().unwrap();
        if (centroid[2] - HEIGHT).abs() < 1e-6 {
            fillet.add(radius, &edge).unwrap();
            length += along;
        }
    }
    let rounded = fillet.build().map_err(|e| e.to_string())?;
    if !rounded.is_valid() || !rounded.shells_are_closed() {
        return Err("not a sound solid".into());
    }
    let removed = whole - rounded.volume();
    let expected = (1.0 - PI / 4.0) * radius * radius * length;
    if (removed / expected - 1.0).abs() > 0.2 {
        return Err(format!("removes {removed} instead of about {expected}"));
    }
    // The box takes in the tolerances of the corners just below the flat top.
    let (_, high) = rounded.enclosing_box().unwrap();
    if high[2] > HEIGHT + 0.01 {
        return Err(format!("a corner reaches up to {}", high[2]));
    }
    Ok(())
}

/// Rounding decided which of these came out broken, so small steps cover it on every platform.
#[wasm_bindgen_test(unsupported = test)]
fn a_straight_and_a_curved_fillet_meet_at_a_sharp_corner() {
    wasm_libc::init();
    let mut broken = Vec::new();
    for step in 0..25 {
        let small = 0.001 * f64::from(step);
        let plate = plate((21.0 + small, 9.0 - 7.0 * small));
        let whole = plate.volume();
        for radius in [0.5, 1.0 + small, 2.0] {
            if let Err(problem) = round_top(&plate, whole, radius) {
                broken.push(format!("step {step}, radius {radius}: {problem}"));
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

/// The kernel leaves an edge at the pocket's corner off its faces without winding it around a cylinder, and intersecting those faces again took half a minute or more.
#[wasm_bindgen_test(unsupported = test)]
fn a_fillet_around_the_floor_of_a_shallow_pocket_ends_soon() {
    wasm_libc::init();
    let bulge = 8.0 * (1.0 - (PI / 4.0).cos());
    let case = arc_plate(&[
        ((-37.0, -28.0), 0.0),
        ((37.0, -28.0), bulge),
        ((45.0, -20.0), 0.0),
        ((45.0, 20.0), bulge),
        ((37.0, 28.0), 0.0),
        ((-37.0, 28.0), bulge),
        ((-45.0, 20.0), 0.0),
        ((-45.0, -20.0), bulge),
    ]);
    let floor = 3.2;
    let up = Transformation::translation(&Vector::new(0.0, 0.0, floor));
    let label = arc_plate(&[
        ((0.0, -30.0), 0.0),
        ((40.0, -30.0), 0.0),
        ((40.0, -27.4), 0.0),
        ((0.0, -27.4), 0.0),
    ])
    .moved_op(&up)
    .shape()
    .unwrap();
    let pocket = case.subtract(&label).unwrap();
    for radius in [0.007, 0.008, 0.009] {
        let mut fillet = pocket.fillet().unwrap();
        let mut picked = 0;
        for edge in pocket.edges() {
            let (centroid, _) = edge.centroid_and_length().unwrap();
            if (centroid[2] - floor).abs() < 1e-6 {
                fillet.add(radius, &edge).unwrap();
                picked += 1;
            }
        }
        assert_eq!(picked, 5, "the edges around the floor");
        // The web has no such clock.
        let begun = (!cfg!(target_arch = "wasm32")).then(Instant::now);
        assert!(fillet.build().unwrap().is_valid(), "radius {radius}");
        if let Some(begun) = begun {
            let took = begun.elapsed().as_secs_f64();
            assert!(took < 10.0, "radius {radius} takes {took} s");
        }
    }
}
