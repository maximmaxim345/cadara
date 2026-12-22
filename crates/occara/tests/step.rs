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
fn garbage_is_not_read() {
    wasm_libc::init();
    assert!(occara::step::read(b"not a step file").is_err());
    assert!(occara::step::read(b"").is_err());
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
        content: Content::Part(Shape::cylinder(&base, 1.0, 2.0).unwrap()),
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
