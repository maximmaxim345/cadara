//! A STEP file with several parts imports as an Assembly, with a document for each part and
//! assembly of the file, placed where the file places them.

mod common;

use assembly_module::assembly::Instance;
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use model_io::step_import::{add_assembly, counts, Counts};
use modeling_module::operation::import::{
    read_ahead, Damage, Outline, OutlineContent, OutlineProduct, PlacedProduct, Scale,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use occara::geom::{Transformation, Vector};
use occara::shape::Shape;
use occara::step::{Content, Location, Product, ReadWatch, IDENTITY};
use project::{Attachment, ChangeBuilder, DataId, FolderPath, Project, ProjectView};
use std::path::Path;
use std::sync::Arc;
use wasm_bindgen_test::wasm_bindgen_test;

const FRAME: &[u8] = include_bytes!("../../occara/tests/data/frame-shared.step");
const BRACKET: &[u8] = include_bytes!("../../occara/tests/data/bracket.step");

fn part(name: &str, shape: Shape) -> Product {
    Product {
        name: name.into(),
        content: Content::Part(shape, None),
    }
}

fn read(bytes: &[u8]) -> (Arc<Attachment>, Outline) {
    let contents = Arc::new(Attachment::new(bytes.to_vec()));
    let outline = read_ahead(&contents, &ReadWatch::new()).unwrap().unwrap();
    (contents, outline)
}

/// Imports `bytes` as an Assembly into the root folder of `project` and returns its primary data.
fn import(project: &mut Project, file: &str, bytes: &[u8]) -> DataId {
    let (contents, outline) = read(bytes);
    import_as(project, file, contents, &outline)
}

fn import_as(
    project: &mut Project,
    file: &str,
    contents: Arc<Attachment>,
    outline: &Outline,
) -> DataId {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let file = Path::new(file);
    let root = FolderPath::Root;
    let id = add_assembly(
        &view,
        &mut cb,
        &root,
        file,
        contents,
        outline,
        modeling_module::expression::LengthUnit::Millimeter,
    )
    .unwrap()
    .0;
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    view.open_document(id).unwrap().primary()
}

fn instances(view: &ProjectView, assembly: DataId) -> Vec<Instance> {
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    data.persistent.instances().to_vec()
}

fn name_of(view: &ProjectView, data: DataId) -> String {
    let id = view.owner_of(data).unwrap();
    view.open_document(id).unwrap().name().into_owned()
}

/// What `assembly` places, one line per instance, indented by its depth.
fn tree(view: &ProjectView, assembly: DataId, depth: usize, out: &mut Vec<String>) {
    for instance in instances(view, assembly) {
        assert!(instance.grounded);
        let source = name_of(view, instance.source);
        out.push(format!(
            "{}{source} #{} {:?}",
            "  ".repeat(depth),
            instance.number,
            instance.name
        ));
        if view
            .open_data_by_id::<AssemblyModule>(instance.source)
            .is_some()
        {
            tree(view, instance.source, depth + 1, out);
        }
    }
}

fn names(view: &ProjectView) -> Vec<String> {
    let mut names: Vec<_> = view
        .documents()
        .map(|d| d.path().unwrap().as_str().to_owned())
        .collect();
    names.sort();
    names
}

#[wasm_bindgen_test(unsupported = test)]
fn a_nested_assembly_keeps_its_tree_and_its_places() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import(&mut project, "table frame.step", FRAME);
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());

    assert_eq!(
        names(&view),
        [
            "/table frame/Bolt",
            "/table frame/Foot",
            "/table frame/Frame",
            "/table frame/Leg",
            "/table frame/Part 4",
            "/table frame/Plate",
        ]
    );
    let mut found = Vec::new();
    tree(&view, assembly, 0, &mut found);
    assert_eq!(
        found,
        [
            "Plate #1 \"\"",
            "Leg #1 \"\"",
            "  Foot #1 \"\"",
            "  Bolt #1 \"\"",
            "Leg #2 \"\"",
            "  Foot #1 \"\"",
            "  Bolt #1 \"\"",
            "Part 4 #1 \"\"",
        ]
    );
    assert_eq!(project.attachment_ids().len(), 1);

    let built = ModelCache::new(modules::kinds())
        .built(&view, assembly)
        .unwrap();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let file = occara::step::read(FRAME).unwrap();
    let solids = built.shape.solids();
    assert_eq!(solids.len(), file.solids.len());
    for (solid, expected) in solids.iter().zip(&file.solids) {
        let (at, volume) = solid.measures().map(|m| (m.center, m.volume)).unwrap();
        let (expected_at, expected_volume) = expected
            .shape
            .measures()
            .map(|m| (m.center, m.volume))
            .unwrap();
        assert!((volume - expected_volume).abs() < 1e-6 * expected_volume);
        for axis in 0..3 {
            assert!(
                (at[axis] - expected_at[axis]).abs() < 1e-6,
                "{:?}: {at:?} is not {expected_at:?}",
                expected.name
            );
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_placed_twice_is_one_document_and_a_second_import_numbers_its_names() {
    wasm_libc::init();
    let mut project = Project::new();
    let (_, outline) = read(BRACKET);
    assert_eq!(
        counts(&outline),
        Counts {
            parts: 2,
            placed: 3,
            assemblies: 1,
        }
    );
    assert_eq!(outline.bodies, 3);
    import(&mut project, "bracket.step", BRACKET);
    let second = import(&mut project, "bracket.step", BRACKET);
    let view = project.create_view(&modules::registry()).unwrap();
    assert_eq!(names(&view).len(), 6);
    assert!(names(&view).iter().any(|n| n == "/bracket 2/Pin 2"));
    let mut found = Vec::new();
    tree(&view, second, 0, &mut found);
    assert_eq!(found, ["Plate 2 #1 \"\"", "Pin 2 #1 \"\"", "Pin 2 #2 \"\""]);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_import_notes_the_file_and_the_place_each_instance_comes_from() {
    wasm_libc::init();
    let mut project = Project::new();
    let assembly = import(&mut project, "bracket.step", BRACKET);
    let view = project.create_view(&modules::registry()).unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let [file] = data.persistent.files() else {
        panic!("one file is noted");
    };
    assert_eq!(Some(&file.attachment), project.attachment_ids().first());
    assert!(file.part.is_some() && file.missing_files.is_empty());
    for instance in data.persistent.instances() {
        let origin = instance.origin.as_ref().unwrap();
        assert_eq!(origin.file, file.id);
        assert_eq!(origin.placement, instance.placement);
    }
    let nths: Vec<_> = data
        .persistent
        .instances()
        .iter()
        .map(|i| i.origin.as_ref().unwrap().nth)
        .collect();
    let names: Vec<_> = data
        .persistent
        .instances()
        .iter()
        .map(|i| i.origin.as_ref().unwrap().occurrence.clone())
        .collect();
    for (at, name) in names.iter().enumerate() {
        let before = names[..at].iter().filter(|n| *n == name).count();
        assert_eq!(nths[at] as usize, before);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_top_assembly_alone_notes_the_files_an_import_lacked() {
    wasm_libc::init();
    let mut project = Project::new();
    let (contents, mut outline) = read(FRAME);
    outline.missing_files = vec!["bolt.step".into()];
    let top = import_as(&mut project, "frame.step", contents, &outline);
    let view = project.create_view(&modules::registry()).unwrap();
    let assemblies: Vec<_> = view.open_data_by_type::<AssemblyModule>().collect();
    assert_eq!(assemblies.len(), 2);
    for assembly in assemblies {
        let lacks = if assembly.id == top {
            vec!["bolt.step".to_owned()]
        } else {
            vec![]
        };
        assert_eq!(assembly.persistent.files()[0].missing_files, lacks);
    }
}

fn placed(product: usize, name: &str, location: Location, scale: f64) -> PlacedProduct {
    PlacedProduct {
        name: name.into(),
        product,
        location,
        scale: Scale::new(scale),
    }
}

fn product(name: &str, content: OutlineContent) -> OutlineProduct {
    OutlineProduct {
        name: name.into(),
        nth: 0,
        content,
    }
}

const fn shifted(x: f64) -> Location {
    let mut at = IDENTITY;
    at[0][3] = x;
    at
}

/// A file of one cube part, its outline replaced by one the kernel writes no file for.
fn cube_file(products: Vec<OutlineProduct>) -> (Arc<Attachment>, Outline) {
    let cube = common::cube(10.0)
        .moved_op(&Transformation::translation(&Vector::new(2.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let (contents, outline) = read(&occara::step::write(&part("Cube", cube)).unwrap());
    let roots = vec![placed(0, "Top", IDENTITY, 1.0)];
    (
        contents,
        Outline {
            products,
            roots,
            ..outline
        },
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn a_mirrored_and_a_scaled_placement_become_parts_of_their_own() {
    wasm_libc::init();
    let (contents, outline) = cube_file(vec![
        product(
            "Top",
            OutlineContent::Assembly(vec![
                placed(1, "Cube", shifted(100.0), 1.0),
                placed(1, "Left", shifted(200.0), -1.0),
                placed(2, "Inner", shifted(300.0), 2.0),
            ]),
        ),
        product(
            "Cube",
            OutlineContent::Part {
                solids: 1,
                damaged: 0,
            },
        ),
        product(
            "Inner",
            OutlineContent::Assembly(vec![placed(1, "Cube", shifted(10.0), 1.0)]),
        ),
    ]);
    let mut project = Project::new();
    let top = import_as(&mut project, "odd.step", contents, &outline);
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    assert_eq!(
        names(&view),
        [
            "/odd/Cube",
            "/odd/Cube (mirrored)",
            "/odd/Cube (scaled)",
            "/odd/Inner (scaled)",
            "/odd/Top",
        ]
    );
    let built = ModelCache::new(modules::kinds()).built(&view, top).unwrap();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let centers: Vec<(f64, f64)> = built
        .shape
        .solids()
        .iter()
        .map(|s| s.measures().map(|m| (m.center, m.volume)).unwrap())
        .map(|(at, volume)| (at[0], volume))
        .collect();
    let (min, max) = common::cube(10.0).bounding_box().unwrap();
    let middle = f64::midpoint(min[0], max[0]) + 2.0;
    for ((x, volume), (at, size)) in centers.iter().zip([
        (100.0 + middle, 1000.0),
        (200.0 - middle, 1000.0),
        (300.0 + 2.0 * (10.0 + middle), 8000.0),
    ]) {
        assert!(
            (x - at).abs() < 1e-6 && (volume - size).abs() < 1e-3,
            "{centers:?}"
        );
    }
    assert_eq!(centers.len(), 3);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_without_solids_makes_no_document_and_names_are_made_up_where_none_are_given() {
    wasm_libc::init();
    let (contents, outline) = cube_file(vec![
        product(
            "",
            OutlineContent::Assembly(vec![
                placed(1, "Skin", IDENTITY, 1.0),
                placed(2, "", IDENTITY, 1.0),
                placed(3, "", IDENTITY, 1.0),
                placed(4, "", IDENTITY, 1.0),
            ]),
        ),
        product(
            "Skin",
            OutlineContent::Part {
                solids: 0,
                damaged: 0,
            },
        ),
        product(
            "",
            OutlineContent::Part {
                solids: 1,
                damaged: 0,
            },
        ),
        product(
            "",
            OutlineContent::Assembly(vec![placed(1, "Skin", IDENTITY, 1.0)]),
        ),
        product(
            "A/B",
            OutlineContent::Part {
                solids: 1,
                damaged: 0,
            },
        ),
    ]);
    assert_eq!(
        counts(&outline),
        Counts {
            parts: 2,
            placed: 2,
            assemblies: 1,
        }
    );
    let mut project = Project::new();
    import_as(&mut project, "gear.step", contents, &outline);
    let view = project.create_view(&modules::registry()).unwrap();
    let mut names: Vec<_> = view.documents().map(|d| d.name().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["A/B", "Part 1", "gear"]);
}

#[wasm_bindgen_test(unsupported = test)]
fn several_products_outside_of_any_assembly_are_placed_in_one_named_after_the_file() {
    wasm_libc::init();
    let (contents, mut outline) = cube_file(vec![
        product(
            "Cube",
            OutlineContent::Part {
                solids: 1,
                damaged: 0,
            },
        ),
        product(
            "Block",
            OutlineContent::Part {
                solids: 1,
                damaged: 0,
            },
        ),
    ]);
    outline.roots = vec![
        placed(0, "Cube", IDENTITY, 1.0),
        placed(1, "Block", IDENTITY, 1.0),
    ];
    assert_eq!(counts(&outline).assemblies, 1);
    let mut project = Project::new();
    let top = import_as(&mut project, "pair.step", contents, &outline);
    let view = project.create_view(&modules::registry()).unwrap();
    assert_eq!(name_of(&view, top), "pair");
    assert_eq!(instances(&view, top).len(), 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn an_imported_part_holds_its_solids_where_the_part_has_them() {
    wasm_libc::init();
    let mut project = Project::new();
    import(&mut project, "table frame.step", FRAME);
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let bolt = view.documents().find(|d| d.name() == "Bolt").unwrap();
    let data = view
        .open_data_by_id::<ModelingModule>(bolt.primary())
        .unwrap();
    let ModelingOperation::Import(import) = &data.persistent.steps()[0].operation else {
        panic!("the part is one Import step");
    };
    assert_eq!(import.part.as_ref().unwrap().product, "Bolt");
    let built = ModelCache::new(modules::kinds())
        .built(&view, bolt.primary())
        .unwrap();
    assert_eq!(built.bodies.len(), 1);
    assert_eq!(built.bodies[0].label.as_deref(), Some("Bolt"));
    let (min, _) = built.shape.bounding_box().unwrap();
    assert!(min[2].abs() < 0.1, "{min:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_damaged_part_becomes_a_document_whose_step_says_so_beside_the_others() {
    wasm_libc::init();
    let shifted = |x: f64| {
        [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]
    };
    let file = Product {
        name: "Pair".into(),
        content: Content::Assembly(vec![
            (IDENTITY, part("Good", common::cube(10.0))),
            (shifted(50.0), part("Bad", common::cube(7.5))),
        ]),
    };
    let file = String::from_utf8(occara::step::write(&file).unwrap()).unwrap();
    assert!(file.contains("7.5,"));
    let (contents, outline) = read(file.replacen("7.5,", "1E400,", 1).as_bytes());
    let damage = Damage {
        part: "Bad".into(),
        missing: 1,
        bodies: 1,
    };
    assert_eq!(outline.damaged, [damage]);
    let made = counts(&outline);
    assert_eq!((made.parts, outline.bodies), (2, 1));

    let mut project = Project::new();
    let top = import_as(&mut project, "pair.step", contents, &outline);
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    assert_eq!(names(&view), ["/pair/Bad", "/pair/Good", "/pair/Pair"]);
    let cache = ModelCache::new(modules::kinds());
    assert_eq!(cache.built(&view, top).unwrap().shape.solids().len(), 1);
    let bad = view
        .documents()
        .find(|document| document.name() == "Bad")
        .unwrap();
    let built = cache.built(&view, bad.primary()).unwrap();
    let errors: Vec<_> = built.errors.iter().map(|e| e.error.to_string()).collect();
    assert!(errors[0].contains("beyond 100,000 km"), "{errors:?}");
}
