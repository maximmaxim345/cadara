use occara::{
    geom::{Direction, Point, Vector},
    shape::{Compound, Edge, LoftSection, PointState, Shape, Vertex, Wire},
    tangent_loft::{LoftSide, TangentLoft, TangentLoftError},
};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn polygon(corners: &[[f64; 3]]) -> Wire {
    let points: Vec<Point> = corners
        .iter()
        .map(|c| Point::new(c[0], c[1], c[2]))
        .collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

/// A square of `half` the side around (`x`, 0, `z`), its corners and direction starting elsewhere at every `start`.
fn square(x: f64, z: f64, half: f64, start: usize) -> Wire {
    let mut corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(i, j): (f64, f64)| [x + i * half, j * half, z]);
    corners.rotate_left(start % 4);
    if start >= 4 {
        corners.reverse();
    }
    polygon(&corners)
}

fn circle(x: f64, z: f64, radius: f64) -> Wire {
    let circle = Edge::circle(&Point::new(x, 0.0, z), &Direction::z(), radius).unwrap();
    Wire::new(&[&circle]).unwrap()
}

/// `outline` extruded up by `height`.
fn prism(outline: &Wire, height: f64) -> Shape {
    let up = Vector::new(0.0, 0.0, height);
    outline.face().unwrap().extrude(&up).unwrap()
}

fn both(a: &Shape, b: &Shape) -> Shape {
    a.fuse(b).unwrap()
}

/// The spline through `r` and `z` of the two ends whose start rises `rise` and whose end does too or, if `None`,
/// runs out straight.
struct Strand {
    r: [f64; 2],
    z: [f64; 2],
    rise: [f64; 2],
    out: [f64; 2],
}

impl Strand {
    fn free_end(r: [f64; 2], z: [f64; 2], rise: f64) -> Self {
        let out = [0.0, 1.5 * (r[1] - r[0])];
        let rise = [rise, 1.5 * (z[1] - z[0]) - rise / 2.0];
        Self { r, z, rise, out }
    }

    fn at(p: [f64; 2], m: [f64; 2], t: f64) -> (f64, f64) {
        let (t2, t3) = (t * t, t * t * t);
        let value = p[0]
            + (p[1] - p[0]) * (3.0 * t2 - 2.0 * t3)
            + m[0] * (t3 - 2.0 * t2 + t)
            + m[1] * (t3 - t2);
        let slope = (p[1] - p[0]) * (6.0 * t - 6.0 * t2)
            + m[0] * (3.0 * t2 - 4.0 * t + 1.0)
            + m[1] * (3.0 * t2 - 2.0 * t);
        (value, slope)
    }

    /// The integral of the squared distance from the middle over the height.
    fn swept(&self) -> f64 {
        let steps = 20_000;
        (0..steps)
            .map(|i| {
                let t = (f64::from(i) + 0.5) / f64::from(steps);
                let (r, _) = Self::at(self.r, self.out, t);
                let (_, dz) = Self::at(self.z, self.rise, t);
                r * r * dz / f64::from(steps)
            })
            .sum()
    }
}

/// The greatest angle in degrees between the sides of `loft` and the given normals at the given points.
fn crease(loft: &Shape, spots: &[([f64; 3], [f64; 3])]) -> f64 {
    let angle_at = |([x, y, z], want): &([f64; 3], [f64; 3])| {
        let point = Point::new(*x, *y, *z);
        let vertex = Shape::from_vertex(&Vertex::from_point(&point));
        loft.faces()
            .filter(|face| Shape::from_face(face).distance(&vertex).unwrap().value < 1e-5)
            .filter_map(|face| face.normal_at(&point))
            .map(|normal| {
                let n = normal.get_components();
                let cross = [
                    n.1 * want[2] - n.2 * want[1],
                    n.2 * want[0] - n.0 * want[2],
                    n.0 * want[1] - n.1 * want[0],
                ];
                let sine = cross.iter().map(|c| c * c).sum::<f64>().sqrt();
                sine.min(1.0).asin().to_degrees()
            })
            .fold(f64::INFINITY, f64::min)
    };
    spots.iter().map(angle_at).fold(0.0, f64::max)
}

/// Places and side normals along the upper outline of a square prism.
fn beside_square(x: f64, z: f64, half: f64) -> Vec<([f64; 3], [f64; 3])> {
    [-0.99, -0.4, 0.3, 0.99]
        .into_iter()
        .flat_map(|part| {
            [
                ([x + half, part * half, z], [1.0, 0.0, 0.0]),
                ([x - half, part * half, z], [1.0, 0.0, 0.0]),
                ([x + part * half, half, z], [0.0, 1.0, 0.0]),
                ([x + part * half, -half, z], [0.0, 1.0, 0.0]),
            ]
        })
        .collect()
}

/// Places and normals along a circle, the normals leaning up by `lean`.
fn around_circle(z: f64, radius: f64, lean: f64) -> Vec<([f64; 3], [f64; 3])> {
    (0..12)
        .map(|i| {
            let (sin, cos) = (f64::from(i) * PI / 6.0 + 0.1).sin_cos();
            let flat = lean.cos();
            (
                [radius * cos, radius * sin, z],
                [flat * cos, flat * sin, lean.sin()],
            )
        })
        .collect()
}

fn assert_near(value: f64, expected: f64, share: f64, what: &str) {
    let off = (value / expected - 1.0).abs();
    assert!(off < share, "{what}: {value} instead of {expected}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_between_equal_bodies_goes_straight_on() {
    wasm_libc::init();
    let (low, high) = (square(0.0, 10.0, 10.0, 0), square(0.0, 40.0, 10.0, 2));
    let body = both(
        &prism(&square(0.0, 0.0, 10.0, 0), 10.0),
        &prism(&square(0.0, 40.0, 10.0, 0), 10.0),
    );
    for weight in [0.1, 1.0, 2.9] {
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let loft =
            TangentLoft::through(&sections, &body, Some(weight), Some(weight), false).unwrap();
        assert!(loft.shape().is_valid());
        assert_near(loft.shape().volume(), 12_000.0, 1e-9, "a prism");
        assert!(!loft.is_unclear(LoftSide::Start) && !loft.is_unclear(LoftSide::End));
        for section in [&low, &high] {
            for edge in Shape::from_wire(section).edges() {
                assert_eq!(loft.generated(&Shape::from_edge(&edge)).len(), 1);
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_heavier_end_goes_on_further() {
    wasm_libc::init();
    let body = prism(&circle(0.0, 0.0, 10.0), 10.0);
    let square_body = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let (low, high) = (circle(0.0, 10.0, 10.0), circle(0.0, 40.0, 5.0));
    let round = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
    for weight in [0.5, 1.0, 2.0, 4.0] {
        let loft = TangentLoft::through(&round, &body, Some(weight), None, false).unwrap();
        let solid = loft.shape();
        assert!(solid.is_valid());
        // The slope is the weight times how far the sections lie apart.
        let rise = weight * 30.0_f64.hypot(5.0);
        let strand = Strand::free_end([10.0, 5.0], [10.0, 40.0], rise);
        assert_near(solid.volume(), PI * strand.swept(), 1e-6, "a round loft");
        let crease = crease(&solid, &around_circle(10.0, 10.0, 0.0));
        assert!(crease < 1e-3, "weight {weight} turns by {crease}");
    }
    for start in 0..8 {
        let (low, high) = (square(0.0, 10.0, 10.0, 0), square(0.0, 40.0, 5.0, start));
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let loft = TangentLoft::through(&sections, &square_body, Some(1.0), None, false).unwrap();
        let crease = crease(&loft.shape(), &beside_square(0.0, 10.0, 10.0));
        assert!(crease < 1e-3, "start {start} turns by {crease}");
        assert!(loft.shape().is_valid());
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_goes_on_from_faces_that_lean() {
    wasm_libc::init();
    let cone = Shape::cone(
        &Point::origin().plane_axis_with(&Direction::z()),
        14.0,
        10.0,
        10.0,
    );
    let (low, high) = (circle(0.0, 10.0, 10.0), circle(0.0, 40.0, 5.0));
    let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
    let loft = TangentLoft::through(&sections, &cone.unwrap(), Some(1.0), None, false).unwrap();
    assert!(loft.shape().is_valid());
    let lean = (4.0_f64 / 10.0).atan();
    let crease = crease(&loft.shape(), &around_circle(10.0, 10.0, lean));
    assert!(crease < 1e-2, "{crease}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_arches_between_faces_that_look_the_same_way() {
    wasm_libc::init();
    let low = square(0.0, 10.0, 10.0, 0);
    let body = both(
        &prism(&square(0.0, 0.0, 10.0, 0), 10.0),
        &prism(&square(50.0, 0.0, 10.0, 0), 10.0),
    );
    for start in 0..8 {
        let far = square(50.0, 10.0, 10.0, start);
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&far)];
        // With a weight of 1 each strand rises a quarter of its width and covers a fifth of the
        // square over it, so the arch, 20 deep, holds 20 * (70^2 - 30^2) / 5.
        let loft = TangentLoft::through(&sections, &body, Some(1.0), Some(1.0), false).unwrap();
        let solid = loft.shape();
        assert!(solid.is_valid());
        assert_eq!(solid.crosses_itself(), Some(false), "start {start}");
        assert_near(solid.volume(), 16_000.0, 1e-6, "an arch");
        let mut spots = beside_square(0.0, 10.0, 10.0);
        spots.extend(beside_square(50.0, 10.0, 10.0));
        let crease = crease(&solid, &spots);
        assert!(crease < 1e-3, "start {start} turns by {crease}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_folds_back_over_itself_keeps_its_corners() {
    wasm_libc::init();
    let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let mut volumes = Vec::new();
    for start in 0..8 {
        let first = square(0.0, 10.0, 10.0, start);
        let rim = square(0.0, 30.0, 30.0, 3 * start % 8);
        let floor = square(0.0, 22.0, 12.0, 5 * start % 8);
        let sections = [&first, &rim, &floor].map(LoftSection::Wire);
        let loft = TangentLoft::through(&sections, &block, Some(1.0), None, false).unwrap();
        let solid = loft.shape();
        assert!(solid.is_valid(), "{start}");
        assert_eq!(solid.crosses_itself(), Some(false), "{start}");
        volumes.push(solid.volume());
    }
    for volume in &volumes {
        assert_near(*volume, volumes[0], 1e-6, "a bowl");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_goes_on_into_a_point() {
    wasm_libc::init();
    let body = prism(&circle(0.0, 0.0, 10.0), 10.0);
    let (low, tip) = (
        circle(0.0, 10.0, 10.0),
        Vertex::from_point(&Point::new(0.0, 0.0, 40.0)),
    );
    let sections = [LoftSection::Wire(&low), LoftSection::Point(&tip)];
    let loft = TangentLoft::through(&sections, &body, Some(1.0), None, false).unwrap();
    assert!(loft.shape().is_valid());
    let rise = 30.0_f64.hypot(10.0);
    let strand = Strand::free_end([10.0, 0.0], [10.0, 40.0], rise);
    assert_near(loft.shape().volume(), PI * strand.swept(), 1e-6, "a tip");
    assert!(loft.cap(LoftSide::Start).is_some() && loft.cap(LoftSide::End).is_none());
}

#[wasm_bindgen_test(unsupported = test)]
fn an_end_without_a_face_to_go_on_from_says_so() {
    wasm_libc::init();
    let body = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let far = square(0.0, 40.0, 5.0, 0);
    // In the middle of the top there is only the top itself, which lies flat against the section.
    for (half, z, error) in [
        (6.0, 10.0, TangentLoftError::FlatFace(LoftSide::Start)),
        (6.0, 20.0, TangentLoftError::NoFace(LoftSide::Start)),
        (12.0, 10.0, TangentLoftError::NoFace(LoftSide::Start)),
    ] {
        let near = square(0.0, z, half, 0);
        let sections = [LoftSection::Wire(&near), LoftSection::Wire(&far)];
        let loft = TangentLoft::through(&sections, &body, Some(1.0), None, false);
        assert_eq!(loft.unwrap_err(), error);
        let sections = [LoftSection::Wire(&far), LoftSection::Wire(&near)];
        let loft = TangentLoft::through(&sections, &body, None, Some(1.0), false);
        let at_end = match error {
            TangentLoftError::FlatFace(_) => TangentLoftError::FlatFace(LoftSide::End),
            _ => TangentLoftError::NoFace(LoftSide::End),
        };
        assert_eq!(loft.unwrap_err(), at_end);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_goes_on_from_the_steeper_of_two_faces() {
    wasm_libc::init();
    let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    // A ramp that comes up to the block's upper edge at x = 10.
    let ramp = polygon(&[[10.0, -10.0, 0.0], [20.0, -10.0, 0.0], [10.0, -10.0, 10.0]]);
    let along = Vector::new(0.0, 20.0, 0.0);
    let ramp = ramp.face().unwrap().extrude(&along).unwrap();
    let mut beside = Compound::builder();
    let body = beside.add(&block).add(&ramp).build();
    let (low, high) = (square(0.0, 10.0, 10.0, 0), square(0.0, 40.0, 5.0, 0));
    let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
    let alone = TangentLoft::through(&sections, &block, Some(1.0), None, false).unwrap();
    let loft = TangentLoft::through(&sections, &body, Some(1.0), None, false).unwrap();
    assert!(loft.is_unclear(LoftSide::Start) && !alone.is_unclear(LoftSide::Start));
    assert_near(
        loft.shape().volume(),
        alone.shape().volume(),
        1e-9,
        "the same",
    );
}

/// Whether each of `points` lies inside `solid`.
fn inside(solid: &Shape, points: &[[f64; 3]]) -> Vec<bool> {
    let states = solid.classify_points(points, 1e-6).unwrap();
    states.iter().map(|s| *s == PointState::Inside).collect()
}

fn assert_sound(solid: &Shape, what: &str) {
    assert!(solid.is_valid() && solid.volume() > 0.0, "{what}");
    assert_eq!(solid.crosses_itself(), Some(false), "{what}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_that_folds_names_weights_that_build() {
    wasm_libc::init();
    for outline in [|z| square(0.0, z, 10.0, 0), |z| circle(0.0, z, 10.0)] {
        let (low, high) = (outline(10.0), outline(40.0));
        let body = both(&prism(&outline(0.0), 10.0), &prism(&high, 10.0));
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let through = |[start, end]: [Option<f64>; 2]| {
            TangentLoft::through(&sections, &body, start, end, false)
        };
        for weight in [3.0, 3.5, 5.0, 20.0] {
            for weights in [
                [Some(weight), None],
                [None, Some(weight)],
                [Some(weight), Some(weight)],
            ] {
                // At 3 the sides stand still for a moment, beyond it they run back.
                let Err(TangentLoftError::Folded { start, end }) = through(weights) else {
                    panic!("{weights:?} should fold");
                };
                let lowered = [start.or(weights[0]), end.or(weights[1])];
                let named = [start, end].into_iter().flatten().collect::<Vec<_>>();
                assert!(named.iter().all(|w| (2.5..3.0).contains(w)), "{named:?}");
                let solid = through(lowered).unwrap().shape();
                assert_sound(&solid, &format!("{lowered:?}"));
            }
        }
        // One light end leaves the other more room.
        let Err(TangentLoftError::Folded { start, end }) = through([Some(9.0), Some(1.0)]) else {
            panic!("9 and 1 should fold");
        };
        assert_eq!((start, end), (Some(3.9), None));
        assert_sound(&through([start, Some(1.0)]).unwrap().shape(), "3.9 and 1");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_side_may_turn_round_and_come_back_beside_itself() {
    wasm_libc::init();
    let body = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let low = square(0.0, 10.0, 10.0, 0);
    for (half, weight) in [(5.0, 5.0), (9.0, 3.5), (9.0, 5.0), (9.9, 5.0)] {
        let high = square(0.0, 40.0, half, 0);
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let loft = TangentLoft::through(&sections, &body, Some(weight), None, false).unwrap();
        let what = format!("{half} at {weight}");
        assert_sound(&loft.shape(), &what);
        // Over the end there is a pit with a rim around it.
        let rise = weight * 30.0;
        let strand = Strand::free_end([10.0, half], [10.0, 40.0], rise);
        let top = (0..=1000)
            .map(|i| Strand::at(strand.z, strand.rise, f64::from(i) / 1000.0).0)
            .fold(0.0, f64::max);
        let (_, corner) = loft.shape().bounding_box().unwrap();
        assert!(corner[2] > 40.5 && corner[2] > top * 0.99, "{what}");
        let pit = [[0.0, 0.0, 39.9], [0.0, 0.0, 40.1], [half - 0.1, 0.0, 39.9]];
        assert_eq!(inside(&loft.shape(), &pit), [true, false, true], "{what}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn no_edit_of_a_length_turns_the_loft_around() {
    wasm_libc::init();
    // The way to the next section drops from nearly level to 45 degrees below, and in the second
    // row past 60 degrees off the normal. The nearer square lies too far down for such an arch,
    // which then runs through itself, but still starts upward.
    for (x, weight, clear) in [(30.0, 1.0, 17.0), (50.0, 3.0, f64::MAX)] {
        let mut before: Option<[f64; 3]> = None;
        for height in 14..=40 {
            let height = f64::from(height);
            let what = format!("{height} high, {x} away");
            let pillar = prism(&square(0.0, 0.0, 10.0, 0), height);
            let (top, beside) = (square(0.0, height, 10.0, 0), square(x, 10.0, 5.0, 0));
            let sections = [LoftSection::Wire(&top), LoftSection::Wire(&beside)];
            let loft = TangentLoft::through(&sections, &pillar, Some(weight), None, false);
            let solid = loft.unwrap().shape();
            if height < clear {
                assert_sound(&solid, &what);
                let over = [[0.0, 0.0, height + 0.5], [0.0, 0.0, height - 0.5]];
                assert_eq!(inside(&solid, &over), [true, false], "{what}");
            }
            let (low, high) = solid.bounding_box().unwrap();
            // Nothing goes down into the pillar.
            assert!(
                (low[2] - 10.0).abs() < 1e-3 && (low[0] + 10.0).abs() < 0.1,
                "{what}"
            );
            let now = [solid.volume(), high[0], high[2]];
            assert!(high[2] > height + 5.0, "{what}");
            if let Some(before) = before {
                for (now, before) in now.iter().zip(before) {
                    assert!(
                        (now / before - 1.0).abs() < 0.06,
                        "{what}: {now} after {before}"
                    );
                }
            }
            before = Some(now);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_cut_goes_into_the_body() {
    wasm_libc::init();
    let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let (top, lower) = (square(0.0, 10.0, 10.0, 0), square(0.0, 2.0, 4.0, 0));
    let sections = [LoftSection::Wire(&top), LoftSection::Wire(&lower)];
    let cut = TangentLoft::through(&sections, &block, Some(1.0), None, true).unwrap();
    assert_sound(&cut.shape(), "from the top");
    assert_eq!(
        inside(&cut.shape(), &[[0.0, 0.0, 9.9], [0.0, 0.0, 10.1]]),
        [true, false]
    );

    // From the floor of a pocket on down, along the walls that end there.
    let pocket = prism(&square(0.0, 6.0, 5.0, 0), 4.0);
    let body = block.subtract(&pocket).unwrap();
    let (floor, lower) = (square(0.0, 6.0, 5.0, 0), square(0.0, 1.0, 2.0, 0));
    let sections = [LoftSection::Wire(&floor), LoftSection::Wire(&lower)];
    let cut = TangentLoft::through(&sections, &body, Some(1.0), None, true).unwrap();
    assert_sound(&cut.shape(), "from a pocket");
    assert!(!cut.is_unclear(LoftSide::Start));
    assert!(crease(&cut.shape(), &beside_square(0.0, 6.0, 5.0)) < 1e-3);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_between_a_square_and_a_circle_is_tangent() {
    wasm_libc::init();
    for tall in [1.0, 2.0] {
        let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
        let (low, high) = (square(0.0, 10.0, 10.0, 0), circle(0.0, 40.0, 6.0));
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let loft = TangentLoft::through(&sections, &block, Some(tall), None, false).unwrap();
        assert_sound(&loft.shape(), "square to circle");
        assert!(crease(&loft.shape(), &beside_square(0.0, 10.0, 10.0)) < 1e-3);

        let cylinder = prism(&circle(0.0, 0.0, 6.0), 10.0);
        let (low, high) = (circle(0.0, 10.0, 6.0), square(0.0, 40.0, 10.0, 0));
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&high)];
        let loft = TangentLoft::through(&sections, &cylinder, Some(tall), None, false).unwrap();
        assert_sound(&loft.shape(), "circle to square");
        assert!(crease(&loft.shape(), &around_circle(10.0, 6.0, 0.0)) < 1e-3);
    }
}

/// A square of `half` the side around (`x`, 0, `z`) that faces along x.
fn upright(x: f64, z: f64, half: f64) -> Wire {
    polygon(
        &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(i, j): (f64, f64)| [x, i * half, z + j * half]),
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn a_bend_keeps_its_width() {
    wasm_libc::init();
    let block = prism(&square(0.0, -10.0, 10.0, 0), 10.0);
    let far = upright(30.0, 30.0, 10.0);
    let along = Vector::new(10.0, 0.0, 0.0);
    let body = both(&block, &far.face().unwrap().extrude(&along).unwrap());
    let low = square(0.0, 0.0, 10.0, 0);
    let sections = [LoftSection::Wire(&low), LoftSection::Wire(&far)];
    let loft = TangentLoft::through(&sections, &body, Some(1.0), Some(1.0), false).unwrap();
    assert_sound(&loft.shape(), "a bend");
    // Halfway each strand lies an eighth of its slopes, as long as its way, off the middle of its ends.
    let strand = |from: [f64; 2], to: [f64; 2]| {
        let slope = (to[0] - from[0]).hypot(to[1] - from[1]);
        [
            (from[0] + to[0] - slope / 4.0) / 2.0,
            (from[1] + to[1] + slope / 4.0) / 2.0,
        ]
    };
    let outside = strand([-10.0, 0.0], [30.0, 40.0]);
    let inner = strand([10.0, 0.0], [30.0, 20.0]);
    let off = |[x, z]: [f64; 2], by: f64| [x + by, 0.0, z - by];
    let points = [
        off(outside, -0.05),
        off(outside, 0.05),
        off(inner, -0.05),
        off(inner, 0.05),
    ];
    assert_eq!(inside(&loft.shape(), &points), [false, true, true, false]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_goes_on_from_the_sides_of_another() {
    wasm_libc::init();
    for outline in [
        |z, half| square(0.0, z, half, 0),
        |z, half| circle(0.0, z, half),
    ] {
        let block = prism(&outline(0.0, 10.0), 10.0);
        let (low, middle, high) = (outline(10.0, 10.0), outline(40.0, 6.0), outline(70.0, 12.0));
        let sections = [LoftSection::Wire(&low), LoftSection::Wire(&middle)];
        let first = TangentLoft::through(&sections, &block, Some(1.0), None, false).unwrap();
        let first = first.shape();
        assert!(first.faces().any(|face| face.is_spline()));
        let sections = [LoftSection::Wire(&middle), LoftSection::Wire(&high)];
        let second = TangentLoft::through(&sections, &first, Some(1.0), None, false).unwrap();
        assert_sound(&second.shape(), "a second loft");
        let spots: Vec<_> = [[6.0, 0.7], [-6.0, 1.3], [0.7, 6.0], [1.3, -6.0]]
            .into_iter()
            .map(|[x, y]: [f64; 2]| {
                // On the circle the same places lie a little further in.
                let round = Shape::from_wire(&middle).edges().count() == 1;
                let share = if round { 6.0 / x.hypot(y) } else { 1.0 };
                [x * share, y * share, 40.0]
            })
            .map(|at| {
                let point = Point::new(at[0], at[1], at[2]);
                let vertex = Shape::from_vertex(&Vertex::from_point(&point));
                let beside = |face: &occara::shape::Face| {
                    face.is_spline()
                        && Shape::from_face(face).distance(&vertex).unwrap().value < 1e-5
                };
                let face = first.faces().find(beside).unwrap();
                let normal = face.normal_at(&point).unwrap().get_components();
                (at, [normal.0, normal.1, normal.2])
            })
            .collect();
        let crease = crease(&second.shape(), &spots);
        assert!(crease < 1e-2, "{crease}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_loft_follows_a_chamfer_and_sides_that_differ() {
    wasm_libc::init();
    // A block of 20 x 20 x 10 whose upper edge at x = 10 is cut off and whose side at x = -10 leans.
    let front = polygon(&[
        [-12.0, -10.0, 0.0],
        [10.0, -10.0, 0.0],
        [10.0, -10.0, 8.0],
        [8.0, -10.0, 10.0],
        [-10.0, -10.0, 10.0],
    ]);
    let along = Vector::new(0.0, 20.0, 0.0);
    let block = front.face().unwrap().extrude(&along).unwrap();
    let top = polygon(&[
        [-10.0, -10.0, 10.0],
        [8.0, -10.0, 10.0],
        [8.0, 10.0, 10.0],
        [-10.0, 10.0, 10.0],
    ]);
    let high = square(0.0, 40.0, 5.0, 0);
    let sections = [LoftSection::Wire(&top), LoftSection::Wire(&high)];
    let loft = TangentLoft::through(&sections, &block, Some(1.0), None, false).unwrap();
    assert_sound(&loft.shape(), "over a chamfer");
    let spots: Vec<_> = [-9.0, -3.0, 5.0, 9.0]
        .into_iter()
        .flat_map(|y| {
            [
                ([8.0, y, 10.0], [0.5_f64.sqrt(), 0.0, 0.5_f64.sqrt()]),
                (
                    [-10.0, y, 10.0],
                    [-5.0 / 26.0_f64.sqrt(), 0.0, 1.0 / 26.0_f64.sqrt()],
                ),
                ([y * 0.8, 10.0, 10.0], [0.0, 1.0, 0.0]),
                ([y * 0.8, -10.0, 10.0], [0.0, 1.0, 0.0]),
            ]
        })
        .collect();
    let crease = crease(&loft.shape(), &spots);
    assert!(crease < 1e-3, "{crease}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_rounded_into_the_section_lies_flat_against_it() {
    wasm_libc::init();
    let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let mut fillet = block.fillet().unwrap();
    for edge in block.edges() {
        let (low, high) = Shape::from_edge(&edge).bounding_box().unwrap();
        if low[2] > 9.9 && low[0] > 9.9 && high[1] - low[1] > 19.0 {
            fillet.add(2.0, &edge).unwrap();
        }
    }
    let rounded = fillet.build().unwrap();
    let top = polygon(&[
        [-10.0, -10.0, 10.0],
        [8.0, -10.0, 10.0],
        [8.0, 10.0, 10.0],
        [-10.0, 10.0, 10.0],
    ]);
    let high = square(0.0, 40.0, 5.0, 0);
    let sections = [LoftSection::Wire(&top), LoftSection::Wire(&high)];
    let loft = TangentLoft::through(&sections, &rounded, Some(1.0), None, false);
    assert_eq!(
        loft.unwrap_err(),
        TangentLoftError::FlatFace(LoftSide::Start)
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn two_sections_in_the_same_place_give_an_error() {
    wasm_libc::init();
    let block = prism(&square(0.0, 0.0, 10.0, 0), 10.0);
    let (a, b) = (square(0.0, 10.0, 10.0, 0), square(0.0, 10.0, 10.0, 0));
    let sections = [LoftSection::Wire(&a), LoftSection::Wire(&b)];
    let loft = TangentLoft::through(&sections, &block, Some(1.0), None, false);
    assert!(matches!(loft, Err(TangentLoftError::Loft(_))));
}
