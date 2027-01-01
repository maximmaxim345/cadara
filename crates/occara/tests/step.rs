use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn written_products_read_back_named_and_in_place() {
    use occara::geom::{Direction, Point, Transformation, Vector};
    use occara::shape::Shape;
    use occara::step::{Content, Product, IDENTITY};

    wasm_libc::init();
    let origin = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let part = |name: &str, radius: f64| Product {
        name: name.into(),
        content: Content::Part(Shape::cylinder(&origin, radius, 2.0).unwrap(), None),
    };
    let turned_and_moved = [
        [0.0, -1.0, 0.0, 10.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 5.0],
    ];
    let leg = Product {
        name: "Leg (2)".into(),
        content: Content::Assembly(vec![(IDENTITY, part("Füße & <Rad>", 2.0))]),
    };
    let moved = Shape::cylinder(&origin, 1.5, 2.0)
        .unwrap()
        .moved_op(&Transformation::translation(&Vector::new(30.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let table = Product {
        name: "Table".into(),
        content: Content::Assembly(vec![
            (IDENTITY, part("Top", 1.0)),
            (turned_and_moved, leg),
            (
                IDENTITY,
                Product {
                    name: "Moved".into(),
                    content: Content::Part(moved, None),
                },
            ),
        ]),
    };
    let bytes = occara::step::write(&table).unwrap();

    let model = occara::step::read(&bytes).unwrap();
    let mut solids: Vec<(Option<String>, [f64; 3])> = model
        .solids
        .iter()
        .map(|s| (s.name.clone(), s.shape.bounding_box().unwrap().0))
        .collect();
    solids.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    let expected = [
        ("Top", [-1.0, -1.0, 0.0]),
        ("Füße & <Rad>", [8.0, -2.0, 5.0]),
        ("Moved", [28.5, -1.5, 0.0]),
    ];
    assert_eq!(solids.len(), expected.len(), "{solids:?}");
    for ((name, min), (expected_name, expected_min)) in solids.iter().zip(expected) {
        assert_eq!(name.as_deref(), Some(expected_name), "{solids:?}");
        for (min, expected) in min.iter().zip(expected_min) {
            assert!((min - expected).abs() < 1e-6, "{solids:?}");
        }
    }
    assert!(
        bytes.is_ascii(),
        "names outside ASCII are written as directives"
    );
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("'Table'") && text.contains("'Leg (2)'"),
        "{text}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_placed_assembly_keeps_its_name_and_its_parts_apart() {
    use occara::geom::{Direction, Point};
    use occara::step::{Content, Product};

    wasm_libc::init();
    let origin = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let part = |name: &str| Product {
        name: name.into(),
        content: Content::Part(
            occara::shape::Shape::cylinder(&origin, 1.0, 2.0).unwrap(),
            None,
        ),
    };
    let along_x = |x| {
        [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]
    };
    let turned_and_moved = [
        [0.0, -1.0, 0.0, 10.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 5.0],
    ];
    let pair = Product {
        name: "Pair".into(),
        content: Content::Assembly(vec![
            (along_x(0.0), part("Left")),
            (along_x(20.0), part("Right")),
        ]),
    };

    let placed = pair.placed(&turned_and_moved);

    assert_eq!(placed.name, "Pair");
    let places: Vec<_> = placed
        .parts()
        .into_iter()
        .map(|(location, name, ..)| (name.to_owned(), location.map(|row| row[3])))
        .collect();
    assert_eq!(
        places,
        [
            ("Left".to_owned(), [10.0, 0.0, 5.0]),
            ("Right".to_owned(), [10.0, 20.0, 5.0]),
        ]
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_reads_back_in_its_color() {
    use occara::geom::{Direction, Point, Transformation, Vector};
    use occara::shape::Shape;
    use occara::step::{Content, Location, Material, Product, IDENTITY};

    /// The sRGB transfer curve, as a color picker counts.
    fn encoded(linear: f64) -> f64 {
        if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055f64.mul_add(linear.powf(1.0 / 2.4), -0.055)
        }
    }

    wasm_libc::init();
    let origin = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let pin = Shape::cylinder(&origin, 1.0, 2.0).unwrap();
    let moved = pin
        .moved_op(&Transformation::translation(&Vector::new(30.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let at = |x: f64| -> Location {
        let mut location = IDENTITY;
        location[0][3] = x;
        location
    };
    let part = |shape: &Shape, color: Option<[f64; 3]>| Product {
        name: "Pin".into(),
        content: Content::Part(
            shape.clone(),
            color.map(|color| Material {
                name: "Paint".into(),
                color,
            }),
        ),
    };
    let expected = [
        (0.0, Some([0.8, 0.02, 0.3])),
        (10.0, Some([0.01, 0.5, 0.2])),
        (20.0, None),
        (30.0, Some([1.0, 0.0, 0.0])),
        (45.0, Some([0.001, 0.002, 0.9])),
    ];
    let nested = Product {
        name: "Nested".into(),
        content: Content::Assembly(vec![(at(5.0), part(&pin, expected[4].1))]),
    };
    let row = Product {
        name: "Row".into(),
        content: Content::Assembly(vec![
            (IDENTITY, part(&pin, expected[0].1)),
            (at(10.0), part(&pin, expected[1].1)),
            (at(20.0), part(&pin, None)),
            (IDENTITY, part(&moved, expected[3].1)),
            (at(40.0), nested),
        ]),
    };
    let bytes = occara::step::write(&row).unwrap();

    let mut solids: Vec<_> = occara::step::read(&bytes)
        .unwrap()
        .solids
        .iter()
        .map(|solid| (solid.shape.bounding_box().unwrap().0[0] + 1.0, solid.color))
        .collect();
    solids.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(solids.len(), expected.len(), "{solids:?}");
    for ((x, color), (expected_x, expected)) in solids.iter().zip(expected) {
        assert!((x - expected_x).abs() < 1e-6, "{solids:?}");
        assert_eq!(color.is_some(), expected.is_some(), "{solids:?}");
        for (read, written) in color.iter().flatten().zip(expected.iter().flatten()) {
            assert!(
                f64::from(*read)
                    .mul_add(-1.0 / 255.0, encoded(*written))
                    .abs()
                    < 1.0 / 255.0,
                "{solids:?}"
            );
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn garbage_is_not_read() {
    wasm_libc::init();
    assert!(occara::step::read(b"not a step file").is_err());
    assert!(occara::step::read(b"").is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn the_bodies_of_a_part_are_placed_together_and_written_like_an_assembly() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use occara::step::{write, Content, Product, IDENTITY};

    wasm_libc::init();
    let origin = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let bodies = ["Pin", "Ring"].map(|name| Product {
        name: name.into(),
        content: Content::Part(Shape::cylinder(&origin, 1.0, 2.0).unwrap(), None),
    });
    let along_x = |x: f64| {
        let mut location = IDENTITY;
        location[0][3] = x;
        location
    };
    let hinge = Product {
        name: "Hinge".into(),
        content: Content::Bodies {
            placed: None,
            bodies: bodies.to_vec(),
        },
    };
    let assembly = Product {
        name: "Hinge".into(),
        content: Content::Assembly(bodies.map(|body| (along_x(30.0), body)).to_vec()),
    };

    let placed = hinge.placed(&along_x(10.0)).placed(&along_x(20.0));

    let read = |product: &Product| -> Vec<_> {
        let solids = occara::step::read(&write(product).unwrap()).unwrap().solids;
        let solids = solids.into_iter();
        solids
            .map(|solid| {
                let [x, ..] = solid.shape.bounding_box().unwrap().0;
                (solid.name, (x * 1e3).round() as i64)
            })
            .collect()
    };
    assert_eq!(
        read(&placed),
        [(Some("Pin".into()), 29_000), (Some("Ring".into()), 29_000)]
    );
    assert_eq!(read(&placed), read(&assembly));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_write_during_a_read_says_so_without_a_wait() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use occara::step::{read_tree, write, Content, Product, ReadWatch, StepWriteError};
    use std::sync::{Barrier, Once};
    static HELD: Barrier = Barrier::new(2);
    static ONCE: Once = Once::new();
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let rod = Product {
        name: "Rod".into(),
        content: Content::Part(Shape::cylinder(&base, 1.0, 2.0).unwrap(), None),
    };
    let reads = std::thread::spawn(|| {
        let watch = ReadWatch::reporting(|percent| {
            if percent > 0 {
                ONCE.call_once(|| {
                    HELD.wait();
                    HELD.wait();
                });
            }
        });
        read_tree(include_bytes!("data/bracket.step"), &watch).unwrap();
    });
    HELD.wait();
    assert_eq!(write(&rod).unwrap_err(), StepWriteError::Reading);
    HELD.wait();
    reads.join().unwrap();
    assert!(write(&rod).is_ok());
}

#[wasm_bindgen_test(unsupported = test)]
fn literal_codes_and_letters_stay_distinct_in_step_names() {
    use occara::geom::{Direction, Point};
    use occara::shape::Shape;
    use occara::step::{read, write, Content, Product, IDENTITY};

    wasm_libc::init();
    let names = ["Ø", r"\X2\00D8\X0\"];
    let parts = names
        .into_iter()
        .zip([0., 10.])
        .map(|(name, x)| {
            let base = Point::new(x, 0., 0.).plane_axis_with(&Direction::z());
            let solid = Shape::cylinder(&base, 1., 2.).unwrap();
            (
                IDENTITY,
                Product {
                    name: name.into(),
                    content: Content::Part(solid, None),
                },
            )
        })
        .collect();
    let bytes = write(&Product {
        name: "Pair".into(),
        content: Content::Assembly(parts),
    })
    .unwrap();
    let model = read(&bytes).unwrap();
    assert_eq!(model.solids.len(), 2);
    for name in names {
        assert!(
            model
                .solids
                .iter()
                .any(|solid| solid.name.as_deref() == Some(name)),
            "lost {name}"
        );
    }
}
