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
        content: Content::Part(Shape::cylinder(&origin, radius, 2.0).unwrap()),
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
                    content: Content::Part(moved),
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
        content: Content::Part(occara::shape::Shape::cylinder(&origin, 1.0, 2.0).unwrap()),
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
        .map(|(location, name, _)| (name.to_owned(), location.map(|row| row[3])))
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
        content: Content::Part(Shape::cylinder(&origin, 1.0, 2.0).unwrap()),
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
