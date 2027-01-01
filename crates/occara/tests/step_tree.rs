//! The products of STEP files and where they place them. The files are written by the kernel and
//! edited here, since it writes no mirror, no scale, no inches and no part of another file.

use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use occara::step::{
    read_tree, read_tree_as_kernel, Content, Location, Occurrence, Product, ReadWatch,
    StepReadError, StepTree, TreeContent, TreeSolid, IDENTITY,
};
use std::sync::{Mutex, OnceLock};
use wasm_bindgen_test::wasm_bindgen_test;

/// A STEP file as text, with entities added and replaced.
struct Edited {
    text: String,
    next: usize,
}

impl Edited {
    fn new(product: &Product) -> Self {
        let bytes = occara::step::write(product).unwrap();
        Self {
            text: String::from_utf8(bytes).unwrap(),
            next: 90_000,
        }
    }

    /// Adds `entity` and returns its reference.
    fn add(&mut self, entity: &str) -> String {
        self.next += 1;
        let at = self.text.rfind("ENDSEC;").unwrap();
        self.text
            .insert_str(at, &format!("#{} = {entity};\n", self.next));
        format!("#{}", self.next)
    }

    fn direction(&mut self, [x, y, z]: [f64; 3]) -> String {
        self.add(&format!("DIRECTION('',({x:?},{y:?},{z:?}))"))
    }

    /// Where the first entity of `kind` from `from` on starts and ends.
    fn entity(&self, kind: &str, from: usize) -> std::ops::Range<usize> {
        let start = from + self.text[from..].find(&format!("{kind}(")).unwrap();
        start..start + self.text[start..].find(';').unwrap()
    }

    /// Places the only component by an operator of these axes, `None` for one left out.
    fn place_by(&mut self, axes: [Option<[f64; 3]>; 3], origin: [f64; 3], scale: f64) {
        let [x, y, z] =
            axes.map(|axis| axis.map_or_else(|| "$".to_owned(), |axis| self.direction(axis)));
        let [ox, oy, oz] = origin;
        let origin = self.add(&format!("CARTESIAN_POINT('',({ox:?},{oy:?},{oz:?}))"));
        let placement = self.entity("ITEM_DEFINED_TRANSFORMATION", 0);
        self.text.replace_range(
            placement,
            &format!(
                "CARTESIAN_TRANSFORMATION_OPERATOR_3D('','','',{x},{y},{origin},{scale:?},{z})"
            ),
        );
    }

    fn read(&self) -> StepTree {
        read_tree(self.text.as_bytes(), &ReadWatch::new()).unwrap()
    }
}

fn rod(radius: f64) -> Shape {
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    Shape::cylinder(&base, radius, 2.0).unwrap()
}

fn part(name: &str, radius: f64) -> Product {
    Product {
        name: name.into(),
        content: Content::Part(rod(radius), None),
    }
}

fn assembly(name: &str, components: Vec<(Location, Product)>) -> Product {
    Product {
        name: name.into(),
        content: Content::Assembly(components),
    }
}

/// `product` and what it places, one product per line, indented by its depth.
fn outline(tree: &StepTree) -> Vec<String> {
    fn add(tree: &StepTree, placed: &Occurrence, depth: usize, out: &mut Vec<String>) {
        let product = &tree.products[placed.product];
        let name = |name: &Option<String>| name.clone().unwrap_or_else(|| "?".into());
        out.push(format!(
            "{}{} as {}",
            "  ".repeat(depth),
            name(&product.name),
            name(&placed.name)
        ));
        if let TreeContent::Assembly(occurrences) = &product.content {
            for placed in occurrences {
                add(tree, placed, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for root in &tree.roots {
        add(tree, root, 0, &mut out);
    }
    out
}

fn assert_close(found: &[f64], expected: &[f64]) {
    assert!(
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
        "{found:?} is not {expected:?}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shared_part_is_one_product_placed_twice() {
    wasm_libc::init();
    let tree = read_tree(include_bytes!("data/bracket.step"), &ReadWatch::new()).unwrap();
    let pins: Vec<&Occurrence> = tree
        .products
        .iter()
        .filter_map(|product| match &product.content {
            TreeContent::Assembly(occurrences) => Some(occurrences),
            TreeContent::Part { .. } => None,
        })
        .flatten()
        .filter(|placed| tree.products[placed.product].name.as_deref() == Some("Pin"))
        .collect();
    assert_eq!(tree.products.len(), 3, "an assembly, a plate and one pin");
    assert!(!tree.distorts);
    assert_eq!(pins.len(), 2);
    assert_eq!(pins[0].product, pins[1].product);
    assert_eq!(pins[0].name, None, "the writer's placeholder is no name");
    assert_close(&[pins[1].location[0][3] - pins[0].location[0][3]], &[24.0]);
}

#[wasm_bindgen_test(unsupported = test)]
fn nested_assemblies_equal_names_and_missing_names_are_read_as_written() {
    wasm_libc::init();
    let turned = [
        [0.0, -1.0, 0.0, 10.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 5.0],
    ];
    let leg = assembly(
        "Leg",
        vec![(IDENTITY, part("Rod", 1.0)), (turned, part("Rod", 2.0))],
    );
    let table = assembly("Table", vec![(turned, leg), (IDENTITY, part("", 3.0))]);
    let tree = Edited::new(&table).read();
    assert_eq!(
        outline(&tree),
        [
            "Table as Table",
            "  Leg as Leg",
            "    Rod as Rod",
            "    Rod as Rod",
            "  ? as ?",
        ]
    );
    assert_eq!(tree.products.len(), 5, "equal names stay two products");
    let TreeContent::Assembly(placed) = &tree.products[tree.roots[0].product].content else {
        panic!("the table is an assembly");
    };
    assert_close(placed[0].location.as_flattened(), turned.as_flattened());
    assert_close(&[placed[0].scale], &[1.0]);

    let flat: Vec<Option<&str>> = tree.flat.solids.iter().map(|s| s.name.as_deref()).collect();
    assert_eq!(flat, [Some("Rod"), Some("Rod"), None]);
    let (min, _) = tree.flat.solids[1].shape.bounding_box().unwrap();
    assert_close(&min, &[8.0, 8.0, 10.0]);
}

#[wasm_bindgen_test(unsupported = test)]
fn inches_are_read_as_millimeters() {
    wasm_libc::init();
    let mut file = Edited::new(&part("Rod", 1.0));
    let millimeter = "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) )";
    let units = file.text.matches(millimeter).count();
    assert!(units > 0, "{}", file.text);
    let exponents = file.add("DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.)");
    let base = file.add("( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI. ,.METRE.) )");
    let inch = file.add(&format!(
        "LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),{base})"
    ));
    file.text = file.text.replace(
        millimeter,
        &format!("( CONVERSION_BASED_UNIT('INCH',{inch}) LENGTH_UNIT() NAMED_UNIT({exponents}) )"),
    );
    let (min, max) = file.read().flat.solids[0].shape.bounding_box().unwrap();
    assert_close(&min, &[-25.4, -25.4, 0.0]);
    assert_close(&max, &[25.4, 25.4, 50.8]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_scaled_placement_tells_its_scale() {
    wasm_libc::init();
    let mut file = Edited::new(&assembly("Pair", vec![(IDENTITY, part("Rod", 1.0))]));
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    file.place_by([Some(x), Some(y), Some(z)], [10.0, 0.0, 0.0], 2.0);
    let tree = file.read();
    let TreeContent::Assembly(placed) = &tree.products[tree.roots[0].product].content else {
        panic!("the pair is an assembly");
    };
    assert_close(&[placed[0].scale], &[2.0]);
    assert!(tree.distorts);
    let as_kernel = read_tree_as_kernel(file.text.as_bytes(), &ReadWatch::new()).unwrap();
    assert!(as_kernel.distorts);
    let halved = as_kernel.flat.solids[0].shape.volume();
    assert!(
        (halved - std::f64::consts::PI / 4.0).abs() < 1e-3,
        "{halved}"
    );
    assert_close(
        placed[0].location.as_flattened(),
        [
            [1.0, 0.0, 0.0, 10.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]
        .as_flattened(),
    );
    let solid = &tree.flat.solids[0].shape;
    let (min, max) = solid.bounding_box().unwrap();
    assert_close(&min, &[8.0, -2.0, 0.0]);
    assert_close(&max, &[12.0, 2.0, 4.0]);
    let volume = 8.0 * 2.0 * std::f64::consts::PI;
    assert!((solid.volume() - volume).abs() < 1e-3, "{}", solid.volume());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_scaled_part_is_cut_filleted_and_saved_like_any_other() {
    wasm_libc::init();
    let mut file = Edited::new(&assembly("Pair", vec![(IDENTITY, part("Rod", 2.0))]));
    let axes = [None, None, None];
    file.place_by(axes, [10.0, 0.0, 0.0], 2.5);
    let solid = file.read().flat.solids.remove(0).shape;
    let whole = std::f64::consts::PI * 25.0 * 5.0;
    assert!((solid.volume() - whole).abs() < 1e-3, "{}", solid.volume());

    let base = Point::new(10.0, 0.0, -1.0).plane_axis_with(&Direction::z());
    let cut = solid
        .subtract(&Shape::cylinder(&base, 2.0, 10.0).unwrap())
        .unwrap();
    let left = std::f64::consts::PI * (25.0 - 4.0) * 5.0;
    assert!((cut.volume() - left).abs() < 1e-3, "{}", cut.volume());
    assert!(cut.is_valid());

    let rim = cut
        .edges()
        .find(|e| e.circle_radius().is_some_and(|r| (r - 5.0).abs() < 1e-6))
        .expect("the rim has the scaled radius");
    let mut fillet = cut.fillet().unwrap();
    fillet.add(0.5, &rim).unwrap();
    let rounded = fillet.build().unwrap();
    assert!(rounded.is_valid() && rounded.volume() < cut.volume());

    let read = Shape::read_binary(&rounded.write_binary().unwrap()).unwrap();
    assert!((read.volume() - rounded.volume()).abs() < 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_placement_whose_axes_mirror_gives_the_mirrored_solid() {
    wasm_libc::init();
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let back = [0.0, -1.0, 0.0];
    let slanted = [0.0, 0.6, 0.8];
    let base = Point::new(3.0, 4.0, 0.0).plane_axis_with(&Direction::z());
    let rod = Product {
        name: "Rod".into(),
        content: Content::Part(Shape::cylinder(&base, 1.0, 2.0).unwrap(), None),
    };
    for (axes, scale, center, read_scale) in [
        ([Some(x), Some(y), Some(z)], 1.0, [13.0, 4.0, 1.0], 1.0),
        ([Some(x), Some(back), Some(z)], 1.0, [13.0, -4.0, 1.0], -1.0),
        ([Some(x), Some(back), Some(z)], 2.0, [16.0, -8.0, 2.0], -2.0),
        // The third axis left out is the Z axis.
        ([Some(x), Some(back), None], 1.0, [13.0, -4.0, 1.0], -1.0),
        ([Some(x), Some(y), None], 1.0, [13.0, 4.0, 1.0], 1.0),
        ([Some(x), None, Some(z)], 1.0, [13.0, 4.0, 1.0], 1.0),
        // A turned frame that only leaves its third axis out.
        ([Some(x), Some(slanted), None], 1.0, [13.0, 1.6, 3.8], 1.0),
    ] {
        let mut file = Edited::new(&assembly("Pair", vec![(IDENTITY, rod.clone())]));
        file.place_by(axes, [10.0, 0.0, 0.0], scale);
        let tree = file.read();
        let TreeContent::Assembly(placed) = &tree.products[tree.roots[0].product].content else {
            panic!("the pair is an assembly");
        };
        assert_close(&[placed[0].scale], &[read_scale]);

        let solid = &tree.flat.solids[0].shape;
        let (found, volume) = solid.measures().map(|m| (m.center, m.volume)).unwrap();
        assert_close(&found, &center);
        let whole = 2.0 * std::f64::consts::PI * scale.powi(3);
        assert!((volume - whole).abs() < 1e-3, "{axes:?}: {volume}");
        assert!(solid.is_valid(), "{axes:?}");
        let [x, y, _] = center;
        let bore = Point::new(x, y, -50.0).plane_axis_with(&Direction::z());
        let cut = solid
            .subtract(&Shape::cylinder(&bore, 0.25, 100.0).unwrap())
            .unwrap();
        assert!(cut.volume() > 0.0 && cut.volume() < volume, "{axes:?}");
    }
}

/// Moves the last part's solid out of `file`.
fn empty_last_part(file: &mut Edited) {
    let last = file
        .text
        .rfind("ADVANCED_BREP_SHAPE_REPRESENTATION(")
        .unwrap();
    let entity = file.entity("ADVANCED_BREP_SHAPE_REPRESENTATION", last);
    let old = file.text[entity.clone()].to_owned();
    let (frame, rest) = old.split_once(',').unwrap().1.split_once(',').unwrap();
    let context = rest.split_once(')').unwrap().1;
    let new = format!("SHAPE_REPRESENTATION('',{frame}){context}");
    file.text.replace_range(entity, &new);
}

/// Has the last part of `file` refer to the file `other`, and returns the reference's document.
fn refer_last_part_to(file: &mut Edited, other: &str) -> String {
    let last = file.text.rfind("= PRODUCT_DEFINITION(").unwrap();
    let line = file.text[..last].rfind('\n').unwrap() + 1;
    let definition = file.text[line..last].trim().to_owned();
    let kind = file.add("DOCUMENT_TYPE('geometry')");
    let document = file.add(&format!("DOCUMENT_FILE('{other}','','',{kind},'',$)"));
    file.add(&format!(
        "APPLIED_DOCUMENT_REFERENCE({document},'',({definition}))"
    ));
    document
}

/// The last part of a car of a body and a wheel lies in the file `other`.
fn car_with_wheel_in(other: &str) -> (Edited, String) {
    let car = assembly(
        "Car",
        vec![
            (IDENTITY, part("Body", 1.0)),
            (IDENTITY, part("Wheel", 2.0)),
        ],
    );
    let mut file = Edited::new(&car);
    empty_last_part(&mut file);
    let document = refer_last_part_to(&mut file, other);
    (file, document)
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_in_another_file_is_named_and_left_out() {
    wasm_libc::init();
    let tree = car_with_wheel_in("parts/wheel.step").0.read();
    assert_eq!(tree.missing_files, ["wheel.step"]);
    let names: Vec<_> = tree.flat.solids.iter().map(|s| s.name.as_deref()).collect();
    assert_eq!(names, [Some("Body")]);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_part_in_a_file_on_this_machine_is_left_out_too() {
    let wheel = std::env::temp_dir().join(format!("cadara-wheel-{}.step", std::process::id()));
    std::fs::write(&wheel, occara::step::write(&part("Wheel", 2.0)).unwrap()).unwrap();
    let (mut file, document) = car_with_wheel_in(wheel.to_str().unwrap());
    let by_document = file.read();
    let role = file.add("IDENTIFICATION_ROLE('external document id and location',$)");
    let source = file.add("EXTERNAL_SOURCE(IDENTIFIER(''))");
    file.add(&format!(
        "APPLIED_EXTERNAL_IDENTIFICATION_ASSIGNMENT('rim.step',{role},{source},({document}))"
    ));
    let by_id = file.read();
    std::fs::remove_file(&wheel).unwrap();
    let name = wheel.file_name().unwrap().to_str().unwrap();
    for (read, name) in [(by_document, name), (by_id, "rim.step")] {
        assert_eq!(read.flat.solids.len(), 1, "the other file stays closed");
        assert_eq!(read.missing_files, [name], "named alike on every machine");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_that_refers_to_a_drawing_misses_nothing() {
    wasm_libc::init();
    let mut file = Edited::new(&part("Wheel", 2.0));
    refer_last_part_to(&mut file, "wheel.pdf");
    let tree = file.read();
    assert_eq!(tree.flat.solids.len(), 1);
    assert!(tree.missing_files.is_empty(), "{:?}", tree.missing_files);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_product_with_associated_documents_names_the_file_it_lies_in() {
    wasm_libc::init();
    let mut file = Edited::new(&part("Wheel", 2.0));
    empty_last_part(&mut file);
    let kind = file.add("DOCUMENT_TYPE('geometry')");
    let document = file.add(&format!("DOCUMENT('','wheel.step','',{kind})"));
    let definition = file.entity("PRODUCT_DEFINITION", 0);
    let plain = file.text[definition.clone()].to_owned();
    let fields = plain
        .strip_prefix("PRODUCT_DEFINITION(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap();
    file.text.replace_range(
        definition,
        &format!("PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS({fields},({document}))"),
    );
    assert_eq!(file.read().missing_files, ["wheel.step"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_read_counts_up_to_its_end() {
    static HEARD: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    wasm_libc::init();
    let watch = ReadWatch::reporting(|percent| HEARD.lock().unwrap().push(percent));
    read_tree(include_bytes!("data/bracket.step"), &watch).unwrap();
    let heard = HEARD.lock().unwrap();
    assert!(heard.is_sorted() && heard.len() > 3, "{heard:?}");
    assert_eq!(watch.percent(), *heard.last().unwrap());
    assert!(watch.percent() >= 99, "{heard:?}");
}

/// Reads the bracket under a watch that stops it once it read `percent`.
fn stopped_at(watch: &'static OnceLock<ReadWatch>, report: fn(u8)) -> StepReadError {
    wasm_libc::init();
    let watch = watch.get_or_init(|| ReadWatch::reporting(report));
    read_tree(include_bytes!("data/bracket.step"), watch).unwrap_err()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_read_stops_while_it_parses() {
    static WATCH: OnceLock<ReadWatch> = OnceLock::new();
    let stopped = stopped_at(&WATCH, |percent| {
        if percent > 0 {
            WATCH.get().unwrap().stop();
        }
    });
    assert_eq!(stopped, StepReadError::Stopped);
    assert!(WATCH.get().unwrap().percent() < 40);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_read_stops_while_it_makes_the_shapes() {
    static WATCH: OnceLock<ReadWatch> = OnceLock::new();
    let stopped = stopped_at(&WATCH, |percent| {
        if percent > 40 {
            WATCH.get().unwrap().stop();
        }
    });
    assert_eq!(stopped, StepReadError::Stopped);
    let percent = WATCH.get().unwrap().percent();
    assert!(percent > 40, "{percent}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_product_the_kernel_named_after_its_shape_has_no_name() {
    wasm_libc::init();
    let pair = assembly("Pair", vec![(IDENTITY, part("SOLID", 1.0))]);
    let tree = Edited::new(&pair).read();
    let names: Vec<_> = tree.products.iter().map(|p| p.name.as_deref()).collect();
    assert_eq!(names, [Some("Pair"), None]);
    assert_eq!(tree.flat.solids[0].name.as_deref(), Some("SOLID"));
}

/// Three rods beside each other, the one in the middle of a radius nothing else has.
fn three_rods() -> Edited {
    let at = |x: f64| {
        [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 77.25],
            [0.0, 0.0, 1.0, 0.0],
        ]
    };
    let rods = [("Left", 1.0), ("Middle", 7.5), ("Right", 3.0)];
    let rods = (rods.iter().zip([0.0, 20.0, 40.0])).map(|((name, r), x)| (at(x), part(name, *r)));
    Edited::new(&assembly("Rods", rods.collect()))
}

/// The faces of each solid of the whole file.
fn faces(tree: &StepTree) -> Vec<usize> {
    let solids = tree.flat.solids.iter();
    solids.map(|solid| solid.shape.faces().count()).collect()
}

/// The part name of each damaged solid of the whole file.
fn damaged(tree: &StepTree) -> Vec<&str> {
    let solids = tree.flat.solids.iter().filter(|solid| solid.is_damaged());
    solids.filter_map(|solid| solid.name.as_deref()).collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_damaged_solid_leaves_the_others_of_its_part_whole() {
    wasm_libc::init();
    let rods = [(1.0, 0.0), (7.5, 20.0), (3.0, 40.0)].map(|(radius, x)| {
        let base = Point::new(x, 0.0, 0.0).plane_axis_with(&Direction::z());
        Shape::cylinder(&base, radius, 2.0).unwrap()
    });
    let mut bodies = Compound::builder();
    for rod in &rods {
        bodies.add(rod);
    }
    let gearbox = Product {
        name: "Gearbox".into(),
        content: Content::Part(bodies.build(), None),
    };
    let mut file = Edited::new(&assembly("Car", vec![(IDENTITY, gearbox)]));
    let point = file.text.find("CARTESIAN_POINT('',(27.5,").unwrap() + 20;
    file.text.replace_range(point..point + 4, "1E400");
    let tree = file.read();
    assert_eq!(damaged(&tree), ["Gearbox"]);
    assert_eq!(faces(&tree), [3, 0, 3]);
    let TreeContent::Part { solids, .. } = &tree.products[1].content else {
        panic!("the assembly places a part");
    };
    let damaged: Vec<_> = solids.iter().map(TreeSolid::is_damaged).collect();
    assert_eq!(damaged, [false, true, false]);
}

/// Each number of the file is fine, but not where two placements together put the part.
#[wasm_bindgen_test(unsupported = test)]
fn a_part_that_placements_move_too_far_is_damaged_there_alone() {
    wasm_libc::init();
    let mut far = IDENTITY;
    far[0][3] = 6e10;
    let inner = assembly("Inner", vec![(far, part("Wheel", 7.5))]);
    let tree = Edited::new(&assembly("Car", vec![(far, inner)])).read();
    assert_eq!(damaged(&tree), ["Wheel"]);
    let wheel = tree.product("Wheel", 0).unwrap();
    let TreeContent::Part { solids, .. } = &wheel.content else {
        panic!("a wheel is a part");
    };
    assert!(!solids[0].is_damaged());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_with_a_number_too_large_to_work_with_comes_in_without_its_shape_alone() {
    wasm_libc::init();
    for odd in ["1E400", "1E308", "1E100", "2E11"] {
        let mut file = three_rods();
        let point = file.text.find("CARTESIAN_POINT('',(7.5,").unwrap() + 20;
        file.text.replace_range(point..point + 3, odd);
        let tree = file.read();
        assert_eq!(damaged(&tree), ["Middle"], "{odd}");
        assert_eq!(faces(&tree), [3, 0, 3], "{odd}");
        assert!(tree.flat.solids[1].is_damaged());
        assert_eq!(tree.flat.solids[1].name.as_deref(), Some("Middle"));
        assert_eq!(tree.products.len(), 4);
        let TreeContent::Assembly(placed) = &tree.products[0].content else {
            panic!("the first product places the others");
        };
        assert_eq!(placed.len(), 3, "it is still placed");
    }
}

/// A cube of this edge length.
fn cube(edge: f64) -> Shape {
    let corners =
        [(0.0, 0.0), (edge, 0.0), (edge, edge), (0.0, edge)].map(|(x, y)| Point::new(x, y, 0.0));
    let side = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let outline = Wire::new(&[&side(0), &side(1), &side(2), &side(3)]).unwrap();
    let up = Vector::new(0.0, 0.0, edge);
    outline.face().unwrap().extrude(&up).unwrap()
}

/// These parts at the origin of one assembly.
fn parts(parts: &[(&str, Shape)]) -> Edited {
    let parts = parts.iter().map(|(name, shape)| {
        let content = Content::Part(shape.clone(), None);
        let name = (*name).into();
        (IDENTITY, Product { name, content })
    });
    Edited::new(&assembly("Rods", parts.collect()))
}

/// With its corners apart from its edges, the kernel makes no solid of the cube at all.
#[wasm_bindgen_test(unsupported = test)]
fn a_part_the_kernel_makes_no_solid_of_is_damaged_too() {
    wasm_libc::init();
    let mut file = parts(&[
        ("Left", rod(1.0)),
        ("Middle", cube(7.5)),
        ("Right", rod(3.0)),
    ]);
    assert!(file.read().unmade.is_empty());
    file.text = file.text.replace("(7.5,", "(2E11,");
    let tree = file.read();
    assert_eq!(tree.unmade, ["Middle"]);
    // Projects saved before it was named count the solids of the file without it.
    assert_eq!(faces(&tree), [3, 3]);
    let own = tree.products.iter().filter_map(|product| {
        let TreeContent::Part { solids, .. } = &product.content else {
            return None;
        };
        let faces = solids.iter().map(|solid| solid.shape.faces().count());
        Some((product.name.as_deref()?, faces.collect::<Vec<_>>()))
    });
    let own: Vec<_> = own.collect();
    assert_eq!(
        own,
        [("Left", vec![3]), ("Middle", vec![0]), ("Right", vec![3])]
    );
}

/// The part shows a representation that leads to the one with its solids over many others. None of
/// them may lie on the stack, and each solid may not walk them again.
#[wasm_bindgen_test(unsupported = test)]
fn many_broken_solids_behind_a_long_chain_of_representations_are_named() {
    const MANY: usize = 20_000;
    wasm_libc::init();
    let mut file = parts(&[("Left", rod(1.0)), ("Cover", cube(7.5))]);
    file.text = file.text.replace("(7.5,", "(2E11,");
    let last = file.text.rfind("MANIFOLD_SOLID_BREP(").unwrap();
    let solid = file.text[file.entity("MANIFOLD_SOLID_BREP", last)].to_owned();
    empty_last_part(&mut file);
    let last = file.text.rfind("= SHAPE_REPRESENTATION(").unwrap();
    let line = file.text[..last].rfind('\n').unwrap() + 1;
    let mut shown = file.text[line..last].trim().to_owned();
    let representation = file.text[file.entity("SHAPE_REPRESENTATION", last)].to_owned();
    let context = representation.rsplit_once(',').unwrap().1;
    for _ in 0..MANY {
        let equal = file.add(&representation);
        file.add(&format!(
            "SHAPE_REPRESENTATION_RELATIONSHIP('','',{shown},{equal})"
        ));
        shown = equal;
    }
    let solids: Vec<_> = (0..MANY).map(|_| file.add(&solid)).collect();
    let solids = solids.join(",");
    let equal = file.add(&format!(
        "ADVANCED_BREP_SHAPE_REPRESENTATION('',({solids}),{context}"
    ));
    file.add(&format!(
        "SHAPE_REPRESENTATION_RELATIONSHIP('','',{shown},{equal})"
    ));
    let tree = file.read();
    assert_eq!(tree.unmade, ["Cover"]);
    assert_eq!(faces(&tree), [3]);
}

/// The number is in the poles of the wavy face alone, which no vertex or edge of the disc shows.
#[wasm_bindgen_test(unsupported = test)]
fn a_spline_with_a_number_too_large_to_work_with_is_damaged() {
    wasm_libc::init();
    let disc = include_str!("../../modeling-module/tests/data/wavy-disc.step");
    let pole = "#173 = CARTESIAN_POINT('',(-4.641487365217,-18.95281618857,0.));";
    assert!(disc.contains(pole));
    let read = |disc: &str| read_tree(disc.as_bytes(), &ReadWatch::new()).unwrap();
    assert!(damaged(&read(disc)).is_empty());
    for odd in ["-4.641487365217,1.1E11", "1.1E11,-18.95281618857"] {
        let odd = format!("#173 = CARTESIAN_POINT('',({odd},0.));");
        assert_eq!(damaged(&read(&disc.replace(pole, &odd))), ["Wavy disc"]);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_whose_placement_has_no_usable_number_lies_at_the_origin_of_its_assembly() {
    wasm_libc::init();
    for odd in ["1E400", "2E11"] {
        let mut file = three_rods();
        let y = file.text.match_indices("(20.,77.25,").next().unwrap().0;
        file.text.replace_range(y + 5..y + 10, odd);
        let tree = file.read();
        assert_eq!(tree.misplaced, ["Middle"], "{odd}");
        assert!(damaged(&tree).is_empty(), "{odd}: {:?}", damaged(&tree));
        assert_eq!(faces(&tree), [3, 3, 3], "{odd}");
        let (min, max) = tree.flat.solids[1].shape.bounding_box().unwrap();
        assert!((min[0] + max[0]).abs() < 1e-6 && (min[1] + max[1]).abs() < 1e-6);
        let TreeContent::Assembly(placed) = &tree.products[tree.roots[0].product].content else {
            panic!("the rods lie in an assembly");
        };
        assert_eq!(placed.len(), 3, "it keeps its place among the others");
        assert_eq!((placed[1].location, placed[1].scale), (IDENTITY, 1.0));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_file_with_nothing_but_a_damaged_part_still_names_it() {
    wasm_libc::init();
    let mut file = Edited::new(&part("Wheel", 7.5));
    let point = file.text.find("CARTESIAN_POINT('',(7.5,").unwrap() + 20;
    file.text.replace_range(point..point + 3, "1E400");
    let tree = file.read();
    assert_eq!(damaged(&tree), ["Wheel"]);
    assert_eq!(faces(&tree), [0]);
}

/// The east value of the second has the zone in front, as maps of Germany do. In mm.
#[wasm_bindgen_test(unsupported = test)]
fn a_part_as_far_away_as_a_map_puts_it_can_be_worked_with() {
    wasm_libc::init();
    for east in [6.9e8, 3.25e10] {
        let far = [
            [1.0, 0.0, 0.0, east],
            [0.0, 1.0, 0.0, 5.93e9],
            [0.0, 0.0, 1.0, 5e5],
        ];
        let part = Product {
            name: "Column".into(),
            content: Content::Part(column(), None),
        };
        // The second time the coordinates are in the points of the part.
        let mut file = Edited::new(&assembly("Site", vec![(far, part)]));
        for exported in [false, true] {
            let tree = file.read();
            assert!(damaged(&tree).is_empty() && tree.misplaced.is_empty());
            assert_eq!(faces(&tree), [3], "{east}, exported: {exported}");
            let part = &tree.flat.solids[0].shape;
            let (min, max) = part.bounding_box().unwrap();
            for (axis, (middle, size)) in [(east, 600.0), (5.93e9, 600.0)].into_iter().enumerate() {
                assert!((f64::midpoint(min[axis], max[axis]) - middle).abs() < 1.0);
                assert!((max[axis] - min[axis] - size).abs() < 1.0);
            }
            assert!(!part.mesh().unwrap().indices().is_empty());
            let mut fillet = part.fillet().unwrap();
            let rim = part.edges().next().unwrap();
            fillet.add(30.0, &rim).unwrap();
            let rounded = fillet.build().unwrap();
            assert_eq!(rounded.faces().count(), 4);
            assert!(!rounded.mesh().unwrap().indices().is_empty());
            file = Edited::new(&Product {
                name: "Column".into(),
                content: Content::Part(part.clone(), None),
            });
        }
    }
}

/// A round column 60 cm wide and 2.5 m high.
fn column() -> Shape {
    let base = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    Shape::cylinder(&base, 300.0, 2500.0).unwrap()
}
