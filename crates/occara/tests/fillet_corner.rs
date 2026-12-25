//! Fillets on edges that meet at a corner, straight and curved ones.

use occara::geom::{Point, Transformation, Vector};
use occara::shape::{AddableToWire, CurveType, Edge, FilletBuilder, Shape, ShapeHistory, Wire};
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

/// A fillet with the edges around the top of `plate`, and their length.
fn top_fillet(plate: &Shape, radius: f64) -> (FilletBuilder, f64) {
    let mut fillet = plate.fillet().unwrap();
    let mut length = 0.0;
    for edge in plate.edges() {
        let (centroid, along) = edge.centroid_and_length().unwrap();
        if (centroid[2] - HEIGHT).abs() < 1e-6 {
            fillet.add(radius, &edge).unwrap();
            length += along;
        }
    }
    (fillet, length)
}

/// Rounds all edges around the top of `plate` of volume `whole`, or says what is wrong with the result.
fn round_top(plate: &Shape, whole: f64, radius: f64) -> Result<(), String> {
    let (mut fillet, length) = top_fillet(plate, radius);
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

/// The kernel took the corners of the first eight for unsolvable, since the contact lines of the two fillets cross at a very flat angle there. At the others it ended a fillet where the lines cross a second time, a turn off or along an edge that winds.
#[wasm_bindgen_test(unsupported = test)]
fn the_fillets_of_two_arcs_meet_at_a_sharp_or_nearly_smooth_corner() {
    wasm_libc::init();
    let two =
        |length: f64, first: f64, second: f64| vec![((0.0, 0.0), first), ((length, 0.0), second)];
    let three = |first: f64, second: f64| {
        vec![
            ((0.0, 0.0), 0.0),
            ((34.0, 0.0), first),
            ((13.6, 15.0), second),
        ]
    };
    let uneven = |length: f64, first: f64, third: (f64, f64), second: f64| {
        vec![((0.0, 0.0), 0.0), ((length, 0.0), first), (third, second)]
    };
    let mut broken = Vec::new();
    for (corners, radius) in [
        (two(30.1, 8.7, -7.0), 0.5),
        (two(22.0, 9.5, -7.6), 0.3),
        (two(34.4, 5.9, -3.0), 1.0),
        (two(32.7, 4.2, -0.1), 2.0),
        (two(24.5, 9.8, 13.7), 1.0),
        (two(22.3, 12.0, 11.8), 2.0),
        (three(3.1, 4.6), 2.0),
        (three(4.9, 3.0), 2.0),
        (uneven(27.08, 6.62, (19.94, 21.94), 6.78), 1.32),
        (uneven(26.51, 4.78, (15.63, 13.33), 6.46), 0.66),
        (uneven(28.98, 6.6, (20.66, 16.35), 6.76), 0.88),
        (uneven(33.96, 6.94, (10.6, 13.3), 2.84), 1.39),
    ] {
        let plate = arc_plate(&corners);
        let sides = corners.len();
        if let Err(problem) = round_top(&plate, plate.volume(), radius) {
            broken.push(format!("{corners:?}, radius {radius}: {problem}"));
            continue;
        }
        let rounded = top_fillet(&plate, radius).0.build().unwrap();
        // The sides, a fillet along each, the top and the bottom, and no patch at a corner.
        if rounded.faces().count() != 2 * sides + 2 {
            let faces = rounded.faces().count();
            broken.push(format!("{corners:?}, radius {radius}: {faces} faces"));
        }
        let round = rounded
            .edges()
            .filter(|e| matches!(e.curve_type(), Some(CurveType::Circle { .. })))
            .filter(|e| (e.centroid().unwrap().z() - HEIGHT).abs() < 1e-6)
            .count();
        let arcs = corners.iter().filter(|(_, bulge)| *bulge != 0.0).count();
        if round != arcs {
            broken.push(format!(
                "{corners:?}, radius {radius}: {round} arcs around the top"
            ));
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

/// The place of a face, edge or corner to a hundredth of a millimeter.
fn place(shape: &Shape) -> String {
    let (kind, at) = if let Some(face) = shape.as_face() {
        ("face", face.centroid().unwrap())
    } else if let Some(edge) = shape.as_edge() {
        ("edge", edge.centroid().unwrap())
    } else {
        ("corner", shape.as_vertex().unwrap().point())
    };
    // Adding zero turns a negative zero positive.
    let [x, y, z] = [at.x(), at.y(), at.z()].map(|c| (c * 100.0).round() / 100.0 + 0.0);
    format!("{kind} {x} {y} {z}")
}

/// Names of faces and edges are made of what the kernel says they come from, so its answers must stay as recorded.
#[wasm_bindgen_test(unsupported = test)]
fn a_plain_fillet_of_two_edges_reports_the_same_origins() {
    wasm_libc::init();
    let block = arc_plate(&[
        ((0.0, 0.0), 0.0),
        ((40.0, 0.0), 0.0),
        ((40.0, 30.0), 0.0),
        ((0.0, 30.0), 0.0),
    ]);
    let mut fillet = block.fillet().unwrap();
    for edge in block.edges() {
        let at = edge.centroid().unwrap();
        if at.z() > HEIGHT - 1e-6 && (at.y() < 1e-6 || at.x() > 40.0 - 1e-6) {
            fillet.add(2.0, &edge).unwrap();
        }
    }
    fillet.build().unwrap();
    let mut subs: Vec<Shape> = block.faces().map(|f| Shape::from_face(&f)).collect();
    subs.extend(block.edges().map(|e| Shape::from_edge(&e)));
    subs.extend(block.vertices().map(|v| Shape::from_vertex(&v)));
    let mut told: Vec<String> = Vec::new();
    for sub in &subs {
        let places = |found: Vec<Shape>| found.iter().map(place).collect::<Vec<_>>().join(", ");
        let line = format!(
            "{}: made [{}] became [{}]{}",
            place(sub),
            places(fillet.generated(sub)),
            places(fillet.modified(sub)),
            if fillet.is_deleted(sub) { " gone" } else { "" },
        );
        if !told.contains(&line) {
            told.push(line);
        }
    }
    assert_eq!(
        told,
        [
            "face 20 0 10: made [] became [face 20 0 9]",
            "face 40 15 10: made [] became [face 40 15 9]",
            "face 20 30 10: made [] became [face 19.98 30 9.99]",
            "face 0 15 10: made [] became [face 0 15.02 9.99]",
            "face 20 15 0: made [] became []",
            "face 20 15 20: made [] became [face 19 16 20]",
            "edge 0 0 10: made [] became [edge 0 0 9]",
            "edge 40 0 10: made [] became [edge 40 0 9]",
            "edge 20 0 0: made [] became [] gone",
            "edge 20 0 20: made [face 19.64 0.72 19.26] became [] gone",
            "edge 40 30 10: made [] became [edge 40 30 9]",
            "edge 40 15 0: made [] became [] gone",
            "edge 40 15 20: made [face 39.29 15.36 19.26] became [] gone",
            "edge 0 30 10: made [] became [] gone",
            "edge 20 30 0: made [] became [] gone",
            "edge 20 30 20: made [] became [edge 19 30 20]",
            "edge 0 15 0: made [] became [] gone",
            "edge 0 15 20: made [] became [edge 0 16 20]",
            "corner 0 0 0: made [] became [] gone",
            "corner 0 0 20: made [] became [] gone",
            "corner 40 0 0: made [] became [] gone",
            "corner 40 0 20: made [] became [] gone",
            "corner 40 30 0: made [] became [] gone",
            "corner 40 30 20: made [] became [] gone",
            "corner 0 30 0: made [] became [] gone",
            "corner 0 30 20: made [] became [] gone",
        ]
    );
}
