//! STL files, each written by our own export or by hand, read as solids, on the web too
//! (`cargo make test-wasm`).

use model_io::mesh_export::{stl, Refinement, Triangles};
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::{read_ahead, FileFormat, TRIANGLES};
use modeling_module::step_error::ImportError;
use occara::geom::{Axis, Direction, PlaneAxis, Point, Transformation, Vector};
use occara::shape::{Edge, Shape, Wire};
use occara::step::ReadWatch;
use project::Attachment;
use wasm_bindgen_test::wasm_bindgen_test;

const MM: FileFormat = FileFormat::Stl(LengthUnit::Millimeter);

fn cylinder(at: [f64; 3], radius: f64, height: f64) -> Shape {
    let axis = PlaneAxis::new(&Point::new(at[0], at[1], at[2]), &Direction::z());
    Shape::cylinder(&axis, radius, height).unwrap()
}

fn block(at: [f64; 3], [x, y, z]: [f64; 3]) -> Shape {
    let corner = |dx: f64, dy: f64| Point::new(at[0] + dx, at[1] + dy, at[2]);
    let corners = [
        corner(0.0, 0.0),
        corner(x, 0.0),
        corner(x, y),
        corner(0.0, y),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let wire = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)]).unwrap();
    let height = Vector::new(0.0, 0.0, z);
    wire.face().unwrap().extrude(&height).unwrap()
}

fn mesh(shape: &Shape) -> Triangles {
    Triangles::of(shape, Refinement::Medium).unwrap()
}

/// `meshes` as a text file.
fn text(meshes: &[Triangles]) -> Vec<u8> {
    text_of(meshes, |_, x| format!("{x:e}"))
}

/// `meshes` as a text file whose numbers `number` writes, given how many triangles come before.
fn text_of(meshes: &[Triangles], number: impl Fn(usize, f32) -> String) -> Vec<u8> {
    let mut file = String::from("solid part\n");
    for mesh in meshes {
        for (index, triangle) in mesh.triangles.iter().enumerate() {
            file += "  facet normal 0 0 0\n    outer loop\n";
            for corner in triangle {
                let [x, y, z] = mesh.vertices[*corner as usize].map(|x| number(index, x));
                file += &format!("      vertex {x} {y} {z}\n");
            }
            file += "    endloop\n  endfacet\n";
        }
    }
    (file + "endsolid part\n").into_bytes()
}

fn read(file: Vec<u8>, format: FileFormat) -> Result<Vec<Shape>, ImportError> {
    let contents = format.contents(&Attachment::new(file));
    let tree = contents.as_ref().as_ref().map_err(Clone::clone)?;
    Ok(tree
        .flat
        .solids
        .iter()
        .map(|solid| solid.shape.clone())
        .collect())
}

fn one(file: Vec<u8>) -> Shape {
    let [solid] = read(file, MM).unwrap().try_into().unwrap();
    assert!(solid.is_valid());
    solid
}

fn counts(shape: &Shape) -> [usize; 3] {
    [
        shape.faces().count(),
        shape.edges().count(),
        shape.vertices().count(),
    ]
}

/// The volumes of the solids of `file`, each of them valid.
#[track_caller]
fn volumes(file: Vec<u8>) -> Vec<f64> {
    let solids = read(file, MM).unwrap();
    assert!(solids.iter().all(Shape::is_valid));
    solids.iter().map(Shape::volume).collect()
}

#[track_caller]
fn assert_volumes(file: Vec<u8>, expected: &[f64]) {
    let volumes = volumes(file);
    assert_eq!(volumes.len(), expected.len(), "{volumes:?}");
    for (volume, expected) in volumes.iter().zip(expected) {
        assert!((volume - expected).abs() < 1e-3 * expected, "{volumes:?}");
    }
}

fn turned(mut mesh: Triangles) -> Triangles {
    for triangle in &mut mesh.triangles {
        triangle.swap(0, 1);
    }
    mesh
}

#[track_caller]
fn assert_close(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} {b}");
}

/// A block with a corner cut out and two holes.
fn bracket() -> Shape {
    let block = block([5.0, 5.0, 0.0], [40.0, 30.0, 20.0]);
    let notch = self::block([25.0, 0.0, 8.0], [30.0, 40.0, 20.0]);
    let l = block.subtract(&notch).unwrap();
    let l = l
        .subtract(&cylinder([35.0, 20.0, -1.0], 4.0, 30.0))
        .unwrap();
    l.subtract(&cylinder([12.0, 20.0, -1.0], 3.0, 30.0))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_block_comes_back_with_its_six_faces() {
    wasm_libc::init();
    let size = [80.0, 40.0, 12.0];
    let file = stl(&[mesh(&block([3.0, -7.0, 11.0], size))]);
    let solid = one(file);
    assert_eq!(counts(&solid), [6, 12, 8]);
    assert_close(solid.volume(), size.iter().product(), 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn flat_areas_become_one_face_with_its_holes_and_round_ones_stay_facets() {
    wasm_libc::init();
    let bracket = bracket();
    let round = bracket.faces().count() - 8;
    assert_eq!(round, 2, "the fixture has 8 flat faces and 2 holes");
    let mesh = mesh(&bracket);
    let solid = one(stl(std::slice::from_ref(&mesh)));
    let facets = counts(&solid)[0] - 8;
    assert!(facets > 40, "{facets}");
    assert_close(solid.volume(), bracket.volume(), 20.0);
    let edges = counts(&solid)[1];
    // Each facet of a hole has two edges along the hole and shares them with the next one, and
    // one edge at each end.
    assert_eq!(edges, 18 + 3 * facets);

    let drilled = solid
        .subtract(&cylinder([20.0, 12.0, -1.0], 2.0, 30.0))
        .unwrap();
    let hole = std::f64::consts::PI * 4.0 * 20.0;
    assert_close(solid.volume() - drilled.volume(), hole, 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_tilted_part_has_the_same_flat_faces() {
    wasm_libc::init();
    let axis = Axis::new(
        &Point::new(1.0, 2.0, 3.0),
        &Direction::new(1.0, 2.0, 0.7).unwrap(),
    );
    let tilt = Transformation::rotation(&axis, 0.83);
    let block = block([200.0, 100.0, 50.0], [80.0, 40.0, 12.0]);
    let tilted = block.transform_op(&tilt).shape().unwrap();
    let solid = one(stl(&[mesh(&tilted)]));
    assert_eq!(counts(&solid), [6, 12, 8]);
    assert_close(solid.volume(), block.volume(), 0.5);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_text_file_reads_like_a_binary_one() {
    wasm_libc::init();
    let mesh = mesh(&bracket());
    let binary = one(stl(std::slice::from_ref(&mesh)));
    let mut text = text(std::slice::from_ref(&mesh));
    // The name of the part in Latin-1, and the words in any case.
    text[6] = 0xE4;
    text[..5].copy_from_slice(b"SOLID");
    let outline = read_ahead(&Attachment::new(text.clone()), &ReadWatch::new());
    assert_eq!(outline.unwrap().unwrap().format, MM);
    let text = one(text);
    assert_eq!(counts(&text), counts(&binary));
    assert_close(text.volume(), binary.volume(), 1e-4);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_unit_scales_the_part_and_its_outline() {
    wasm_libc::init();
    let file = Attachment::new(stl(&[mesh(&block([1.0, 2.0, 3.0], [2.0, 1.0, 0.5]))]));
    let outline = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap();
    assert_eq!((outline.format, outline.faces), (MM, 6));
    for unit in LengthUnit::ALL {
        let factor = unit.millimeters();
        let contents = FileFormat::Stl(unit).contents(&file);
        let solid = contents.as_ref().as_ref().unwrap().flat.solids[0]
            .shape
            .clone();
        assert_close(
            solid.volume(),
            factor * factor * factor,
            1e-6 * factor * factor * factor,
        );
        let outline = outline.clone().in_unit(LengthUnit::Meter).in_unit(unit);
        assert_eq!(outline.format, FileFormat::Stl(unit));
        for (size, mm) in outline.size.into_iter().zip([2.0, 1.0, 0.5]) {
            assert_close(size, mm * factor, 1e-5 * factor);
        }
        for (corner, mm) in outline.corner.into_iter().zip([1.0, 2.0, 3.0]) {
            assert_close(corner, mm * factor, 1e-5 * factor);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_file_facing_inwards_is_turned_around() {
    wasm_libc::init();
    let solid = one(stl(&[turned(mesh(&bracket()))]));
    assert_close(solid.volume(), one(stl(&[mesh(&bracket())])).volume(), 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn each_closed_surface_is_a_solid_or_a_cavity_of_one() {
    wasm_libc::init();
    let hollow = block([0.0; 3], [30.0; 3])
        .subtract(&block([5.0; 3], [10.0; 3]))
        .unwrap();
    let apart = block([50.0, 0.0, 0.0], [10.0; 3]);
    let solids = read(stl(&[mesh(&hollow), mesh(&apart)]), MM).unwrap();
    let volumes: Vec<f64> = solids.iter().map(Shape::volume).collect();
    assert_eq!(solids.len(), 2, "{volumes:?}");
    assert_close(volumes[0], 26_000.0, 1e-6);
    assert_close(volumes[1], 1000.0, 1e-6);
    assert_eq!(counts(&solids[0]), [12, 24, 16]);
}

/// The surfaces of a block of 30 mm with a cavity of 10 mm, a block that fits in with a gap and
/// one that fills it.
fn nested() -> [Triangles; 4] {
    let part = |at, size| mesh(&block([at; 3], [size; 3]));
    [
        part(0.0, 30.0),
        part(5.0, 10.0),
        part(7.0, 5.0),
        part(5.0, 10.0),
    ]
}

#[wasm_bindgen_test(unsupported = test)]
fn a_surface_in_a_body_is_its_cavity_whichever_way_the_triangles_face() {
    wasm_libc::init();
    let [outer, cavity, ..] = nested();
    let hollow = [26_000.0];
    assert_volumes(stl(&[outer.clone(), turned(cavity.clone())]), &hollow);
    // The whole file turned around, then each surface alone.
    assert_volumes(stl(&[turned(outer.clone()), cavity.clone()]), &hollow);
    assert_volumes(stl(&[outer.clone(), cavity.clone()]), &hollow);
    assert_volumes(stl(&[turned(cavity.clone()), turned(outer)]), &hollow);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_body_in_a_cavity_is_a_body() {
    wasm_libc::init();
    let [outer, cavity, inner, filling] = nested();
    let cavity = turned(cavity);
    let loose = [outer.clone(), cavity.clone(), inner];
    assert_volumes(stl(&loose), &[26_000.0, 125.0]);
    assert_volumes(stl(&loose.map(turned)), &[26_000.0, 125.0]);
    assert_volumes(stl(&[outer, cavity, filling]), &[26_000.0, 1000.0]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_cavity_has_a_wall_around_it() {
    wasm_libc::init();
    let part = mesh(&block([0.0; 3], [20.0; 3]));
    let flush = mesh(&block([0.0; 3], [10.0; 3]));
    let volumes = [8000.0, 1000.0];
    assert_volumes(stl(&[part.clone(), flush.clone()]), &volumes);
    assert_volumes(
        stl(&[turned(part.clone()), turned(flush.clone())]),
        &volumes,
    );
    assert_volumes(stl(&[part.clone(), turned(flush.clone())]), &volumes);
    // Each triangle once per side.
    let both = [flush.clone(), turned(flush)];
    assert_volumes(stl(&both), &[1000.0]);
    let [first, second] = both;
    assert_volumes(stl(&[second, part, first]), &volumes);
}

#[wasm_bindgen_test(unsupported = test)]
fn bodies_that_overlap_stay_bodies_of_their_own() {
    wasm_libc::init();
    // Two blocks around one hinge, turned into each other.
    let hinge = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    let part = block([0.0; 3], [20.0, 20.0, 10.0]);
    let fixed = mesh(&part);
    for angle in [0.4, 0.8, 1.2] {
        let moved = part.transform_op(&Transformation::rotation(&hinge, angle));
        let moved = mesh(&moved.shape().unwrap());
        for pair in [
            [fixed.clone(), moved.clone()],
            [moved.clone(), fixed.clone()],
            [fixed.clone(), turned(moved.clone())],
        ] {
            assert_volumes(stl(&pair), &[4000.0; 2]);
        }
    }

    // A pyramid whose tip alone sticks out of a tilted block. No triangle names the tip first.
    let tilt = Transformation::rotation(&hinge, std::f64::consts::FRAC_PI_4);
    let tilted = mesh(&part.transform_op(&tilt).shape().unwrap());
    let pyramid = Triangles {
        vertices: vec![
            [-2.0, 8.0, 2.0],
            [2.0, 8.0, 2.0],
            [0.0, 12.0, 2.0],
            [13.0, 4.0, 5.0],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
    };
    assert_volumes(stl(&[tilted, pyramid]), &[4000.0, 8.0]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_small_part_far_from_the_origin_keeps_its_faces() {
    wasm_libc::init();
    let at = 1_000_000.0;
    let far = |size: f64| mesh(&block([at, 0.0, 0.0], [size, 10.0, 10.0]));
    let step = [mesh(&block([at, 0.0, 10.0], [2.0, 10.0, 2.0])), far(10.0)];
    assert_volumes(stl(&step), &[40.0, 1000.0]);
    // Text keeps more digits than a binary file has.
    let exact = |x: f32| match f64::from(x) {
        x if x > 1000.0 => format!("{:.4}", at + (x - at) / 100.0 + 0.0123),
        x => format!("{:.4}", x / 100.0),
    };
    let small = text_of(&[far(10.0)], |_, x| exact(x));
    assert_volumes(small, &[0.001]);
}

/// Numbers of six digits, those of every second triangle cut off and the others rounded up, so
/// corners that are one lie up to a step apart in each direction.
fn six_digits(triangle: usize, x: f32) -> String {
    let x = f64::from(x);
    if x == 0.0 {
        return "0".into();
    }
    let (mut step, mut decimals) = (1e-5, 5);
    while x.abs() >= step * 1e6 {
        (step, decimals) = (step * 10.0, decimals - 1);
    }
    let steps = x / step;
    let steps = if triangle.is_multiple_of(2) {
        steps.floor()
    } else {
        steps.ceil()
    };
    format!("{:.decimals$}", steps * step)
}

#[wasm_bindgen_test(unsupported = test)]
fn corners_a_step_of_their_numbers_apart_still_meet() {
    wasm_libc::init();
    let exact = mesh(&bracket());
    let solid = one(stl(std::slice::from_ref(&exact)));

    let axis = Axis::new(
        &Point::new(1.0, 2.0, 3.0),
        &Direction::new(1.0, 2.0, 0.7).unwrap(),
    );
    let tilt = Transformation::rotation(&axis, 0.83);
    let tilted = mesh(&bracket().transform_op(&tilt).shape().unwrap());
    let rounded = one(text_of(std::slice::from_ref(&tilted), six_digits));
    assert_eq!(counts(&rounded), counts(&solid));
    assert_close(rounded.volume(), solid.volume(), 2.0);

    // One corner of every tenth triangle moves by the last bit of its number.
    let mut file = stl(&[tilted]);
    let triangles = exact.triangles.len();
    for triangle in (0..triangles).step_by(10) {
        let at = 84 + 50 * triangle + 12;
        let x = f32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        file[at..at + 4].copy_from_slice(&f32::from_bits(x.to_bits() + 1).to_le_bytes());
    }
    let moved = one(file);
    assert_eq!(counts(&moved), counts(&solid));
    assert_close(moved.volume(), solid.volume(), 0.1);
}

#[wasm_bindgen_test(unsupported = test)]
fn bodies_that_touch_stay_bodies_of_their_own() {
    wasm_libc::init();
    let cube = |x: f64, y: f64, z: f64| mesh(&block([x, y, z], [10.0; 3]));
    let low = cube(0.0, 0.0, 0.0);
    let on_top = cube(0.0, 0.0, 10.0);
    let along_an_edge = cube(10.0, 0.0, 10.0);
    let at_a_corner = cube(10.0, 10.0, 10.0);
    assert_volumes(stl(&[low.clone(), low.clone()]), &[1000.0; 2]);
    for other in [&on_top, &along_an_edge, &at_a_corner] {
        let pair = [low.clone(), other.clone()];
        assert_volumes(stl(&pair), &[1000.0; 2]);
        assert_volumes(stl(&pair.clone().map(turned)), &[1000.0; 2]);
        let [low, other] = pair;
        assert_volumes(stl(&[low, turned(other)]), &[1000.0; 2]);
    }
    let plate = mesh(&block([0.0; 3], [20.0, 20.0, 10.0]));
    let half = mesh(&block([0.0, 0.0, 10.0], [20.0, 10.0, 10.0]));
    assert_volumes(stl(&[plate, turned(half)]), &[4000.0, 2000.0]);
    let other = mesh(&block([50.0, 0.0, 0.0], [20.0; 3]));
    let stack = [other, turned(low.clone()), turned(on_top.clone())];
    assert_volumes(stl(&stack), &[8000.0, 1000.0, 1000.0]);
    let all = [low, on_top, along_an_edge, at_a_corner];
    for solid in read(stl(&all), MM).unwrap() {
        assert_eq!(counts(&solid), [6, 12, 8]);
    }
    // The triangles in another order, those of a body no longer in a row.
    let file = stl(&all);
    let mut mixed = file[..84].to_vec();
    for triangle in 0..48 {
        let at = 84 + 50 * (triangle * 29 % 48);
        mixed.extend(&file[at..at + 50]);
    }
    assert_volumes(mixed, &[1000.0; 4]);
}

#[wasm_bindgen_test(unsupported = test)]
fn round_and_tilted_bodies_that_touch_stay_apart() {
    wasm_libc::init();
    let axis = Axis::new(
        &Point::new(1.0, 2.0, 3.0),
        &Direction::new(1.0, 2.0, 0.7).unwrap(),
    );
    let tilt = Transformation::rotation(&axis, 0.83);
    let bodies = [
        cylinder([0.0; 3], 10.0, 5.0),
        cylinder([0.0, 0.0, 5.0], 10.0, 7.0),
        block([-10.0, -10.0, 12.0], [20.0, 20.0, 5.0]),
        block([-10.0, -10.0, 17.0], [20.0, 10.0, 5.0]),
        block([-10.0, 0.0, 17.0], [20.0, 10.0, 5.0]),
    ];
    let tilted = bodies.each_ref().map(|body| {
        let tilted = body.transform_op(&tilt).shape().unwrap();
        mesh(&tilted)
    });
    let alone = tilted
        .each_ref()
        .map(|body| one(stl(std::slice::from_ref(body))));
    let together = read(stl(&tilted), MM).unwrap();
    assert_eq!(together.len(), alone.len());
    for (solid, alone) in together.iter().zip(&alone) {
        assert!(solid.is_valid());
        assert_eq!(counts(solid), counts(alone));
        assert_close(solid.volume(), alone.volume(), 1e-9);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_that_touches_itself_along_an_edge_stays_one() {
    wasm_libc::init();
    let cut = |shape: &Shape, at, size| shape.subtract(&block(at, size)).unwrap();
    let whole = block([0.0; 3], [30.0; 3]);
    let step = cut(&whole, [-1.0, -1.0, 20.0], [16.0, 16.0, 20.0]);
    let steps = cut(&step, [15.0, 15.0, 20.0], [16.0, 16.0, 20.0]);
    let volume = steps.volume();
    assert_close(volume, 27_000.0 - 2.0 * 15.0 * 15.0 * 10.0, 1e-6);
    let solid = one(stl(&[mesh(&steps)]));
    assert_close(solid.volume(), volume, 1e-6);
    let drilled = solid
        .subtract(&cylinder([15.0, 15.0, -1.0], 2.0, 40.0))
        .unwrap();
    assert_close(
        solid.volume() - drilled.volume(),
        std::f64::consts::PI * 4.0 * 25.0,
        1e-3,
    );

    let cavity = |at| turned(mesh(&block(at, [5.0; 3])));
    let cavities = [mesh(&whole), cavity([5.0; 3]), cavity([10.0, 10.0, 5.0])];
    assert_volumes(stl(&cavities), &[27_000.0 - 250.0]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_surface_no_solid_can_have_is_refused() {
    wasm_libc::init();
    // A ring whose ends share an edge.
    let cut = |shape: &Shape, at, size| shape.subtract(&block(at, size)).unwrap();
    let plate = block([0.0; 3], [30.0, 30.0, 10.0]);
    let ring = cut(&plate, [10.0, 10.0, -1.0], [10.0, 10.0, 12.0]);
    let ring = cut(&ring, [20.0, 20.0, -1.0], [11.0, 11.0, 12.0]);
    let error = read(stl(&[mesh(&ring)]), MM).unwrap_err();
    assert_eq!(error, ImportError::MeetsItself);
    assert_eq!(
        error.to_string(),
        "The mesh is no solid: it touches itself along an edge. \
         Leave a gap there or join the parts, then export it again."
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_body_thinner_than_the_numbers_round_is_left_out() {
    wasm_libc::init();
    let part = mesh(&block([0.0; 3], [1000.0; 3]));
    let crumb = mesh(&block([400.0, 300.0, 1100.0], [0.0005; 3]));
    let mut sheet = mesh(&block([0.0, 0.0, 1200.0], [50.0, 50.0, 1.0]));
    for vertex in &mut sheet.vertices {
        vertex[2] = 1200.0;
    }
    let file = stl(&[crumb, part, sheet.clone()]);
    assert_volumes(file.clone(), &[1e9]);
    let outline = read_ahead(&Attachment::new(file), &ReadWatch::new());
    assert!(outline.unwrap().unwrap().skipped > 1);
    let alone = read_ahead(&Attachment::new(stl(&[sheet])), &ReadWatch::new());
    assert_eq!(alone.unwrap(), Err(ImportError::ThinMesh));
}

#[wasm_bindgen_test(unsupported = test)]
fn every_unit_finds_the_same_faces() {
    wasm_libc::init();
    // A part of 40 mm in meters, some of its corners almost 1e-5 of its size apart.
    let mut mesh = mesh(&bracket());
    for vertex in &mut mesh.vertices {
        *vertex = vertex.map(|x| x * 0.001);
    }
    let apart = text_of(std::slice::from_ref(&mesh), |triangle, x| {
        let off = if triangle % 7 == 0 { 3e-7 } else { 0.0 };
        format!("{:.9}", f64::from(x) + off)
    });
    for file in [stl(&[mesh]), apart] {
        let file = Attachment::new(file);
        let outline = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap();
        for unit in LengthUnit::ALL {
            let contents = FileFormat::Stl(unit).contents(&file);
            let solids = &contents.as_ref().as_ref().unwrap().flat.solids;
            assert_eq!(solids.len(), 1);
            assert_eq!(solids[0].shape.faces().count(), outline.faces, "{unit:?}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn many_bodies_come_in_and_a_stopped_read_keeps_nothing() {
    wasm_libc::init();
    let part = mesh(&block([0.0; 3], [2.0; 3]));
    let parts: Vec<Triangles> = (0..1600u16)
        .map(|i| {
            let mut part = part.clone();
            for [x, y, _] in &mut part.vertices {
                *x += 3.0 * f32::from(i % 40);
                *y += 3.0 * f32::from(i / 40);
            }
            part
        })
        .collect();
    let file = Attachment::new(stl(&parts));
    let watch = ReadWatch::new();
    watch.stop();
    assert!(read_ahead(&file, &watch).is_none());
    let outline = read_ahead(&file, &ReadWatch::new()).unwrap().unwrap();
    assert_eq!(outline.faces, 9600);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_open_mesh_names_how_many_edges_are_open() {
    wasm_libc::init();
    let mut open = mesh(&bracket());
    open.triangles.pop();
    let error = read(stl(&[open]), MM).unwrap_err();
    assert_eq!(error, ImportError::OpenMesh(3));
    assert_eq!(
        error.to_string(),
        "The mesh is not closed, so it is no solid: 3 of its edges do not join two triangles. \
         Repair it in the program it comes from."
    );

    // Three triangles at one edge.
    let mut fin = mesh(&block([0.0; 3], [10.0; 3]));
    let [a, b, _] = fin.triangles[0];
    let tip = u32::try_from(fin.vertices.len()).unwrap();
    fin.vertices.push([-5.0, -6.0, -7.0]);
    fin.triangles.push([a, b, tip]);
    let error = read(stl(&[fin]), MM).unwrap_err();
    assert_eq!(error, ImportError::OpenMesh(3));
}

#[wasm_bindgen_test(unsupported = test)]
fn triangles_that_face_different_ways_get_a_message_of_their_own() {
    wasm_libc::init();
    let mut mesh = mesh(&bracket());
    mesh.triangles[4].swap(0, 1);
    let error = read(stl(&[mesh]), MM).unwrap_err();
    assert_eq!(error, ImportError::TurnedTriangles(3));
    assert_eq!(
        error.to_string(),
        "The mesh is no solid: at 3 of its edges the triangles face different ways. \
         Repair it in the program it comes from."
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_mesh_of_too_many_triangles_is_refused_with_its_count() {
    wasm_libc::init();
    let mut many = mesh(&block([0.0; 3], [1.0; 3]));
    many.triangles = many
        .triangles
        .iter()
        .copied()
        .cycle()
        .take(310_000)
        .collect();
    for file in [
        stl(std::slice::from_ref(&many)),
        text(std::slice::from_ref(&many)),
    ] {
        assert_eq!(
            read(file, MM).unwrap_err(),
            ImportError::ManyTriangles(310_000)
        );
    }
    assert_eq!(TRIANGLES, 20_000);
    assert_eq!(
        ImportError::ManyTriangles(310_000).to_string(),
        "The mesh has 310,000 triangles. Hinagata can turn up to 20,000 into a solid. Export it with fewer."
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_damaged_file_is_not_readable() {
    wasm_libc::init();
    let mesh = mesh(&bracket());
    let (binary, text) = (
        stl(std::slice::from_ref(&mesh)),
        text(std::slice::from_ref(&mesh)),
    );
    let mut infinite = binary.clone();
    infinite[96..100].copy_from_slice(&f32::INFINITY.to_le_bytes());
    let huge = text_of(std::slice::from_ref(&mesh), |_, x| {
        format!("{:e}", f64::from(x) * 1e155)
    });
    let damaged = [
        huge,
        binary[..binary.len() - 7].to_vec(),
        text[..text.len() / 2].to_vec(),
        infinite,
        b"solid nothing\nendsolid nothing\n".to_vec(),
        b"solid x\nfacet normal 0 0 1\nouter loop\nvertex 1 2\nendloop\nendfacet\nendsolid x\n"
            .to_vec(),
        stl(&[]),
    ];
    for file in damaged {
        let file = Attachment::new(file);
        let outline = read_ahead(&file, &ReadWatch::new()).unwrap();
        assert_eq!(outline, Err(ImportError::Unreadable));
    }
}
