//! The objects of an exported 3MF file: which bodies a slicer keeps together and their names.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::PART;
use common::three_mf::{read, Object};
use occara::geom::{Direction, Point};
use occara::shape::Shape;
use occara::step::{Content, Location, Product, IDENTITY};
use std::path::PathBuf;
use workspace_kit::export::{remote, write, Choices, Format, Progress};

/// The choices of a 3MF export.
fn three_mf() -> Choices {
    Choices {
        format: Format::ThreeMf,
        ..Choices::default()
    }
}

fn file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("cadara-3mf-{name}-{}.3mf", std::process::id()))
}

/// The objects of `product` written on the desktop, which the web's worker writes too.
fn objects(name: &str, product: &Product) -> Vec<Object> {
    let path = file(name);
    write(product, three_mf(), &path, &Progress::default()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let request = remote::request(std::slice::from_ref(product), false, None, three_mf()).unwrap();
    let objects = read(&bytes);
    assert_eq!(objects, read(&remote::serve(&request).unwrap()));
    objects
}

/// An upright rod around `x` between two heights.
fn rod(name: &str, x: f64, radius: f64, heights: [f64; 2]) -> Product {
    let base = Point::new(x, 0.0, heights[0]).plane_axis_with(&Direction::z());
    Product {
        name: name.into(),
        content: Content::Part(
            Shape::cylinder(&base, radius, heights[1] - heights[0]).unwrap(),
            None,
        ),
    }
}

fn part(name: &str, bodies: Vec<Product>) -> Product {
    Product {
        name: name.into(),
        content: Content::Bodies {
            placed: None,
            bodies,
        },
    }
}

fn assembly(name: &str, parts: Vec<(Location, Product)>) -> Product {
    Product {
        name: name.into(),
        content: Content::Assembly(parts),
    }
}

fn along_x(x: f64) -> Location {
    let mut location = IDENTITY;
    location[0][3] = x;
    location
}

/// The name of each object with the names of its bodies.
fn names(objects: &[Object]) -> Vec<(&str, Vec<&str>)> {
    objects
        .iter()
        .map(|object| {
            let bodies = object.bodies.iter().map(|(name, _)| name.as_str());
            (object.name.as_str(), bodies.collect())
        })
        .collect()
}

/// A pin through a ring, and a cap that lies beside them.
fn hinge() -> Vec<Product> {
    vec![
        rod("Pin", 0.0, 2.0, [0.0, 20.0]),
        rod("Cap", 40.0, 5.0, [0.0, 3.0]),
        rod("Ring", 0.0, 6.0, [5.0, 15.0]),
    ]
}

#[test]
fn moving_two_overlapping_boxes_far_from_the_origin_keeps_them_together() {
    use occara::geom::Vector;
    use occara::shape::{AddableToWire, Edge, Wire};

    let cube = |name: &str, x: f64| {
        let corners = [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)]
            .map(|(x, y)| Point::new(x, y, 0.0));
        let edges: Vec<Edge> = (0..4)
            .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
            .collect();
        let edges: Vec<&dyn AddableToWire> = edges.iter().map(|edge| edge as _).collect();
        let face = Wire::new(&edges).unwrap().face().unwrap();
        let shape = face.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap();
        Product {
            name: name.into(),
            content: Content::Part(shape, None),
        }
    };
    for x in [0.0, 9990.0] {
        // The overlap is 0.0102 mm, but rounds to 0.009765625 mm in the second file.
        let pair = part("Pair", vec![cube("Left", x), cube("Right", x + 9.9898)]);
        let made = objects("overlap", &pair);
        assert_eq!(names(&made), [("Pair", vec!["Left", "Right"])], "x = {x}");
    }
}

#[test]
fn bodies_of_a_part_that_reach_into_each_other_are_one_object() {
    let objects = objects("part", &part("Hinge", hinge()));
    assert_eq!(
        names(&objects),
        [("Pin, Ring", vec!["Pin", "Ring"]), ("Cap", vec!["Cap"])]
    );
}

#[test]
fn an_object_of_all_bodies_is_named_after_the_part_and_one_of_many_counts_them() {
    let mut bodies = hinge();
    bodies.remove(1);
    let all = objects("all", &part("Hinge", bodies));
    assert_eq!(names(&all), [("Hinge", vec!["Pin", "Ring"])]);

    let rods = ["A", "B", "C", "D", "E"];
    let mut bodies: Vec<_> = rods
        .iter()
        .map(|name| rod(name, 0.0, 2.0, [0.0, 20.0]))
        .collect();
    bodies.push(rod("Cap", 40.0, 5.0, [0.0, 3.0]));
    let many = objects("many", &part("Bundle", bodies));
    assert_eq!(
        names(&many),
        [("A, B, C and 2 more", rods.to_vec()), ("Cap", vec!["Cap"])]
    );
}

#[test]
fn every_object_of_an_assembly_has_the_name_of_its_instance_and_no_two_instances_share_one() {
    let nested = assembly("Frame", vec![(along_x(5.0), part("Left hinge", hinge()))]);
    let whole = assembly(
        "Door",
        vec![
            // Both instances lie in one place, as parts that hold each other do.
            (IDENTITY, part("Hinge", hinge())),
            (IDENTITY, rod("Bolt", 0.0, 1.0, [-5.0, 25.0])),
            (along_x(100.0), nested),
        ],
    );
    let objects = objects("assembly", &whole);
    let pair = || vec!["Pin", "Ring"];
    assert_eq!(
        names(&objects),
        [
            ("Hinge, Pin, Ring", pair()),
            ("Hinge, Cap", vec!["Hinge, Cap"]),
            ("Bolt", vec!["Bolt"]),
            ("Left hinge, Pin, Ring", pair()),
            ("Left hinge, Cap", vec!["Left hinge, Cap"]),
        ]
    );
    let left: Vec<i32> = (objects.iter().flat_map(|object| &object.bodies))
        .map(|(_, [min, _])| min[0].round() as i32)
        .collect();
    assert_eq!(left, [-2, -6, 35, -1, 103, 99, 140]);
}

#[test]
fn an_instance_in_a_file_of_its_own_keeps_its_name_at_any_place() {
    for x in [0.0, 30.0] {
        let alone = part("Hinge 2", hinge()).placed(&along_x(x));
        let objects = objects(&format!("alone-{x}"), &alone);
        assert_eq!(
            names(&objects),
            [
                ("Hinge 2, Pin, Ring", vec!["Pin", "Ring"]),
                ("Hinge 2, Cap", vec!["Hinge 2, Cap"]),
            ]
        );
        let pin = objects[0].bodies[0].1;
        assert_eq!(pin[0][0].round() as i32, x as i32 - 2);
    }
}

fn add_box(part: &mut WorkspaceHarness, from: [f64; 2], to: [f64; 2], height: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("snap:off");
    part.msg("tool:rect");
    part.click_sketch(from[0], from[1]);
    part.click_sketch(to[0], to[1]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:newbody");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

#[test]
fn a_modeled_part_and_its_instances_export_their_nested_bodies_together() {
    let mut assembly = WorkspaceHarness::assembly();
    let home = assembly.data();
    assembly.create_tab(PART, "/Lock");
    add_box(&mut assembly, [0.0, 0.0], [20.0, 20.0], 10.0);
    add_box(&mut assembly, [5.0, 5.0], [15.0, 15.0], 30.0);
    add_box(&mut assembly, [40.0, 0.0], [50.0, 10.0], 5.0);
    let bodies = ["Part 1", "Part 2"];

    let path = file("modeled");
    let export = |workspace: &mut WorkspaceHarness| {
        workspace.msg(&format!("export:3mf:{}", path.display()));
        workspace.finish_export();
        let objects = read(&std::fs::read(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        objects
    };
    let objects = export(&mut assembly);
    assert_eq!(
        names(&objects),
        [
            ("Part 1, Part 2", bodies.to_vec()),
            ("Part 3", vec!["Part 3"])
        ]
    );

    assembly.show_tab_of(home);
    for x in [0, 60] {
        assembly.msg("insertsrc:1");
        assembly.msg(&format!("value:x={x}"));
        assembly.msg("accept");
    }
    assembly.msg("escape");
    let objects = export(&mut assembly);
    assert_eq!(
        names(&objects),
        [
            ("Lock, Part 1, Part 2", bodies.to_vec()),
            ("Lock, Part 3", vec!["Lock, Part 3"]),
            ("Lock 2, Part 1, Part 2", bodies.to_vec()),
            ("Lock 2, Part 3", vec!["Lock 2, Part 3"]),
        ]
    );
}
