mod common;

use common::coil_turn;
use occara::{
    geom::{Direction, Point, Transformation},
    shape::{AddableToWire, Compound, Edge, Loft, MappedMesh, Shape, Wire},
};
use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, FRAC_PI_6, TAU};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn test_mesh_cylinder() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let mesh = Shape::cylinder(&plane, 1.0, 1.0).unwrap().mesh().unwrap();
    let vertices = mesh.vertices();
    let indices = mesh.indices();

    // Check mesh is not empty
    assert!(vertices.len() > 50, "Too few vertices");
    assert!(indices.len() > 50, "Too few indices");

    // Check indices are valid
    assert!(indices.iter().all(|&i| i < vertices.len()), "Invalid index");

    // Check vertices form a cylinder
    let (min_z, max_z) = vertices
        .iter()
        .map(|v| v.z())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), z| {
            (min.min(z), max.max(z))
        });

    assert!((max_z - min_z - 1.0).abs() < 1e-6, "Incorrect height");

    let max_radius = vertices
        .iter()
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(0.0, f64::max);

    assert!((max_radius - 1.0).abs() < 1e-6, "Incorrect radius");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_turned_tube_has_smooth_outward_normals_on_both_walls_and_sharp_rims() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let tube = Shape::cylinder(&axis, 2.0, 3.0)
        .unwrap()
        .subtract(&Shape::cylinder(&axis, 1.0, 3.0).unwrap())
        .unwrap();
    let plain = tube.mesh_mapped(0.01).unwrap();
    assert!(plain.normals().is_empty());
    let turn = Transformation::rotation(
        &Point::origin().axis_with(&Direction::y()),
        std::f64::consts::FRAC_PI_2,
    );
    let turned = tube.moved_op(&turn).shape().unwrap();
    let mesh = turned.mesh_mapped_with_normals(0.01).unwrap();
    assert_eq!(mesh.indices(), plain.indices());
    assert_eq!(mesh.vertices().len(), mesh.normals().len());
    assert_eq!(mesh.face_spans().len(), 4);
    for span in mesh.face_spans() {
        let face = &mesh.indices()[span.start..span.start + span.count];
        let start = mesh.vertices()[face[0]][0];
        let rim = face
            .iter()
            .all(|&i| (mesh.vertices()[i][0] - start).abs() < 1e-6);
        for &i in face {
            let [x, y, z] = mesh.vertices()[i];
            let radius = y.hypot(z);
            let expected = if rim {
                [(x - 1.5).signum(), 0.0, 0.0]
            } else {
                let wall = (radius - 1.5).signum();
                [0.0, wall * y / radius, wall * z / radius]
            };
            for (actual, wanted) in mesh.normals()[i].into_iter().zip(expected) {
                assert!(
                    (f64::from(actual) - wanted).abs() < 1e-6,
                    "{actual} vs {wanted}"
                );
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_triangulated_shape_counts_as_meshed_at_its_deflection_and_coarser() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    assert!(!shape.triangulated(0.01));
    shape.triangulate(0.01).unwrap();
    assert!(shape.triangulated(0.01));
    assert!(shape.triangulated(0.1));
    assert!(!shape.triangulated(0.002));
}

#[wasm_bindgen_test(unsupported = test)]
fn another_mesher_pass_keeps_the_triangulation_of_a_cone() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cone(&plane, 2.0, 1.0, 1.0).unwrap();
    shape.triangulate(0.01).unwrap();
    let before = shape.mesh_mapped(0.01).unwrap();
    shape.mesh().unwrap();
    let after = shape.mesh_mapped(0.01).unwrap();
    assert_eq!(before.vertices(), after.vertices());
    assert_eq!(before.indices(), after.indices());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_one_mesher_pass_leaves_empty_stays_empty_and_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    assert!(turn.triangulated(0.01));
    let counts = |mesh: &MappedMesh| -> Vec<usize> {
        mesh.face_spans().iter().map(|span| span.count).collect()
    };
    let first = counts(&turn.mesh_mapped(0.01).unwrap());
    assert_eq!(first.len(), 5);
    assert_eq!(first[2], 0, "the sliver gets no triangles");
    assert!(
        first.iter().enumerate().all(|(i, &n)| i == 2 || n > 0),
        "every other face is meshed: {first:?}"
    );
    assert_eq!(counts(&turn.mesh_mapped(0.01).unwrap()), first);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_the_mesher_left_out_stays_empty_through_later_mesher_runs() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_a_plain_mesh_left_out_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.mesh().unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_never_meshed_is_not_triangulated_even_when_its_faces_are_slivers() {
    wasm_libc::init();
    let sliver = coil_turn().faces().nth(2).unwrap();
    assert!(!Shape::from_face(&sliver).triangulated(0.01));
}

/// A cylinder of `radius` with a fillet of a tenth of it around its top.
fn rounded(radius: f64) -> Shape {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let cylinder = Shape::cylinder(&axis, radius, radius).unwrap();
    let mut fillet = cylinder.fillet().unwrap();
    let top = cylinder
        .edges()
        .find(|edge| !edge.is_line() && edge.endpoints().is_some_and(|(p, _)| p.point().z() > 0.0))
        .unwrap();
    fillet.add(radius / 10.0, &top).unwrap();
    fillet.build().unwrap()
}

/// The mesh [`Shape::triangulate_bounded`] makes at 0.01.
fn bounded(shape: &Shape) -> MappedMesh {
    shape.triangulate_bounded(0.01).unwrap();
    assert!(shape.triangulated(0.01), "later meshing only reads it");
    shape.mesh_mapped(0.01).unwrap()
}

/// How many triangles meet at each side of a triangle of `mesh`, vertices at one place taken as one.
fn sides(mesh: &MappedMesh) -> HashMap<[[u64; 3]; 2], usize> {
    let at = |i: usize| mesh.vertices()[i].map(|v| (v + 0.0).to_bits());
    let mut sides = HashMap::new();
    for &[a, b, c] in mesh.indices().as_chunks::<3>().0 {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let mut side = [at(from), at(to)];
            side.sort_unstable();
            *sides.entry(side).or_default() += 1;
        }
    }
    sides
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_of_a_usual_size_takes_the_same_triangles_with_bounds() {
    wasm_libc::init();
    for shape in [rounded(10.0), rounded(500.0), coil_turn()] {
        let free = shape.deep_copy().unwrap().mesh_mapped(0.01).unwrap();
        let bounded = bounded(&shape.deep_copy().unwrap());
        let exact = shape.deep_copy().unwrap();
        exact.triangulate_exact(0.01, f64::INFINITY).unwrap();
        for limited in [bounded, exact.mesh_mapped(0.01).unwrap()] {
            assert_eq!(free.vertices(), limited.vertices());
            assert_eq!(free.indices(), limited.indices());
            assert_eq!(free.edge_polylines(), limited.edge_polylines());
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_with_too_many_triangles_or_points_tells_so_and_gets_none() {
    wasm_libc::init();
    let shape = rounded(500.0);
    let planned = shape.triangulate_exact(0.01, 1000.0).unwrap().unwrap();
    assert!(!shape.triangulated(1.0));
    let made = shape.mesh_mapped(0.01).unwrap().indices().len() / 3;
    // The kernel adds triangles where the first ones stray too far.
    assert!(
        (0.6..1.1).contains(&(planned.all / made as f64)),
        "{planned:?}, {made}"
    );

    let axis = Point::origin().plane_axis_with(&Direction::z());
    let disc = Shape::cylinder(&axis, 4e6, 10.0).unwrap();
    for most in [0.0, 1e9, f64::MAX, f64::INFINITY] {
        assert_eq!(disc.triangulate_exact(0.01, most), Ok(None));
        assert!(!disc.triangulated(1.0), "made at most {most}");
    }

    // The holes of a grille have more points together than the disc.
    let mut holes = Compound::builder();
    for i in 0..900 {
        let at = Point::new(f64::from(i % 30) * 6.0, f64::from(i / 30) * 6.0, 0.0);
        holes.add(&Shape::cylinder(&at.plane_axis_with(&Direction::z()), 2.5, 1.0).unwrap());
    }
    let grille = holes.build().triangulate_exact(0.0001, 0.0).unwrap();
    assert!(
        grille.is_some_and(|planned| planned.all > 1e6 && planned.gigabytes < 0.1),
        "{grille:?}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_cone_counts_the_grid_the_kernel_lays_on_it_until_it_is_very_large() {
    wasm_libc::init();
    let base = Point::origin().plane_axis_with(&Direction::z());
    let counted = |radius: f64| {
        let cone = Shape::cone(&base, radius, radius / 10.0, 2.0 * radius).unwrap();
        let planned = cone
            .triangulate_exact(0.01, f64::INFINITY)
            .unwrap()
            .unwrap();
        let mesh = cone.mesh_mapped(0.01).unwrap();
        assert!(sides(&mesh).values().all(|&count| count == 2), "no gaps");
        let made = (mesh.indices().len() / 3) as f64;
        assert!(
            (0.7..2.0).contains(&(planned.all / made)),
            "{planned:?}, {made}"
        );
        made
    };
    assert!(counted(200.0) > 10_000.0);
    // 550,000 on a grid.
    assert!(counted(10_000.0) < 20_000.0);
}

fn ball(radius: f64) -> Shape {
    let arc = Edge::arc_of_circle(
        &Point::new(0.0, 0.0, -radius),
        &Point::new(radius, 0.0, 0.0),
        &Point::new(0.0, 0.0, radius),
    );
    let line = Edge::line(
        &Point::new(0.0, 0.0, radius),
        &Point::new(0.0, 0.0, -radius),
    );
    let half = Wire::new(&[&arc.unwrap(), &line.unwrap()]).unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    let turned = half.face().unwrap().revolve_op(&axis, TAU);
    turned.shape().unwrap()
}

/// A ring around the z axis, `radius` to the middle of its round section of `thick`.
fn ring(radius: f64, thick: f64) -> Shape {
    let around = Edge::circle(&Point::new(radius, 0.0, 0.0), &Direction::y(), thick);
    let section = Wire::new(&[&around.unwrap()]).unwrap().face().unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    section.revolve_op(&axis, TAU).shape().unwrap()
}

/// The furthest the middle of a triangle or of one of its sides lies from a surface, which `away`
/// measures.
fn furthest(mesh: &MappedMesh, away: impl Fn([f64; 3]) -> f64) -> f64 {
    let middle = |corners: &[usize]| {
        let sum = |axis| {
            corners
                .iter()
                .map(|&i| mesh.vertices()[i][axis])
                .sum::<f64>()
        };
        [0, 1, 2].map(|axis| sum(axis) / corners.len() as f64)
    };
    let triangles = mesh.indices().as_chunks::<3>().0.iter();
    triangles
        .flat_map(|&[a, b, c]| {
            [
                middle(&[a, b, c]),
                middle(&[a, b]),
                middle(&[b, c]),
                middle(&[c, a]),
            ]
        })
        .map(|at| away(at).abs())
        .fold(0.0, f64::max)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_large_ball_or_ring_stays_within_the_deflection_where_it_is_widest() {
    wasm_libc::init();
    let exact = |shape: &Shape| {
        let planned = shape.triangulate_exact(0.01, f64::INFINITY).unwrap();
        // Enough for rows.
        assert!(planned.unwrap().all > 3e5, "{planned:?}");
        shape.mesh_mapped(0.01).unwrap()
    };
    let off = furthest(&exact(&ball(350.0)), |[x, y, z]| {
        x.hypot(y).hypot(z) - 350.0
    });
    assert!(off <= 0.01, "the ball strays {off}");
    let off = furthest(&exact(&ring(300.0, 80.0)), |[x, y, z]| {
        (x.hypot(y) - 300.0).hypot(z) - 80.0
    });
    assert!(off <= 0.01, "the ring strays {off}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_ball_counts_as_one_large_face_and_a_narrow_strip_of_it_as_a_guess() {
    wasm_libc::init();
    let whole = ball(1000.0).triangulate_exact(0.01, 0.0).unwrap().unwrap();
    assert!(whole.gigabytes > 0.6 && !whole.guessed, "{whole:?}");

    // A hoop at an angle, which lies in a box as large as the ball.
    let shell = ball(1000.0).subtract(&ball(990.0)).unwrap();
    let slab = Shape::cylinder(
        &Point::new(0.0, -8.0, -6.0).plane_axis_with(&Direction::new(0.0, 0.8, 0.6).unwrap()),
        2000.0,
        20.0,
    );
    let hoop = shell.intersect(&slab.unwrap()).unwrap();
    let fine = hoop.triangulate_exact(0.001, 0.0).unwrap().unwrap();
    let hoop = hoop.triangulate_exact(0.01, 0.0).unwrap().unwrap();
    assert!(hoop.guessed && hoop.all < 1e5, "{hoop:?}");
    // Its outline takes far more than its few triangles.
    assert!(fine.all < 3e5 && fine.gigabytes > 1.5, "{fine:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_the_kernel_meshes_at_the_same_time_share_the_memory() {
    wasm_libc::init();
    let cones = |count: u32| {
        let mut all = Compound::builder();
        for i in 0..count {
            let at = Point::new(f64::from(i) * 1000.0, 0.0, 0.0);
            let base = at.plane_axis_with(&Direction::z());
            all.add(&Shape::cone(&base, 290.0, 0.0, 580.0).unwrap());
        }
        let all = all.build();
        all.triangulate_exact(0.002, 0.0).unwrap().unwrap()
    };
    let (one, many) = (cones(1), cones(15));
    assert!(one.all > 50_000.0, "the kernel meshes one: {one:?}");
    assert!(many.all < 15.0 * one.all / 5.0, "rows mesh many: {many:?}");
    assert!(many.gigabytes < 1.0, "{many:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_slice_across_a_tube_keeps_the_triangles_of_the_kernel_and_counts_its_outline() {
    wasm_libc::init();
    let slice = |radius: f64| {
        let tube = |radius: f64| {
            let base = Point::new(0.0, 0.0, -2.0 * radius).plane_axis_with(&Direction::z());
            Shape::cylinder(&base, radius, 4.0 * radius).unwrap()
        };
        let slab = Shape::cylinder(
            &Point::new(0.0, -0.008 * radius, -0.006 * radius)
                .plane_axis_with(&Direction::new(0.0, 0.8, 0.6).unwrap()),
            4.0 * radius,
            0.02 * radius,
        );
        let wall = tube(radius).subtract(&tube(0.99 * radius)).unwrap();
        wall.intersect(&slab.unwrap()).unwrap()
    };
    let shape = slice(300.0);
    let free = shape.deep_copy().unwrap().mesh_mapped(0.002).unwrap();
    shape.triangulate_exact(0.002, f64::INFINITY).unwrap();
    let exact = shape.mesh_mapped(0.002).unwrap();
    assert!(free.indices().len() > 3 * 4_000);
    assert_eq!(free.vertices(), exact.vertices());
    assert_eq!(free.indices(), exact.indices());

    let large = slice(10_000.0)
        .triangulate_exact(0.002, 0.0)
        .unwrap()
        .unwrap();
    assert!(large.all < 3e5 && large.gigabytes > 1.5, "{large:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_twisted_square_pipe_counts_the_triangles_the_kernel_splits() {
    wasm_libc::init();
    let corner = |turn: f64| Point::new(140.0 * turn.cos(), 140.0 * turn.sin(), 0.0);
    let corners = [0, 1, 2, 3].map(|i| corner(1.0 + FRAC_PI_2 * f64::from(i)));
    let sides = [0, 1, 2, 3].map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap());
    let square = Wire::new(&sides.each_ref().map(|side| side as &dyn AddableToWire)).unwrap();
    let at = |x: f64, y: f64, z: f64| Point::new(1000.0 * x, 1000.0 * y, 1000.0 * z);
    let bow = [
        at(0.0, 0.0, 0.0),
        at(0.0, 0.0, 0.4),
        at(0.3, 0.1, 0.7),
        at(0.6, 0.3, 0.8),
    ];
    let on = [
        at(0.6, 0.3, 0.8),
        at(0.9, 0.5, 0.9),
        at(1.2, 0.2, 1.2),
        at(1.2, -0.2, 1.6),
    ];
    let path = Wire::new(&[&Edge::spline(&[(bow, 1.0), (on, 1.0)]).unwrap()]).unwrap();
    let pipe = square.face().unwrap().pipe_op(&path).shape().unwrap();
    let planned = pipe.triangulate_exact(0.002, f64::INFINITY).unwrap();
    let planned = planned.unwrap().all;
    let made = (pipe.mesh_mapped(0.002).unwrap().indices().len() / 3) as f64;
    // The rows alone count a fifth of them.
    assert!((0.7..1.5).contains(&(planned / made)), "{planned}, {made}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_says_whether_a_bound_changed_its_triangles() {
    wasm_libc::init();
    let other = |shape: &Shape| shape.triangulate_bounded(0.01).unwrap();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let drill = Shape::cylinder(&axis, 5.0, 1e5).unwrap();

    let usual = rounded(500.0);
    assert!(!other(&usual));
    assert!(!other(&usual), "nor when it is asked again");
    assert!(!other(&coil_turn()), "nor for a face that is left out");

    // A curved face in rows, and only flat ones and a cylinder with fewer points on their edges.
    let disc = Shape::cylinder(&axis, 30_000.0, 10.0).unwrap();
    for large in [rounded(20_000.0), disc.deep_copy().unwrap()] {
        assert!(other(&large));
        assert!(other(&large), "also when an earlier call meshed it");
        let read = Shape::read_binary(&large.write_binary().unwrap()).unwrap();
        assert!(read.triangulated(0.01));
        assert!(other(&read), "also as bytes");
        assert!(
            other(&large.subtract(&drill).unwrap()),
            "also in the next body"
        );
    }

    disc.triangulate(0.01).unwrap();
    assert!(!other(&disc), "triangles made without a bound stay");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_fillet_around_a_very_large_rim_stays_within_the_bounds() {
    wasm_libc::init();
    let (rim, radius) = (18_000.0, 2_000.0);
    let shape = rounded(20_000.0);
    let mesh = bounded(&shape);
    let triangles = mesh.indices().len() / 3;
    assert!((100_000..350_000).contains(&triangles), "{triangles}");
    let most = mesh
        .edge_polylines()
        .iter()
        .map(|line| line.len())
        .max()
        .unwrap();
    assert!((4_000..=5_001).contains(&most), "{most}");
    assert!(sides(&mesh).values().all(|&count| count == 2), "no gaps");

    // The rows at 0.01 would take three million triangles, so they stray ten times as far around
    // the rim and across the fillet, which adds up in the middle of a triangle.
    let spans = mesh.face_spans();
    let fillet = spans.iter().max_by_key(|span| span.count).unwrap();
    let own = &mesh.indices()[fillet.start..fillet.start + fillet.count];
    for corners in own.as_chunks::<3>().0 {
        let middle = [0, 1, 2].map(|axis| {
            corners
                .iter()
                .map(|&i| mesh.vertices()[i][axis])
                .sum::<f64>()
                / 3.0
        });
        let across = middle[0].hypot(middle[1]) - rim;
        let away = across.hypot(middle[2] - rim) - radius;
        assert!(away.abs() < 0.25, "{middle:?} strays {away}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_large_twisted_loft_stays_close_to_its_surface_beside_its_straight_edges() {
    wasm_libc::init();
    let size = 1900.0;
    let square = |turn: f64| {
        [0.0, 1.0, 2.0, 3.0].map(|i: f64| {
            let (y, x) = i.mul_add(FRAC_PI_2, FRAC_PI_4 + turn).sin_cos();
            [x * size * FRAC_1_SQRT_2, y * size * FRAC_1_SQRT_2]
        })
    };
    let (foot, top) = (square(0.0), square(FRAC_PI_6));
    let wire = |corners: [[f64; 2]; 4], z: f64| {
        let [a, b, c, d] = corners.map(|[x, y]| Point::new(x, y, z));
        let lines =
            [(&a, &b), (&b, &c), (&c, &d), (&d, &a)].map(|(p, q)| Edge::line(p, q).unwrap());
        Wire::new(&lines.each_ref().map(|line| line as &dyn AddableToWire)).unwrap()
    };
    let shape = Loft::new_solid()
        .add_wires(&[&wire(foot, 0.0), &wire(top, size)])
        .build()
        .unwrap();
    let mesh = bounded(&shape);
    let triangles = mesh.indices().len() / 3;
    assert!((150_000..260_000).contains(&triangles), "{triangles}");
    assert!(sides(&mesh).values().all(|&count| count == 2), "no gaps");

    // At each height the loft is the square between the corners there.
    let away = |[x, y, z]: [f64; 3]| {
        let corner =
            |i: usize| [0, 1].map(|k| (top[i][k] - foot[i][k]).mul_add(z / size, foot[i][k]));
        let from_side = |i: usize| {
            let ([ax, ay], [bx, by]) = (corner(i), corner((i + 1) % 4));
            let (dx, dy) = (bx - ax, by - ay);
            (dx.mul_add(y - ay, -(dy * (x - ax))) / dx.hypot(dy)).abs()
        };
        (0..4).map(from_side).fold(f64::INFINITY, f64::min)
    };
    let vertices = mesh.vertices();
    for (span, face) in mesh.face_spans().iter().zip(shape.faces()) {
        if face.surface().as_plane().is_some() {
            continue;
        }
        let own = &mesh.indices()[span.start..span.start + span.count];
        for &[a, b, c] in own.as_chunks::<3>().0 {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let middle = [0, 1, 2].map(|k| f64::midpoint(vertices[from][k], vertices[to][k]));
                assert!(away(middle) < 0.03, "{middle:?} strays {}", away(middle));
            }
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_small_hole_in_a_very_large_part_keeps_its_triangles() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let hole = |radius: f64| {
        let drill = Shape::cylinder(&axis, 5.0, 2.0 * radius).unwrap();
        let mesh = bounded(&rounded(radius).subtract(&drill).unwrap());
        // The wall of the hole and its two rims.
        let inner = |p: &[f64; 3]| (p[0].hypot(p[1]) - 5.0).abs() < 1e-6;
        let near = mesh
            .edge_polylines()
            .into_iter()
            .filter(|line| line.iter().all(inner));
        near.map(|line| line.len()).collect::<Vec<_>>()
    };
    let small = hole(50.0);
    assert!(
        small.len() >= 2 && small.iter().any(|&points| points > 50),
        "{small:?}"
    );
    assert_eq!(hole(20_000.0), small);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_kilometer_wide_circle_keeps_its_points_when_a_face_is_added() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let disc = Shape::cylinder(&axis, 1e6, 10.0).unwrap();
    let points = |mesh: &MappedMesh| mesh.edge_polylines().iter().map(|line| line.len()).max();
    let before = points(&bounded(&disc));
    assert!(
        before.is_some_and(|most| (4_000..=5_001).contains(&most)),
        "{before:?}"
    );

    let drilled = disc
        .subtract(&Shape::cylinder(&axis, 5.0, 10.0).unwrap())
        .unwrap();
    let mesh = bounded(&drilled);
    assert_eq!(points(&mesh), before);
    assert!(mesh.face_spans().iter().all(|span| span.count > 0));
    assert!(sides(&mesh).values().all(|&count| count == 2), "no gaps");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_exact_box_ignores_the_triangles_a_shape_holds() {
    wasm_libc::init();
    let shape = rounded(1000.0);
    let before = shape.exact_box().unwrap();
    let measured = shape.bounding_box().unwrap();
    shape.triangulate(1.0).unwrap();
    assert_eq!(shape.exact_box().unwrap(), before);
    let corners = |(min, max): ([f64; 3], [f64; 3])| min.into_iter().chain(max);
    for (exact, whole) in corners(before).zip(corners(measured)) {
        assert!((exact - whole).abs() < 1e-6, "{exact} vs {whole}");
    }
}
#[wasm_bindgen_test(unsupported = test)]
fn points_between_those_of_an_edge_lie_on_its_curve() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let rod = Shape::cylinder(&axis, 10.0, 5.0).unwrap();
    let rims = |rod: &Shape| -> Vec<Vec<[f64; 3]>> {
        rod.faces()
            .flat_map(|face| {
                face.edges()
                    .filter(|edge| edge.circle_radius().is_some())
                    .map(|edge| face.edge_curve_points(&edge, 4))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    assert!(rims(&rod).iter().all(Vec::is_empty), "nothing is meshed");
    rod.triangulate(0.1).unwrap();
    let rims = rims(&rod);
    assert_eq!(rims.len(), 4, "each rim bounds two faces");
    for rim in rims {
        assert!(rim.len() > 4 * 10 && rim.len() % 4 == 1);
        for [x, y, _] in rim {
            assert!((x.hypot(y) - 10.0).abs() < 1e-9);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_counts_the_triangles_of_its_kept_triangulation() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    let triangles = || shape.faces().map(|f| f.triangle_count()).sum::<usize>();
    assert_eq!(triangles(), 0);
    shape.triangulate(0.01).unwrap();
    let mesh = shape.mesh_mapped(0.01).unwrap();
    assert_eq!(triangles(), mesh.indices().len() / 3);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_triangles_of_seams_and_tips_end_at_the_edges() {
    wasm_libc::init();
    let plane = Point::origin().plane_axis_with(&Direction::z());
    let cylinder = Shape::cylinder(&plane, 5.0, 10.0).unwrap();
    let hollow = Shape::cylinder(&plane, 3.0, 10.0).unwrap();
    let solids = [
        cylinder.subtract(&hollow).unwrap(),
        cylinder,
        Shape::cone(&plane, 5.0, 0.0, 10.0).unwrap(),
        rounded(1.0),
    ];
    for solid in solids {
        for deflection in [0.5, 0.1, 0.01] {
            assert!(solid.meshes_to_edges(deflection));
        }
        assert!(!solid.triangulated(0.5));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_without_triangles_leaves_a_gap_the_kernel_does_not_see() {
    wasm_libc::init();
    let coil = coil_turn();
    assert!(coil.is_valid() && coil.is_closed_solid());
    assert!(!coil.meshes_to_edges(0.1) && !coil.meshes_to_edges(0.01));
}
