use occara::{
    geom::{Direction, Point},
    pipe_shell::PipeShell,
    shape::{Edge, Loft, LoftSection, Shape, ShapeHistory, Vertex, Wire},
};
use std::f64::consts::{PI, TAU};
use wasm_bindgen_test::*;

fn square(half: f64, z: f64) -> Wire {
    polygon(
        [(-half, -half), (half, -half), (half, half), (-half, half)],
        z,
    )
}

fn polygon(corners: [(f64, f64); 4], z: f64) -> Wire {
    let corners = corners.map(|(x, y)| Point::new(x, y, z));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

fn tip(z: f64) -> Vertex {
    Vertex::from_point(&Point::new(0.0, 0.0, z))
}

/// The faces grown from each edge of `outline`, each once.
fn assert_one_face_per_edge(solid: &Shape, outline: &Wire, history: &dyn Fn(&Shape) -> Vec<Shape>) {
    let grown: Vec<Shape> = Shape::from_wire(outline)
        .edges()
        .flat_map(|edge| history(&Shape::from_edge(&edge)))
        .collect();
    assert_eq!(grown.len(), 4);
    for (i, face) in grown.iter().enumerate() {
        assert!(solid.faces().any(|f| Shape::from_face(&f).is_same(face)));
        assert!(grown[..i].iter().all(|other| !other.is_same(face)));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_through_points_at_its_ends_is_a_solid_with_one_face_per_edge() {
    wasm_libc::init();
    let (base, middle) = (square(10.0, 0.0), square(6.0, 12.0));
    let (top, foot) = (tip(30.0), tip(-10.0));
    let (outline, above) = (LoftSection::Wire(&base), LoftSection::Wire(&middle));
    let (up, down) = (LoftSection::Point(&top), LoftSection::Point(&foot));
    for (sections, caps) in [
        (vec![outline, up], [true, false]),
        (vec![up, outline], [false, true]),
        (vec![outline, above, up], [true, false]),
        (vec![down, outline, up], [false, false]),
        (vec![down, outline, above, up], [false, false]),
    ] {
        let mut loft = Loft::new_solid();
        loft.add_sections(&sections).ensure_wire_compatibility(true);
        let solid = loft.build().unwrap();
        assert!(solid.is_valid());
        assert_one_face_per_edge(&solid, &base, &|edge| loft.generated(edge));
        let ends = [loft.first_shape(), loft.last_shape()];
        assert_eq!(ends.map(|end| end.is_some()), caps);
        if sections.len() == 2 {
            assert!((solid.volume() - 4000.0).abs() < 1e-6, "{}", solid.volume());
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_point_leaves_the_edges_of_the_wires_whole() {
    wasm_libc::init();
    let base = polygon(
        [(-20.0, -12.5), (20.0, -12.5), (20.0, 12.5), (-20.0, 12.5)],
        0.0,
    );
    // The same corners from another start, so the matching has to turn the wire.
    let middle = polygon([(5.0, 5.0), (-5.0, 5.0), (-5.0, -5.0), (5.0, -5.0)], 12.0);
    let (top, foot) = (tip(30.0), tip(-10.0));
    let (outline, above) = (LoftSection::Wire(&base), LoftSection::Wire(&middle));
    let (up, down) = (LoftSection::Point(&top), LoftSection::Point(&foot));
    for sections in [
        vec![outline, above, up],
        vec![down, outline, above],
        vec![down, outline, above, up],
    ] {
        let mut loft = Loft::new_solid();
        loft.add_sections(&sections).ensure_wire_compatibility(true);
        let solid = loft.build().unwrap();
        assert!(solid.is_valid());
        for wire in [&base, &middle] {
            assert_one_face_per_edge(&solid, wire, &|edge| loft.generated(edge));
        }
        // Every side lies on the side of the edges it grew from.
        for edge in [&base, &middle]
            .iter()
            .flat_map(|w| Shape::from_wire(w).edges())
        {
            let (at, _) = edge.centroid_and_length().unwrap();
            let face = loft.generated(&Shape::from_edge(&edge))[0]
                .as_face()
                .unwrap();
            let (center, _) = face.centroid_and_area().unwrap();
            assert!(at[0] * center[0] + at[1] * center[1] > 1.0);
            assert!((at[0] * center[1] - at[1] * center[0]).abs() < 1e-3);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_to_a_point_follows_a_spine() {
    wasm_libc::init();
    let (base, top) = (square(10.0, 0.0), tip(30.0));
    let spine = Edge::arc_of_circle(
        &Point::new(0.0, 0.0, 0.0),
        &Point::new(4.0, 0.0, 15.0),
        &Point::new(0.0, 0.0, 30.0),
    )
    .unwrap();
    let spine = Wire::new(&[&spine]).unwrap();
    for sections in [
        [LoftSection::Wire(&base), LoftSection::Point(&top)],
        [LoftSection::Point(&top), LoftSection::Wire(&base)],
    ] {
        let pipe = PipeShell::loft(&sections, &spine);
        let solid = pipe.shape().unwrap();
        assert!(solid.is_valid());
        assert_one_face_per_edge(&solid, &base, &|edge| pipe.generated(edge));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_point_between_two_sections_is_an_error() {
    wasm_libc::init();
    let (base, between, top) = (square(10.0, 0.0), tip(10.0), square(6.0, 20.0));
    let mut loft = Loft::new_solid();
    loft.add_sections(&[
        LoftSection::Wire(&base),
        LoftSection::Point(&between),
        LoftSection::Wire(&top),
    ])
    .ensure_wire_compatibility(true);
    assert!(loft.build().is_err());
}

#[test]
fn a_wire_ends_at_a_point_or_runs_on_past_it() {
    let up = |z| Point::new(0.0, 0.0, z);
    let beside = |z| Point::new(300.0, 0.0, z);
    let line = Edge::line(&up(0.0), &up(20.0)).unwrap();
    let on = Edge::line(&up(20.0), &up(30.0)).unwrap();
    // A quarter circle on from the lines, around (10, 0, 30).
    let bend = |a: f64| Point::new(10.0 - 10.0 * a.cos(), 0.0, 30.0 + 10.0 * a.sin());
    let arc = Edge::arc_of_circle(&bend(0.0), &bend(PI / 4.0), &bend(PI / 2.0)).unwrap();
    let lines = Wire::new(&[&line, &on]).unwrap();
    let bent = Wire::new(&[&line, &on, &arc]).unwrap();
    let quarter = 5.0 * PI;
    // The points far from an end say nothing of where level with it is.
    for (wire, point, past, level) in [
        (&lines, up(30.0), 0.0, Some(up(30.0))),
        (&lines, up(31.0), 0.0, Some(up(30.0))),
        (&lines, up(-1.0), 0.0, Some(up(0.0))),
        (&lines, up(29.0), 1.0, Some(up(30.0))),
        (&lines, up(1.0), 1.0, Some(up(0.0))),
        (&lines, up(20.0), 10.0, None),
        (&lines, up(30.0 - 2e-6), 2e-6, Some(up(30.0))),
        (&lines, beside(30.0 - 2e-6), 2e-6, Some(beside(30.0))),
        (&bent, up(30.0), quarter, None),
        (&bent, bend(PI / 2.0), 0.0, Some(bend(PI / 2.0))),
        (&bent, bend(PI / 4.0), quarter / 2.0, None),
    ] {
        let at = point.get_coordinates();
        let end = wire.end_by(&point).unwrap();
        assert!((end.past - past).abs() < 1e-9, "{at:?}: {}", end.past);
        if let Some(level) = level {
            let (is, was) = (end.level.get_coordinates(), level.get_coordinates());
            let off = (is.0 - was.0).hypot(is.1 - was.1).hypot(is.2 - was.2);
            assert!(off < 1e-9, "{at:?}: {is:?}");
        }
    }
}

/// How far the middles of the turning sections lie from Z.
const RADIUS: f64 = 35.0;

/// Even corners `half` from the middle of a section `angle` around Z, the first one `start` further on.
fn turning(angle: f64, half: f64, corners: usize, start: usize) -> Wire {
    let at = |i: usize| {
        let turn = TAU * (i % corners) as f64 / corners as f64 + PI / 4.0;
        let (out, up) = (
            RADIUS + 2.0_f64.sqrt() * half * turn.cos(),
            2.0_f64.sqrt() * half * turn.sin(),
        );
        Point::new(out * angle.cos(), out * angle.sin(), up)
    };
    let edges: Vec<Edge> = (start..start + corners)
        .map(|i| Edge::line(&at(i), &at(i + 1)).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

fn lofted(sections: &[LoftSection], follow: bool) -> (Loft, Shape) {
    let mut loft = Loft::new_solid();
    loft.add_sections(sections)
        .ensure_wire_compatibility(true)
        .follow_turns(follow);
    let solid = loft.build().unwrap();
    (loft, solid)
}

fn wires(sections: &[Wire]) -> Vec<LoftSection<'_>> {
    sections.iter().map(LoftSection::Wire).collect()
}

/// The starts of three sections of four corners each.
fn starts() -> impl Iterator<Item = [usize; 3]> {
    (0..64).map(|i| [i % 4, i / 4 % 4, i / 16])
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_turns_far_joins_the_right_corners_wherever_its_sections_start() {
    wasm_libc::init();
    for turn in [PI / 4.0, PI / 2.0, 0.8 * PI] {
        let mut volumes = Vec::new();
        for start in starts() {
            let sections = [(0.0, 10.0), (turn, 6.0), (2.0 * turn, 10.0)];
            let sections: Vec<Wire> = std::iter::zip(sections, start)
                .map(|((angle, half), start)| turning(angle, half, 4, start))
                .collect();
            let (loft, solid) = lofted(&wires(&sections), true);
            assert!(solid.is_valid(), "{turn} from {start:?}");
            assert_eq!(solid.faces().count(), 6);
            for section in &sections {
                assert_one_face_per_edge(&solid, section, &|edge| loft.generated(edge));
            }
            volumes.push(solid.volume());
        }
        let first = volumes[0];
        assert!(first > 10_000.0, "{turn}: {volumes:?}");
        assert!(
            volumes.iter().all(|v| (v - first).abs() < 1e-3 * first),
            "{turn}: {volumes:?}"
        );
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_turns_less_comes_out_as_without_following_its_turns() {
    wasm_libc::init();
    for corners in [[4, 4, 4], [4, 3, 6]] {
        for start in starts() {
            let sections: Vec<Wire> = [(0.0, 10.0), (0.65, 6.0), (1.3, 8.0)]
                .into_iter()
                .zip(corners.into_iter().zip(start))
                .map(|((angle, half), (corners, start))| turning(angle, half, corners, start))
                .collect();
            let [(plain, a), (following, b)] =
                [false, true].map(|follow| lofted(&wires(&sections), follow));
            assert!((a.volume() - b.volume()).abs() < 1e-9 * a.volume());
            let grown = |loft: &Loft, solid: &Shape| -> Vec<Vec<usize>> {
                let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
                sections
                    .iter()
                    .flat_map(|section| Shape::from_wire(section).edges())
                    .map(|edge| {
                        let grown = loft.generated(&Shape::from_edge(&edge));
                        let place = |g: &Shape| faces.iter().position(|f| f.is_same(g)).unwrap();
                        grown.iter().map(place).collect()
                    })
                    .collect()
            };
            assert_eq!(grown(&plain, &a), grown(&following, &b));
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_turns_far_joins_sections_of_other_corners_and_a_point() {
    wasm_libc::init();
    let around = Direction::new(-1.0, 0.0, 0.0).unwrap();
    let round = Edge::circle(&Point::new(0.0, RADIUS, 0.0), &around, 8.0).unwrap();
    let round = Wire::new(&[&round]).unwrap();
    let mut volumes: [Vec<f64>; 3] = Default::default();
    for start in starts() {
        let [first, last] =
            [(0.0, start[0]), (PI, start[2])].map(|(angle, start)| turning(angle, 10.0, 4, start));
        let hexagon = turning(PI / 2.0, 6.0, 6, start[1]);
        let middle = turning(PI / 2.0, 6.0, 4, start[1]);
        let end = Vertex::from_point(&Point::new(-RADIUS, -10.0, 0.0));
        for (volumes, sections) in volumes.iter_mut().zip([
            vec![
                LoftSection::Wire(&first),
                LoftSection::Wire(&hexagon),
                LoftSection::Wire(&last),
            ],
            vec![
                LoftSection::Wire(&first),
                LoftSection::Wire(&round),
                LoftSection::Wire(&last),
            ],
            vec![
                LoftSection::Wire(&first),
                LoftSection::Wire(&middle),
                LoftSection::Point(&end),
            ],
        ]) {
            let (loft, solid) = lofted(&sections, true);
            assert!(solid.is_valid(), "{start:?}");
            for edge in Shape::from_wire(&first).edges() {
                assert!(!loft.generated(&Shape::from_edge(&edge)).is_empty());
            }
            volumes.push(solid.volume());
        }
    }
    for volumes in volumes {
        let first = volumes[0];
        assert!(first > 10_000.0, "{volumes:?}");
        // Where the kernel cuts an edge between other corners differs a little, wrong corners take half.
        assert!(
            volumes.iter().all(|v| (v - first).abs() < 0.02 * first),
            "{volumes:?}"
        );
    }
}

/// The point at `x`, `y` and `z` in a frame turned by `tilt` about X and then about Y.
fn tilted((x, y, z): (f64, f64, f64), tilt: f64) -> Point {
    let (sin, cos) = tilt.sin_cos();
    let (y, z) = (y * cos - z * sin, y * sin + z * cos);
    Point::new(x * cos + z * sin, y, z * cos - x * sin)
}

/// A level section around `middle`, reaching `half` from it: a circle, or a square drawn from corner `start` on,
/// each the other way around when `start` is odd.
fn level(middle: (f64, f64, f64), half: f64, round: bool, start: usize, tilt: f64) -> Wire {
    let at = |x: f64, y: f64| tilted((middle.0 + x, middle.1 + y, middle.2), tilt);
    if round {
        let up = if start.is_multiple_of(2) { 1.0 } else { -1.0 };
        let (x, y, z) = tilted((0.0, 0.0, up), tilt).get_coordinates();
        let up = Direction::new(x, y, z).unwrap();
        let circle = Edge::circle(&at(0.0, 0.0), &up, half).unwrap();
        return Wire::new(&[&circle]).unwrap();
    }
    let mut corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
    corners.rotate_left(start % 4);
    if start % 2 == 1 {
        corners.reverse();
    }
    let corners = corners.map(|(x, y)| at(x, y));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_folds_back_over_itself_comes_out_as_without_following_its_turns() {
    wasm_libc::init();
    // Bowls with a thick wall, the last also beside the middle and as high as the rim.
    for (aside, height) in [(0.0, 12.0), (1.5, 12.0), (0.0, 25.0), (0.0, 20.0)] {
        for (round, tilt) in [(false, 0.0), (false, 0.7), (true, 0.0), (true, 0.7)] {
            for start in starts().step_by(5) {
                let mut sections = [
                    ((0.0, 0.0, 0.0), 10.0, start[0]),
                    ((0.0, 0.0, 20.0), 30.0, start[1]),
                    ((aside, 0.0, height), 12.0, start[2]),
                ]
                .map(|(middle, half, start)| level(middle, half, round, start, tilt));
                for _ in 0..2 {
                    let [plain, following] =
                        [false, true].map(|follow| lofted(&wires(&sections), follow).1.volume());
                    assert!(
                        plain.abs() > 1000.0 && (plain - following).abs() < 1e-9 * plain.abs(),
                        "{aside} {height} {round} {tilt} {start:?}: {plain} and {following}"
                    );
                    sections.reverse();
                }
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_onto_the_plane_of_its_neighbor_joins_the_same_corners_however_it_is_drawn() {
    wasm_libc::init();
    // Up, over, and down onto the plane it came from. Rounding puts the last a little over or under it.
    for off in [0.0, 1e-13, -1e-13] {
        for tilt in [0.0, 0.7] {
            for start in starts().step_by(3) {
                let mut sections = [
                    ((0.0, 0.0, 0.0), 10.0, start[0]),
                    ((0.0, 0.0, 20.0), 10.0, start[1]),
                    ((40.0, 0.0, 20.0 + off), 6.0, start[2]),
                ]
                .map(|(middle, half, start)| level(middle, half, false, start, tilt));
                for _ in 0..2 {
                    let solid = lofted(&wires(&sections), true).1;
                    // The outer side of the first section runs to the outer side of the last.
                    let ends = [(-10.0, -10.0, 0.0), (46.0, -6.0, 20.0)];
                    let ends = ends.map(|at| tilted(at, tilt).get_coordinates());
                    let near = |p: &Vertex, (x, y, z): (f64, f64, f64)| {
                        let (px, py, pz) = p.get_coordinates();
                        (px - x).hypot(py - y).hypot(pz - z) < 1e-4
                    };
                    let joined = solid.edges().any(|edge| {
                        edge.endpoints().is_some_and(|(a, b)| {
                            near(&a, ends[0]) && near(&b, ends[1])
                                || near(&b, ends[0]) && near(&a, ends[1])
                        })
                    });
                    assert!(joined, "{off} {tilt} {start:?}");
                    sections.reverse();
                }
            }
        }
    }
}
