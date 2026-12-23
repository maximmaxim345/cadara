use occara::{
    closed_loft::ClosedLoft,
    geom::{Direction, Point},
    shape::{Edge, Shape, Vertex, Wire},
};
use std::f64::consts::{PI, TAU};
use wasm_bindgen_test::*;

/// How far the middles of the sections lie from the ring's axis.
const RING: f64 = 20.0;

/// The point `out` from the middle of a section `angle` around the ring and `up` along its axis.
fn at(angle: f64, out: f64, up: f64) -> Point {
    let radius = RING + out;
    Point::new(radius * angle.cos(), radius * angle.sin(), up)
}

fn circle(angle: f64, radius: f64) -> Wire {
    let around = Direction::new(-angle.sin(), angle.cos(), 0.0).unwrap();
    let circle = Edge::circle(&at(angle, 0.0, 0.0), &around, radius).unwrap();
    Wire::new(&[&circle]).unwrap()
}

/// A square of `half` the side, its corners and direction starting elsewhere at every `start`.
fn square(angle: f64, half: f64, start: usize) -> Wire {
    let mut corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(out, up): (f64, f64)| at(angle, out * half, up * half));
    corners.rotate_left(start % 4);
    if start % 2 == 1 {
        corners.reverse();
    }
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

fn ring(count: usize, section: impl Fn(usize, f64) -> Wire) -> Vec<Wire> {
    (0..count)
        .map(|i| section(i, TAU * i as f64 / count as f64))
        .collect()
}

fn through(sections: &[Wire]) -> ClosedLoft {
    ClosedLoft::through(&sections.iter().collect::<Vec<_>>()).unwrap()
}

/// The angle in degrees the outside of `solid` turns by across the section at `angle`.
fn kink(solid: &Shape, angle: f64, out: f64) -> f64 {
    let normal = |angle: f64| {
        let point = at(angle, out, 0.0);
        let vertex = Shape::from_vertex(&Vertex::from_point(&point));
        let off =
            |face: &occara::shape::Face| Shape::from_face(face).distance(&vertex).unwrap().value;
        let face = solid.faces().min_by(|a, b| off(a).total_cmp(&off(b)));
        face.unwrap().normal_at(&point).unwrap().get_components()
    };
    let (a, b) = (normal(angle - 1e-5), normal(angle + 1e-5));
    (a.0 * b.0 + a.1 * b.1 + a.2 * b.2)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

#[wasm_bindgen_test(unsupported = test)]
fn circles_around_a_ring_close_in_on_an_exact_torus() {
    wasm_libc::init();
    let torus = TAU * RING * PI * 25.0;
    let off = |count| {
        let solid = through(&ring(count, |_, angle| circle(angle, 5.0))).shape();
        assert!(solid.is_valid(), "{count} sections");
        (solid.volume() / torus - 1.0).abs()
    };
    let (few, many) = (off(12), off(24));
    println!("off by {few:e} and {many:e}");
    assert!(few < 1e-3, "{few}");
    // Twice the sections take the error of a cubic curve down 16 times.
    assert!(many < few / 12.0, "{few} and {many}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ring_is_smooth_where_it_closes() {
    wasm_libc::init();
    for count in [3, 4, 7] {
        let round = through(&ring(count, |_, angle| circle(angle, 5.0))).shape();
        let square = through(&ring(count, |_, angle| square(angle, 4.0, 0))).shape();
        for (solid, out) in [(round, 5.0), (square, 4.0)] {
            assert!(solid.is_valid(), "{count} sections");
            for angle in [0.0, TAU / count as f64] {
                let kink = kink(&solid, angle, out);
                assert!(kink < 0.1, "{count} sections turn by {kink} at {angle}");
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ring_joins_the_same_corners_wherever_its_sections_start() {
    wasm_libc::init();
    for count in [3, 4, 7] {
        let even = through(&ring(count, |_, angle| square(angle, 4.0, 0)));
        let sections = ring(count, |i, angle| square(angle, 4.0, i));
        let turned = through(&sections);
        assert_eq!(turned.shape().faces().count(), 4);
        let (a, b) = (even.shape().volume(), turned.shape().volume());
        assert!((a - b).abs() < 1e-6 * a, "{count} sections: {a} and {b}");
        // Whichever section comes first, too.
        let mut later: Vec<&Wire> = sections.iter().collect();
        later.rotate_left(1);
        let c = ClosedLoft::through(&later).unwrap().shape().volume();
        assert!((a - c).abs() < 1e-6 * a, "{count} sections: {a} and {c}");
        later.reverse();
        let d = ClosedLoft::through(&later).unwrap().shape().volume();
        assert!((a - d).abs() < 1e-6 * a, "{count} sections: {a} and {d}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ring_with_two_sections_on_one_plane_joins_the_same_corners_whichever_comes_first() {
    wasm_libc::init();
    // The first and last lie on XZ, exactly and nearly, so they face opposite ways.
    for off in [0.0, 1e-9, -1e-9, 0.05, -0.05] {
        let angles = [0.0, PI / 2.0, PI + off];
        let sections: Vec<Wire> = angles.iter().map(|angle| square(*angle, 4.0, 0)).collect();
        let mut volumes = Vec::new();
        for first in 0..3 {
            let mut order: Vec<&Wire> = sections.iter().collect();
            order.rotate_left(first);
            for _ in 0..2 {
                let solid = ClosedLoft::through(&order).unwrap().shape();
                assert!(solid.is_valid() && !solid.self_intersects());
                volumes.push(solid.volume());
                order.reverse();
            }
        }
        let first = volumes[0];
        assert!(first > 5000.0, "{off}: {volumes:?}");
        assert!(
            volumes.iter().all(|v| (v - first).abs() < 1e-3 * first),
            "{off}: {volumes:?}"
        );
    }
}

/// Circles along a figure 8 that rises at one end, so it doesn't cross itself.
fn risen_eight(count: usize) -> (Vec<Wire>, f64) {
    let on = |t: f64| [80.0 * t.sin(), 40.0 * (2.0 * t).sin(), 10.0 * t.cos()];
    let from_to = |a: f64, b: f64| -> [f64; 3] {
        let (a, b) = (on(a), on(b));
        std::array::from_fn(|i| b[i] - a[i])
    };
    let sections = (0..count).map(|i| {
        let t = TAU * i as f64 / count as f64;
        let ([x, y, z], [along_x, along_y, along_z]) = (on(t), from_to(t - 1e-5, t + 1e-5));
        let along = Direction::new(along_x, along_y, along_z).unwrap();
        let circle = Edge::circle(&Point::new(x, y, z), &along, 4.0).unwrap();
        Wire::new(&[&circle]).unwrap()
    });
    let step = TAU / 2000.0;
    let length = (0..2000)
        .map(|i| from_to(f64::from(i) * step, f64::from(i + 1) * step))
        .map(|d| d.iter().map(|d| d * d).sum::<f64>().sqrt());
    (sections.collect(), length.sum())
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ring_that_leaves_its_plane_spreads_its_turn_over_all_sections() {
    wasm_libc::init();
    // Its planes come back turned by 126 degrees, which pinched the last leg alone.
    for count in [12, 24] {
        let (sections, length) = risen_eight(count);
        for first in 0..4 {
            let mut order: Vec<&Wire> = sections.iter().collect();
            order.rotate_left(first);
            let solid = ClosedLoft::through(&order).unwrap().shape();
            assert!(solid.is_valid(), "{count} sections from {first}");
            let part = solid.volume() / (length * PI * 16.0);
            assert!((0.99..1.02).contains(&part), "{count} from {first}: {part}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn every_edge_of_a_section_knows_its_faces() {
    wasm_libc::init();
    // A circle among squares is cut at their corners, and they where it starts.
    let sections = ring(4, |i, angle| {
        if i == 2 {
            circle(angle, 4.0)
        } else {
            square(angle, 4.0, i)
        }
    });
    let loft = through(&sections);
    let solid = loft.shape();
    assert!(solid.is_valid());
    for section in &sections {
        let mut found: Vec<Shape> = Vec::new();
        for edge in Shape::from_wire(section).edges() {
            let faces = loft.generated(&Shape::from_edge(&edge));
            assert!(!faces.is_empty());
            found.extend(faces);
        }
        assert_eq!(found.len(), solid.faces().count());
        for (i, face) in found.iter().enumerate() {
            assert!(solid.faces().any(|f| Shape::from_face(&f).is_same(face)));
            assert!(found[..i].iter().all(|other| !other.is_same(face)));
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn sections_that_make_no_ring_are_an_error() {
    wasm_libc::init();
    let sections = ring(3, |_, angle| circle(angle, 5.0));
    let [a, b, c] = &sections[..] else {
        unreachable!("three sections were made");
    };
    assert!(ClosedLoft::through(&[a, b]).is_err());
    assert!(ClosedLoft::through(&[a, b, b, c]).is_err());
}
