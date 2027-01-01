#![cfg(not(target_arch = "wasm32"))]

mod common;

use model_io::mesh_export::{
    obj, obj_with_suffix_limit, stl, three_mf, volume_error, Base, Body, Object, Refinement,
    ShadedTriangles, Triangles, TrianglesError,
};
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use std::collections::HashMap;

#[test]
fn cube_stl_encloses_its_volume() {
    let triangles = Triangles::of(&common::cube(10.0), Refinement::Medium).unwrap();
    assert_eq!(triangles.vertices.len(), 8, "faces share their corners");
    let bytes = stl(&[triangles]);

    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(count, 12);
    assert_eq!(bytes.len(), 84 + 50 * count);
    let volume: f64 = bytes[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .map(|record| {
            let value = |i: usize| {
                f64::from(f32::from_le_bytes(
                    record[4 * i..4 * i + 4].try_into().unwrap(),
                ))
            };
            let corner =
                |c: usize| nalgebra::Vector3::new(value(c * 3), value(c * 3 + 1), value(c * 3 + 2));
            corner(1).dot(&corner(2).cross(&corner(3))) / 6.0
        })
        .sum();
    assert!((volume - 1000.0).abs() < 1e-3, "volume {volume}");
}

/// A prism `height` mm high over the rectangle from `min` to `max` in the plane at height `z`.
fn block(min: [f64; 2], max: [f64; 2], z: f64, height: f64) -> occara::shape::Shape {
    use occara::geom::{Point, Vector};
    use occara::shape::{Edge, Wire};
    let corners = [
        (min[0], min[1]),
        (max[0], min[1]),
        (max[0], max[1]),
        (min[0], max[1]),
    ]
    .map(|(x, y)| Point::new(x, y, z));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, height))
        .unwrap()
}

#[test]
fn corners_weld_whatever_the_sign_of_a_zero() {
    // Corners at x = -1e-46 and 1e-46 become -0.0 and 0.0 in f32.
    let left = block([-10.0, 0.0], [-1e-46, 10.0], 0.0, 10.0);
    let right = block([1e-46, 0.0], [10.0, 10.0], 0.0, 10.0);
    let both = occara::shape::Compound::builder()
        .add(&left)
        .add(&right)
        .build();
    let triangles = Triangles::of(&both, Refinement::Medium).unwrap();
    assert_eq!(
        triangles.vertices.len(),
        12,
        "the blocks share the four corners where they touch"
    );
}

#[test]
fn rounding_can_remove_a_floor_without_dropping_triangles() {
    use occara::step::IDENTITY;

    // At this same distance an intact cube still fits the file exactly.
    let cube = common::cube(1.);
    let source = cube.mesh_mapped(Refinement::Medium.deflection()).unwrap();
    let mut translated = IDENTITY;
    translated[2][3] = 900_000.;
    let mut file = Triangles::of(&cube, Refinement::Medium)
        .unwrap()
        .placed(&translated);
    assert_eq!(volume_error(&source, &file), Some(0.));
    file.triangles[0][0] = u32::MAX;
    assert_eq!(volume_error(&source, &file), None);

    for z in [0., 900_000.] {
        let outer = block([0., 0.], [1., 1.], z, 1.);
        let cavity = block([0.02, 0.02], [0.98, 0.98], z + 0.02, 1.);
        let shell = outer.subtract(&cavity).unwrap();
        let source = shell.mesh_mapped(Refinement::Medium.deflection()).unwrap();
        let mut place = IDENTITY;
        place[2][3] = 900_000. - z;
        let file = Triangles::of(&shell, Refinement::Medium)
            .unwrap()
            .placed(&place);
        assert_eq!(source.indices().len(), file.triangles.len() * 3);
        let point =
            |index: u32| nalgebra::Vector3::from(file.vertices[index as usize].map(f64::from));
        let origin = point(0);
        let volume: f64 = file
            .triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle.map(|index| point(index) - origin);
                a.dot(&b.cross(&c)) / 6.
            })
            .sum();
        assert!((shell.volume() - 0.096832).abs() < 1e-6);
        assert!((volume - 0.0784).abs() < 1e-6);
        let error = volume_error(&source, &file).unwrap();
        assert!((error - (0.096832 - volume) / 0.096832).abs() < 1e-6);
    }
}

#[test]
fn triangles_too_small_for_f32_are_dropped() {
    // At 1e6 mm an f32 steps by 0.0625 mm, so the 0.01 mm sides of this slab collapse.
    let slab = block([0.0, 0.0], [10.0, 10.0], 1e6, 0.01);
    let triangles = Triangles::of(&slab, Refinement::Medium).unwrap();
    assert_eq!(triangles.vertices.len(), 4, "top and bottom coincide");
    assert_eq!(triangles.triangles.len(), 4, "only top and bottom remain");
    assert!(triangles
        .triangles
        .iter()
        .all(|[a, b, c]| a != b && b != c && a != c));
}

/// Two parts whose names need escaping in XML, the second placed by a turn and a shift, with one degenerate triangle.
fn two_parts() -> Vec<Body> {
    let wedge = Triangles {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [12.5, 0.0, 0.0],
            [0.0, 7.25, 0.0],
            [0.0, 0.0, -3.0],
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    };
    let sliver = Triangles {
        vertices: vec![[1.0, 1.0, 1.0], [2.0, 2.0, 2.0], [3.0, 3.0, 3.0]],
        triangles: vec![[0, 1, 2]],
    };
    let turned = [
        [0.0, -1.0, 0.0, 10.0],
        [1.0, 0.0, 0.0, -0.5],
        [0.0, 0.0, 1.0, 1.0 / 3.0],
    ];
    let body = |name: &str, triangles| Body {
        name: name.into(),
        base: None,
        triangles,
    };
    vec![
        body("Wedge <A> & \"B\"", wedge.clone()),
        body("Sliver", sliver),
        body("Wedge turned", wedge.placed(&turned)),
    ]
}

/// The bytes of `data/<file>`, which `CADARA_RECORD=1` writes from `now`.
fn recorded(file: &str, now: &[u8]) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(file);
    if std::env::var_os("CADARA_RECORD").is_some_and(|v| v == "1") {
        std::fs::write(&path, now).unwrap();
        panic!("Wrote {file}, run again without CADARA_RECORD to check it.");
    }
    std::fs::read(&path).unwrap()
}

#[test]
fn stl_bytes_stay_as_recorded() {
    let parts: Vec<Triangles> = two_parts().into_iter().map(|o| o.triangles).collect();
    let bytes = stl(&parts);
    assert!(bytes == recorded("two-parts.stl", &bytes));
}

#[test]
fn three_mf_bytes_stay_as_recorded() {
    let objects: Vec<Object> = two_parts().into_iter().map(Object::from).collect();
    let bytes = three_mf(&objects);
    assert!(bytes == recorded("two-parts.3mf", &bytes));
}

/// One object of an OBJ file.
#[derive(Default)]
struct ObjObject {
    name: String,
    /// The place and normal of each corner of each triangle.
    triangles: Vec<[([f64; 3], [f64; 3]); 3]>,
    /// The vertex numbers of each triangle.
    vertices: Vec<[usize; 3]>,
}

fn read_obj(bytes: &[u8]) -> Vec<ObjObject> {
    let (mut vertices, mut normals) = (Vec::new(), Vec::new());
    let mut objects: Vec<ObjObject> = Vec::new();
    for line in std::str::from_utf8(bytes).unwrap().lines() {
        let (key, rest) = line.split_once(' ').unwrap();
        let numbers = || -> [f64; 3] {
            let numbers: Vec<f64> = rest.split(' ').map(|n| n.parse().unwrap()).collect();
            numbers.try_into().unwrap()
        };
        match key {
            "#" => {}
            "o" => objects.push(ObjObject {
                name: rest.into(),
                ..ObjObject::default()
            }),
            "v" => vertices.push(numbers()),
            "vn" => normals.push(numbers()),
            "f" => {
                let corners: Vec<(usize, usize)> = rest
                    .split(' ')
                    .map(|corner| {
                        let (vertex, normal) = corner.split_once("//").unwrap();
                        (vertex.parse().unwrap(), normal.parse().unwrap())
                    })
                    .collect();
                let corners: [(usize, usize); 3] = corners.try_into().unwrap();
                let object = objects.last_mut().unwrap();
                object.vertices.push(corners.map(|(vertex, _)| vertex));
                object.triangles.push(
                    corners.map(|(vertex, normal)| (vertices[vertex - 1], normals[normal - 1])),
                );
            }
            _ => panic!("unknown line {line}"),
        }
    }
    objects
}

/// Panics unless every edge runs once each way, as in the mesh of a solid.
fn assert_closed(object: &ObjObject) {
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for [a, b, c] in &object.vertices {
        for edge in [(*a, *b), (*b, *c), (*c, *a)] {
            *edges.entry(edge).or_default() += 1;
        }
    }
    for ((from, to), count) in &edges {
        assert_eq!(*count, 1, "{} {from} {to}", object.name);
        assert_eq!(
            edges.get(&(*to, *from)),
            Some(&1),
            "{} is open",
            object.name
        );
    }
}

fn assert_near(actual: [f64; 3], wanted: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(wanted) {
        assert!((a - b).abs() < 1e-3, "{actual:?} vs {wanted:?}");
    }
}

/// A cylinder with radius 5 and height 20 on the origin.
fn cylinder() -> occara::shape::Shape {
    use occara::geom::{Direction, Point};
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    occara::shape::Shape::cylinder(&base, 5.0, 20.0).unwrap()
}

fn shaded(shape: &occara::shape::Shape) -> ShadedTriangles {
    ShadedTriangles::of(shape, Refinement::Medium).unwrap()
}

#[test]
fn an_obj_cylinder_is_smooth_around_and_sharp_at_its_rims_where_it_is_placed() {
    // Turned so that its axis runs along X, then moved.
    let lying = [
        [0.0, 0.0, 1.0, 100.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, -7.0],
    ];
    let file = obj(&[
        ("Upright".into(), shaded(&cylinder())),
        ("Lying".into(), shaded(&cylinder()).placed(&lying)),
    ]);
    let objects = read_obj(&file);
    let [upright, lying] = objects.as_slice() else {
        panic!("{} objects", objects.len());
    };
    let mut walls = 0;
    for (up, lie) in upright.triangles.iter().zip(&lying.triangles) {
        let cap = up.iter().all(|(at, _)| (at[2] - up[0].0[2]).abs() < 1e-6);
        walls += usize::from(!cap);
        for ((at, normal), (lie_at, lie_normal)) in up.iter().zip(lie) {
            let [x, y, z] = *at;
            assert_near(*lie_at, [z + 100.0, x, y - 7.0]);
            let wanted = if cap {
                [0.0, 0.0, (z - 10.0).signum()]
            } else {
                [x / 5.0, y / 5.0, 0.0]
            };
            assert_near(*normal, wanted);
            assert_near(*lie_normal, [wanted[2], wanted[0], wanted[1]]);
        }
    }
    assert!(walls > 20 && walls < upright.triangles.len());
    assert_closed(upright);
    assert_closed(lying);
}

#[test]
fn an_obj_box_shares_its_corners_and_keeps_its_edges_sharp() {
    let file = obj(&[("Box".into(), shaded(&common::cube(10.0)))]);
    let lines = |start: &str| {
        let text = std::str::from_utf8(&file).unwrap();
        text.lines().filter(|l| l.starts_with(start)).count()
    };
    assert_eq!((lines("v "), lines("vn "), lines("f ")), (8, 6, 12));
    let [cube] = &read_obj(&file)[..] else {
        panic!("one object");
    };
    assert_closed(cube);
    for corners in &cube.triangles {
        let [a, b, c] = corners.map(|(at, _)| nalgebra::Vector3::from(at));
        let flat = (b - a).cross(&(c - a)).normalize();
        for (_, normal) in corners {
            assert_near(*normal, flat.into());
        }
    }
}

#[test]
fn an_obj_cone_has_a_normal_at_its_tip() {
    use occara::geom::{Direction, Point};
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let cone = occara::shape::Shape::cone(&base, 5.0, 0.0, 5.0).unwrap();
    let file = obj(&[("Cone".into(), shaded(&cone))]);
    let [cone] = &read_obj(&file)[..] else {
        panic!("one cone");
    };
    assert_closed(cone);
    let mut tip = false;
    for corners in &cone.triangles {
        let [a, b, c] = corners.map(|(at, _)| nalgebra::Vector3::from(at));
        let front = (b - a).cross(&(c - a));
        for (at, normal) in corners {
            let normal = nalgebra::Vector3::from(*normal);
            assert!((normal.norm() - 1.0).abs() < 1e-3, "{normal:?}");
            if (at[2] - 5.0).abs() < 1e-6 {
                assert_near(*at, [0.0, 0.0, 5.0]);
                assert!(normal.dot(&front) > 0.0, "{normal:?} faces inward");
                tip = true;
            }
        }
    }
    assert!(tip, "a triangle reaches the tip");
}

#[test]
fn obj_budget_counts_the_suffix_chosen_after_sanitizing_and_skipping_reserved_names() {
    let mut names = vec!["a b".to_owned(), "a#b".to_owned()];
    names.extend((2..10).map(|i| format!("a_b_{i}")));
    let parts: Vec<_> = names
        .into_iter()
        .map(|name| (name, ShadedTriangles::default()))
        .collect();
    assert!(obj_with_suffix_limit(&parts, 2).is_none());
    let exact = obj_with_suffix_limit(&parts, 3).unwrap();
    assert_eq!(exact, obj(&parts));
    assert!(std::str::from_utf8(&exact)
        .unwrap()
        .contains("\no a_b_10\n"));
}

#[test]
fn obj_names_stay_whole_and_apart_in_readers_that_cut_at_a_space_or_a_number_sign() {
    let names = [
        "Bolt #4",
        "Lid",
        "Lid 2",
        "Lid",
        "F\u{fc}\u{df}e",
        "Back\\",
        "a\nb",
    ];
    let parts = names.map(|name| (name.to_owned(), shaded(&common::cube(1.0))));
    let read: Vec<String> = read_obj(&obj(&parts)).into_iter().map(|o| o.name).collect();
    assert_eq!(
        read,
        [
            "Bolt__4",
            "Lid",
            "Lid_2",
            "Lid_3",
            "F\u{fc}\u{df}e",
            "Back_",
            "a_b"
        ]
    );
}

/// The model of a 3MF package.
fn model(package: Vec<u8>) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package)).unwrap();
    std::io::read_to_string(archive.by_name("3D/3dmodel.model").unwrap()).unwrap()
}

#[test]
fn three_mf_bodies_name_the_material_they_share() {
    let base = |name: &str, color| {
        Some(Base {
            name: name.into(),
            color,
        })
    };
    let mut bodies = two_parts();
    bodies.push(bodies[0].clone());
    bodies[0].base = base("Red & \"hot\"", [255, 10, 0]);
    bodies[2].base = base("St\u{1}ee\u{ffff}l\n", [0x8a, 0x8d, 0x91]);
    bodies[3].base = bodies[0].base.clone();
    let mut objects: Vec<Object> = bodies.into_iter().map(Object::from).collect();
    let nested = objects.split_off(2);
    objects.push(Object {
        name: "Both".into(),
        bodies: nested
            .into_iter()
            .flat_map(|object| object.bodies)
            .collect(),
    });
    let model = model(three_mf(&objects));

    let (resources, _) = model.split_once("<object ").unwrap();
    let group = concat!(
        "<resources>\n",
        r#"<basematerials id="6">"#,
        "\n",
        r##"<base name="Red &amp; &quot;hot&quot;" displaycolor="#FF0A00"/>"##,
        "\n",
        r##"<base name="Steel" displaycolor="#8A8D91"/>"##,
        "\n</basematerials>\n",
    );
    assert!(resources.ends_with(group), "{resources}");
    let opened: Vec<&str> = model
        .split("<object ")
        .skip(1)
        .map(|object| object.split_once('>').unwrap().0)
        .map(|tag| tag.split_once("type=\"model\"").unwrap().1)
        .collect();
    assert_eq!(
        opened,
        [
            r#" pid="6" pindex="0""#,
            "",
            r#" pid="6" pindex="1""#,
            r#" pid="6" pindex="0""#,
            "",
        ]
    );
}

#[test]
fn a_flat_face_too_large_to_mesh_fails_instead_of_taking_all_memory() {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let disc = Shape::cylinder(&axis, 4e6, 10.0).unwrap();
    assert_eq!(Triangles::planned(&disc, Refinement::Medium), Ok(None));
    let refused = Some(TrianglesError::TooLarge);
    assert_eq!(Triangles::of(&disc, Refinement::Medium).err(), refused);
    assert_eq!(
        ShadedTriangles::of(&disc, Refinement::Medium).err(),
        refused
    );
}
