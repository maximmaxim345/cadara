//! Which side a body lies on for the printer, and how bodies share the plate.

mod common;

use common::{ball, block, cube, cylinder, init, prism};
use model_io::print::{arrange, Direction, Printable, Printer, GAP};
use model_io::slices::at_once;
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::FileFormat;
use nalgebra::{Matrix3, Vector3};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

const PRINTER: Printer = Printer {
    width: 220.0,
    depth: 220.0,
    height: 250.0,
};

/// The body on its best side, with the outward direction of that side in its own frame.
fn best(body: &Printable) -> (Vector3<f64>, [f64; 3]) {
    let side = body.best_side(&Matrix3::identity()).unwrap();
    let laid = body.laid(&Matrix3::identity(), Some(side));
    let plate = arrange(&[laid.size], &PRINTER);
    let location = laid.location(&plate.places[0]);
    // What the body's frame has where the plate has straight down.
    let down = Vector3::new(-location[2][0], -location[2][1], -location[2][2]);
    (down, laid.size)
}

fn close(a: impl Into<[f64; 3]>, b: [f64; 3]) {
    let a = a.into();
    let off = (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f64::max);
    assert!(off < 1e-3, "{a:?} is not {b:?}");
}

#[test]
fn a_plate_stood_on_its_edge_lies_down_and_a_cube_stays_as_it_is() {
    init();
    let upright = Printable::of(&block([0.0; 3], [60.0, 5.0, 40.0])).unwrap();
    let (down, size) = best(&upright);
    assert!(down.y.abs() > 0.999, "{down}");
    close(size, [60.0, 40.0, 5.0]);

    let (down, _) = best(&Printable::of(&cube(10.0)).unwrap());
    close(down, [0.0, 0.0, -1.0]);
}

#[test]
fn a_post_lies_down_on_its_back_however_its_faces_are_numbered() {
    init();
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 40.0), (0.0, 40.0)];
    for start in 0..4 {
        let mut corners = corners;
        corners.rotate_left(start);
        let (down, size) = best(&Printable::of(&prism(&corners, 10.0)).unwrap());
        close(down, [0.0, 1.0, 0.0]);
        close(size, [10.0, 40.0, 10.0]);
    }
}

#[test]
fn a_lid_turns_over_and_the_floor_of_a_pocket_is_no_side() {
    init();
    // A lid as modeled in place: a flat top with a lip under it.
    let top = block([0.0, 0.0, 10.0], [50.0, 50.0, 3.0]);
    let lip = block([2.0, 2.0, 6.0], [46.0, 46.0, 4.0]);
    let hollow = block([4.0, 4.0, 6.0], [42.0, 42.0, 4.0]);
    let lid = top.fuse(&lip).unwrap().subtract(&hollow).unwrap();
    let (down, size) = best(&Printable::of(&lid).unwrap());
    close(down, [0.0, 0.0, 1.0]);
    close(size, [50.0, 50.0, 7.0]);
}

#[test]
fn the_feet_of_a_table_count_as_one_side_and_span_the_area_between_them() {
    init();
    let mut table = block([0.0, 0.0, 30.0], [80.0, 80.0, 4.0]);
    for (x, y) in [(0.0, 0.0), (70.0, 0.0), (0.0, 70.0), (70.0, 70.0)] {
        table = table.fuse(&block([x, y, 0.0], [10.0, 10.0, 30.0])).unwrap();
    }
    let table = Printable::of(&table).unwrap();
    let (down, _) = best(&table);
    close(down, [0.0, 0.0, 1.0]);
    let foot = (0..table.faces.len())
        .find(|t| {
            table.triangles[*t]
                .iter()
                .all(|corner| table.vertices[*corner].z.abs() < 1e-9)
        })
        .map(|t| table.faces[t])
        .unwrap();
    let footing = table.footing(foot).unwrap();
    assert!(footing.touches && footing.stands, "{footing:?}");
}

#[test]
fn a_part_never_starts_on_a_side_it_tips_over_on() {
    init();
    // The slanted top reaches far past the small foot, so the part falls over on that foot, and
    // its largest side is one of the two profiles.
    let arm = [
        (0.0, 0.0),
        (10.0, 0.0),
        (100.0, 80.0),
        (100.0, 90.0),
        (0.0, 10.0),
    ];
    let arm = Printable::of(&prism(&arm, 60.0)).unwrap();
    let foot = (0..arm.faces.len())
        .find(|t| {
            arm.triangles[*t]
                .iter()
                .all(|corner| arm.vertices[*corner].z.abs() < 1e-9)
        })
        .map(|t| arm.faces[t])
        .unwrap();
    let footing = arm.footing(foot).unwrap();
    assert!(footing.touches && !footing.stands, "{footing:?}");
    let side = arm.best_side(&Matrix3::identity()).unwrap();
    assert!(arm.footing(side).unwrap().stands);
}

#[test]
fn a_hook_lies_on_its_flank_so_its_lip_does_not_hang_in_the_air() {
    init();
    let outline = [
        (0.0, 0.0),
        (5.0, 0.0),
        (5.0, 20.0),
        (45.0, 20.0),
        (45.0, 40.0),
        (40.0, 40.0),
        (40.0, 25.0),
        (5.0, 25.0),
        (5.0, 80.0),
        (0.0, 80.0),
    ];
    for width in [20.0, 40.0] {
        let hook = Printable::of(&prism(&outline, width)).unwrap();
        // The back is larger and it would stand on that too.
        let back = hook.footing(face_on(&hook, |v| v.x.abs() < 1e-9)).unwrap();
        assert!(back.touches && back.stands, "{back:?}");
        let (down, size) = best(&hook);
        assert!(down.y.abs() > 0.999, "{down}");
        assert!((size[2] - width).abs() < 1e-6, "{size:?}");
    }
}

#[test]
fn a_cup_stands_with_its_opening_up() {
    init();
    // Its walls are larger than its floor, but on one of them the opposite one hangs over.
    let cup = block([0.0; 3], [40.0, 40.0, 60.0])
        .subtract(&block([2.0, 2.0, 2.0], [36.0, 36.0, 60.0]))
        .unwrap();
    let (down, size) = best(&Printable::of(&cup).unwrap());
    close(down, [0.0, 0.0, -1.0]);
    close(size, [40.0, 40.0, 60.0]);
}

#[test]
fn a_plate_lies_flat_also_with_counterbores_and_pockets_on_both_sides() {
    init();
    let mut bored = block([0.0; 3], [100.0, 60.0, 8.0]);
    for (x, z) in [(20.0, -1.0), (50.0, 6.0), (80.0, -1.0), (35.0, 6.0)] {
        let bore = cylinder([x, 30.0, z], 5.0, 3.0);
        bored = bored.subtract(&bore).unwrap();
    }
    // Far less would hang over on its long edge, but it is 60 mm tall on one 8 mm wide.
    let mut pocketed = block([0.0; 3], [100.0, 60.0, 8.0]);
    for z in [-1.0, 6.0] {
        let pocket = block([20.0, 10.0, z], [60.0, 40.0, 3.0]);
        pocketed = pocketed.subtract(&pocket).unwrap();
    }
    for plate in [bored, pocketed] {
        let (down, _) = best(&Printable::of(&plate).unwrap());
        assert!(down.z.abs() > 0.999, "{down}");
    }
}

#[test]
fn a_flat_box_with_rounded_edges_lies_flat() {
    init();
    for (size, radius) in [
        ([100.0, 60.0, 15.0], 3.0),
        ([100.0, 60.0, 20.0], 3.0),
        ([60.0, 40.0, 10.0], 2.0),
        // Low enough on its long edge, which saves too little.
        ([100.0, 60.0, 40.0], 3.0),
    ] {
        let sharp = block([0.0; 3], size);
        let mut fillet = sharp.fillet().unwrap();
        for edge in sharp.edges() {
            fillet.add(radius, &edge).unwrap();
        }
        let (down, laid) = best(&Printable::of(&fillet.build().unwrap()).unwrap());
        close(down, [0.0, 0.0, -1.0]);
        assert!((laid[2] - size[2]).abs() < 0.1, "{laid:?}");
    }
}

#[test]
fn a_shaft_with_a_flat_lies_on_that() {
    init();
    let shaft = cylinder([0.0; 3], 5.0, 100.0)
        .subtract(&block([4.0, -10.0, -1.0], [10.0, 20.0, 102.0]))
        .unwrap();
    let (down, _) = best(&Printable::of(&shaft).unwrap());
    close(down, [1.0, 0.0, 0.0]);
}

#[test]
fn walls_that_lean_out_by_45_degrees_do_not_hang_over() {
    init();
    let tray = [
        (0.0, 0.0),
        (60.0, 0.0),
        (70.0, 10.0),
        (68.0, 10.0),
        (59.0, 1.0),
        (1.0, 1.0),
        (-8.0, 10.0),
        (-10.0, 10.0),
    ];
    // On its flank nothing leans at all, but the floor is larger.
    let (down, _) = best(&Printable::of(&prism(&tray, 10.0)).unwrap());
    close(down, [0.0, 0.0, -1.0]);
}

#[test]
fn the_side_is_found_among_hundreds_of_faces() {
    init();
    let corners: Vec<(f64, f64)> = (0..400)
        .map(|i| {
            let turn = std::f64::consts::TAU * f64::from(i) / 400.0;
            (100.0 * turn.cos(), 100.0 * turn.sin())
        })
        .collect();
    let drum = Printable::of(&prism(&corners, 3000.0)).unwrap();
    assert!(drum.face_count() > 400);
    let (down, _) = best(&drum);
    assert!(down.y.abs() > 0.999, "{down}");
}

/// A ball of `around` by `up` flat faces, as an STL file has it.
fn faceted_ball(around: u32, up: u32) -> Printable {
    use std::fmt::Write as _;
    let corner = |i: u32, j: u32| {
        let turn = std::f64::consts::TAU * f64::from(i % around) / f64::from(around);
        let tilt = std::f64::consts::PI * f64::from(up - j) / f64::from(up);
        let across = 20.0 * tilt.sin();
        [across * turn.cos(), across * turn.sin(), 20.0 * tilt.cos()].map(|v| v as f32)
    };
    let mut file = String::from("solid ball\n");
    for (i, j) in (0..up).flat_map(|j| (0..around).map(move |i| (i, j))) {
        let [a, b, c, d] = [
            corner(i, j),
            corner(i + 1, j),
            corner(i + 1, j + 1),
            corner(i, j + 1),
        ];
        let lower = (j > 0).then_some([a, b, c]);
        let upper = (j + 1 < up).then_some([a, c, d]);
        for corners in lower.into_iter().chain(upper) {
            file += "facet normal 0 0 0\nouter loop\n";
            for [x, y, z] in corners {
                writeln!(file, "vertex {x:e} {y:e} {z:e}").unwrap();
            }
            file += "endloop\nendfacet\n";
        }
    }
    file += "endsolid ball\n";
    let format = FileFormat::Stl(LengthUnit::Millimeter);
    let contents = format.contents(&project::Attachment::new(file.into_bytes()));
    let read = contents.as_ref().as_ref().unwrap();
    Printable::of(&read.flat.solids[0].shape).unwrap()
}

#[test]
fn a_ball_of_many_flat_faces_lies_on_one_and_each_touches_where_nothing_reaches_past_it() {
    init();
    let corners: Vec<(f64, f64)> = (0..60)
        .map(|i| {
            let turn = std::f64::consts::TAU * f64::from(i) / 60.0;
            let reach = if i % 7 == 0 { 18.0 } else { 20.0 };
            (reach * turn.cos(), reach * turn.sin())
        })
        .collect();
    let notched = Printable::of(&prism(&corners, 10.0)).unwrap();
    let ball = faceted_ball(60, 30);
    for body in [&ball, &notched] {
        assert!(body.face_count() > 50);
        let touching = (0..body.faces.len()).filter(|&at| {
            let [a, b, c] = body.triangles[at].map(|corner| body.vertices[corner]);
            let normal = (b - a).cross(&(c - a)).normalize();
            let mut corners = body.vertices.iter();
            let touches = corners.all(|v| normal.dot(&(v - a)) < 0.01);
            let footing = body.footing(body.faces[at]).unwrap();
            assert_eq!(footing.touches, touches, "face {}", body.faces[at]);
            touches
        });
        assert!(touching.count() > 0);
    }
    assert!(!(0..notched.face_count()).all(|face| notched.footing(face).unwrap().touches));
    let side = ball.best_side(&Matrix3::identity()).unwrap();
    let footing = ball.footing(side).unwrap();
    assert!(footing.touches && footing.stands, "{footing:?}");
}

#[test]
fn a_look_for_the_side_that_pauses_often_finds_the_same() {
    init();
    let ball = faceted_ball(24, 12);
    let placed = Matrix3::identity();
    let mut pauses = 0;
    let found = at_once(ball.best_side_in_slices(&placed, async || pauses += 1));
    assert_eq!(found, ball.best_side(&placed));
    // At least one for each face, of which none lies in the plane of another.
    assert!(pauses > 200, "{pauses} pauses");
}

#[test]
fn a_rod_stands_on_its_end_and_a_ball_has_no_side() {
    init();
    let rod = Printable::of(&cylinder([0.0; 3], 5.0, 20.0)).unwrap();
    let (down, size) = best(&rod);
    close(down, [0.0, 0.0, -1.0]);
    assert!((size[2] - 20.0).abs() < 1e-6);
    let curved = (0..3).filter(|face| !rod.is_flat(*face)).count();
    assert_eq!(curved, 1);

    let ball = Printable::of(&ball(6.0)).unwrap();
    assert_eq!(ball.best_side(&Matrix3::identity()), None);
    close(
        ball.laid(&Matrix3::identity(), None).size.map(f64::round),
        [12.0; 3],
    );
}

#[test]
fn a_part_placed_at_a_slant_lies_straight_on_the_plate() {
    init();
    let bar = Printable::of(&block([0.0; 3], [100.0, 10.0, 5.0])).unwrap();
    // Turned by the angle of a 3, 4, 5 triangle around the vertical, then stood up.
    let slant = Matrix3::new(0.8, -0.6, 0.0, 0.6, 0.8, 0.0, 0.0, 0.0, 1.0);
    let upright = Matrix3::new(0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0);
    for placed in [slant, upright, slant * upright] {
        let side = bar.best_side(&placed);
        let mut size = bar.laid(&placed, side).size;
        size[..2].sort_by(f64::total_cmp);
        close(size, [10.0, 100.0, 5.0]);
    }
}

#[test]
fn a_laid_body_stands_on_the_plate_at_its_place() {
    init();
    let bar = Printable::of(&block([-20.0, 7.0, 3.0], [230.0, 5.0, 30.0])).unwrap();
    let narrow = Printer {
        width: 100.0,
        depth: 300.0,
        height: 100.0,
    };
    let laid = bar.laid(&Matrix3::identity(), bar.best_side(&Matrix3::identity()));
    let plate = arrange(&[laid.size], &narrow);
    assert!(plate.places[0].quarter, "it only fits along the depth");
    let location = laid.location(&plate.places[0]);
    let corners: Vec<[f64; 3]> = bar
        .vertices
        .iter()
        .map(|v| location.map(|[a, b, c, d]| a * v.x + b * v.y + c * v.z + d))
        .collect();
    let reach = |axis: usize, pick: fn(f64, f64) -> f64| {
        corners.iter().map(|c| c[axis]).reduce(pick).unwrap()
    };
    close(
        [reach(0, f64::min), reach(1, f64::min), reach(2, f64::min)],
        [35.0, 35.0, 0.0],
    );
    close(
        [reach(0, f64::max), reach(1, f64::max), reach(2, f64::max)],
        [65.0, 265.0, 5.0],
    );
}

#[test]
fn bodies_share_the_plate_without_touching() {
    init();
    let sizes: Vec<[f64; 3]> = (0..9)
        .map(|n| [20.0 + 7.0 * f64::from(n), 60.0 - 5.0 * f64::from(n), 10.0])
        .collect();
    let plate = arrange(&sizes, &PRINTER);
    assert!(!plate.crowded);
    let boxes: Vec<[f64; 4]> = plate
        .places
        .iter()
        .zip(&sizes)
        .map(|(place, size)| {
            let [width, depth] = if place.quarter {
                [size[1], size[0]]
            } else {
                [size[0], size[1]]
            };
            [
                place.at[0],
                place.at[1],
                place.at[0] + width,
                place.at[1] + depth,
            ]
        })
        .collect();
    for (at, a) in boxes.iter().enumerate() {
        assert!(a[0] >= 0.0 && a[1] >= 0.0 && a[2] <= 220.0 && a[3] <= 220.0);
        for b in &boxes[at + 1..] {
            let apart = (b[0] - a[2])
                .max(a[0] - b[2])
                .max(b[1] - a[3])
                .max(a[1] - b[3]);
            assert!(apart > GAP - 1e-9, "{a:?} and {b:?}");
        }
    }
    let least = boxes.iter().map(|b| b[1]).fold(f64::INFINITY, f64::min);
    let most = boxes.iter().map(|b| b[3]).fold(0.0, f64::max);
    assert!((least + most - 220.0).abs() < 1e-9, "in the middle");
}

#[test]
fn too_much_for_the_printer_is_named_and_still_gets_a_place() {
    init();
    assert_eq!(PRINTER.too_large([220.0, 220.0, 250.0]), None);
    assert_eq!(
        PRINTER.too_large([260.0, 20.0, 5.0]),
        Some(Direction::Width)
    );
    assert_eq!(
        PRINTER.too_large([20.0, 260.0, 5.0]),
        Some(Direction::Depth)
    );
    assert_eq!(
        PRINTER.too_large([20.0, 20.0, 260.0]),
        Some(Direction::Height)
    );
    let one = arrange(&[[260.0, 20.0, 5.0]], &PRINTER);
    assert!(!one.crowded, "one part too large is no matter of room");
    assert_eq!(one.places[0].at, [-20.0, 100.0]);

    let many = arrange(&[[100.0, 100.0, 5.0]; 5], &PRINTER);
    assert!(many.crowded);
    let beyond = many.places.iter().filter(|place| place.at[1] > 200.0);
    assert_eq!(beyond.count(), 1, "four of five lie on the plate");
}

/// An angle with a lower and narrower back at its corner, which no mirror image fits on.
fn angle() -> Printable {
    let post = block([0.0; 3], [5.0, 4.0, 30.0]);
    let angle = block([0.0; 3], [40.0, 10.0, 10.0]).fuse(&post).unwrap();
    Printable::of(&angle).unwrap()
}

/// The face of `body` whose corners all have `on` it.
fn face_on(body: &Printable, on: impl Fn(&Vector3<f64>) -> bool) -> usize {
    let mut faces = (0..body.faces.len()).map(|t| body.faces[t]);
    let flat = |face: &usize| {
        let mut own = (0..body.faces.len()).filter(|t| body.faces[*t] == *face);
        own.all(|t| body.triangles[t].iter().all(|c| on(&body.vertices[*c])))
    };
    faces.find(flat).unwrap()
}

#[test]
fn a_laid_body_is_turned_and_never_mirrored() {
    init();
    let body = angle();
    let front = face_on(&body, |v| v.y.abs() < 1e-9);
    let end = face_on(&body, |v| v.x.abs() < 1e-9);
    // Turned by hand: the face looks down, then the least corner goes to the place.
    type Turn = fn(&Vector3<f64>) -> [f64; 3];
    let sides: [(usize, [f64; 3], Turn); 2] = [
        (front, [40.0, 30.0, 10.0], |v| [v.x, 30.0 - v.z, v.y]),
        (end, [30.0, 10.0, 40.0], |v| [30.0 - v.z, v.y, v.x]),
    ];
    for (face, size, turned) in sides {
        let laid = body.laid(&Matrix3::identity(), Some(face));
        let mut lies = laid.size;
        lies[..2].sort_by(|a, b| b.total_cmp(a));
        close(lies, size);
        for quarter in [false, true] {
            let place = model_io::print::Place {
                at: [60.0, 20.0],
                quarter,
            };
            let location = laid.location(&place);
            let turn = Matrix3::from_fn(|row, column| location[row][column]);
            assert!((turn.determinant() - 1.0).abs() < 1e-12, "{turn}");
            assert!((turn * turn.transpose() - Matrix3::identity()).norm() < 1e-12);
            let placed: Vec<Vector3<f64>> = (body.vertices.iter())
                .map(|v| turn * v + Vector3::from_fn(|row, _| location[row][3]))
                .collect();
            // Which way around it lies is free, so each quarter turn of the hand is one.
            let fits = (0..4).any(|quarters| {
                body.vertices.iter().zip(&placed).all(|(vertex, placed)| {
                    let [mut x, mut y, z] = turned(vertex);
                    let (mut width, mut depth) = (size[0], size[1]);
                    for _ in 0..quarters {
                        (x, y) = (depth - y, x);
                        (width, depth) = (depth, width);
                    }
                    (placed - Vector3::new(60.0 + x, 20.0 + y, z)).norm() < 1e-6
                })
            });
            assert!(fits, "face {face}, quarter {quarter}: {location:?}");
        }
    }
}

#[test]
fn a_plane_of_an_imported_file_is_flat_with_its_corners_slightly_off() {
    use occara::step::{read, write, Content, Product};
    init();
    let product = Product {
        name: "Block".into(),
        content: Content::Part(block([0.0; 3], [60.0, 40.0, 8.0]), None),
    };
    let file = String::from_utf8(write(&product).unwrap()).unwrap();
    // The first corner of the file, moved off its three faces.
    let vertex = file.split_once("VERTEX_POINT('',").unwrap().1;
    let point = format!("{} = ", vertex.split_once(')').unwrap().0);
    let line = (file.lines().find(|line| line.starts_with(&point))).unwrap();
    let coordinates = line.split_once(",(").unwrap().1.split_once(')').unwrap().0;
    let moved: Vec<String> = coordinates
        .split(',')
        .map(|value| format!("{:.7}", value.parse::<f64>().unwrap() + 4e-6))
        .collect();
    let file = file.replace(line, &line.replace(coordinates, &moved.join(",")));
    let solid = read(file.as_bytes()).unwrap().solids.remove(0);
    let body = Printable::of(&solid.shape).unwrap();
    let off = |at: f64, ends: [f64; 2]| ends.iter().all(|end| (at - end).abs() > 2e-6);
    assert!(
        body.vertices.iter().any(|v| off(v.z, [0.0, 8.0])),
        "a corner lies off its faces"
    );
    assert!((0..6).all(|face| body.is_flat(face)));
    let (down, size) = best(&body);
    close(down, [0.0, 0.0, -1.0]);
    close(size, [60.0, 40.0, 8.0]);
}

#[test]
fn a_shape_without_triangles_is_no_body_to_print() {
    init();
    let nothing = occara::shape::Compound::builder().build();
    assert!(Printable::of(&nothing).is_err());
}
