//! Every body of the baseline projects exports as STL, 3MF and OBJ enclosing its
//! volume, and Measure reads it, its first faces and its first edges as
//! recorded in `data/baselines/<name>-measure.json`, which
//! `CADARA_RECORD=1` writes. The triangles themselves vary by platform, so
//! only the measurements are recorded.

mod common;

use model_cache::ModelCache;
use model_io::measure::{measure, BodyProperties, Measurement, Quantity, Target};
use model_io::mesh_export::{obj, stl, three_mf, Refinement, ShadedTriangles, Triangles};
use modeling_module::body::Body;
use modeling_module::ModelingModule;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use storage::files::{deserialize_project, unarchive_project};

fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/baselines")
        .join(file)
}

fn open(file: &str) -> Arc<project::ProjectView> {
    let bytes = std::fs::read(path(file)).expect("the baseline is readable");
    let archive = unarchive_project(&bytes).expect("the baseline unarchives");
    let reg = modules::registry();
    let project = deserialize_project(&archive.project_file, &reg).expect("the baseline loads");
    Arc::new(project.create_view(&reg).expect("the baseline replays"))
}

fn quantity(quantity: &Quantity) -> Value {
    match quantity {
        Quantity::Distance(v) => json!({ "distance": v }),
        Quantity::Angle(v) => json!({ "angle": v }),
        Quantity::Length(v) => json!({ "length": v }),
        Quantity::Area(v) => json!({ "area": v }),
        Quantity::Radius(v) => json!({ "radius": v }),
        Quantity::Diameter(v) => json!({ "diameter": v }),
        Quantity::Position(v) => json!({ "position": v }),
        Quantity::Volume(v) => json!({ "volume": v }),
        Quantity::SurfaceArea(v) => json!({ "surface_area": v }),
        Quantity::CenterOfMass(v) => json!({ "center_of_mass": v }),
        Quantity::Components(v) => json!({ "components": v }),
        Quantity::PlaneDistance(v) => json!({ "plane_distance": v }),
        Quantity::AxisDistance(v) => json!({ "axis_distance": v }),
    }
}

fn measurement(measured: &Measurement) -> Value {
    json!({
        "quantities": measured.quantities.iter().map(quantity).collect::<Vec<_>>(),
        "line": measured.line,
    })
}

/// The signed volume the triangles of a binary STL enclose.
fn stl_volume(bytes: &[u8]) -> f64 {
    bytes[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .map(|record| {
            let value = |i: usize| {
                f64::from(f32::from_le_bytes(
                    record[4 * i..4 * i + 4].try_into().expect("four bytes"),
                ))
            };
            let corner =
                |c: usize| nalgebra::Vector3::new(value(c * 3), value(c * 3 + 1), value(c * 3 + 2));
            corner(1).dot(&corner(2).cross(&corner(3))) / 6.0
        })
        .sum()
}

/// The names of the objects of a 3MF package and how many triangles they hold.
fn three_mf_objects(bytes: Vec<u8>) -> Vec<(String, usize)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip archive");
    let mut model = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("3D/3dmodel.model").expect("the model"),
        &mut model,
    )
    .expect("UTF-8");
    model
        .split("<object ")
        .skip(1)
        .map(|object| {
            let name = object
                .split("name=\"")
                .nth(1)
                .and_then(|rest| rest.split('"').next())
                .expect("a named object");
            (name.to_owned(), object.matches("<triangle ").count())
        })
        .collect()
}

/// The signed volume the triangles of an OBJ file enclose. Panics unless it holds `count` of them
/// and their normals have a length of 1 and nearly all point to their front.
fn obj_volume(bytes: &[u8], count: usize, name: &str) -> f64 {
    let text = std::str::from_utf8(bytes).expect("UTF-8");
    let read = |start: &str| -> Vec<nalgebra::Vector3<f64>> {
        text.lines()
            .filter_map(|line| line.strip_prefix(start))
            .map(|line| {
                let numbers = line.split(' ').map(|n| n.parse().expect("a number"));
                nalgebra::Vector3::from_iterator(numbers)
            })
            .collect()
    };
    let (vertices, normals) = (read("v "), read("vn "));
    for normal in &normals {
        assert!((normal.norm() - 1.0).abs() < 1e-3, "{name}: {normal:?}");
    }
    let mut triangles = 0;
    let mut volume = 0.0;
    let mut backwards = 0;
    for line in text.lines().filter_map(|line| line.strip_prefix("f ")) {
        triangles += 1;
        let corners: Vec<(usize, usize)> = line
            .split(' ')
            .map(|corner| {
                let (vertex, normal) = corner.split_once("//").expect("a normal");
                let number = |n: &str| n.parse::<usize>().expect("a number") - 1;
                (number(vertex), number(normal))
            })
            .collect();
        let [a, b, c] = [0, 1, 2].map(|i| vertices[corners[i].0]);
        volume += a.dot(&b.cross(&c)) / 6.0;
        let front = (b - a).cross(&(c - a));
        backwards += corners
            .iter()
            .filter(|(_, n)| normals[*n].dot(&front) < 0.0)
            .count();
    }
    assert_eq!(triangles, count, "{name}");
    // Low refinement cuts a curve tighter than its deflection into triangles a normal can turn
    // away from.
    assert!(
        backwards * 100 <= 3 * count,
        "{name}: {backwards} of {} normals point to the back",
        3 * count
    );
    volume
}

/// The two targets lying first by centroid and size, since the kernel may list faces and edges in another order on each build.
fn first_two(targets: impl Iterator<Item = (Option<([f64; 3], f64)>, Target)>) -> Vec<Target> {
    let mut keyed: Vec<([i64; 4], Target)> = targets
        .filter_map(|(at, target)| {
            let ([x, y, z], size) = at?;
            Some(([x, y, z, size].map(|v| (v * 1e4).round() as i64), target))
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed
        .into_iter()
        .take(2)
        .map(|(_, target)| target)
        .collect()
}

/// Exports `body` as STL, 3MF and OBJ, checks all hold its triangles and enclose its volume, and measures it.
fn body_record(body: &Body) -> Value {
    let refinement = Refinement::Low;
    let triangles = Triangles::of(&body.shape, refinement).expect("the body meshes");
    let name = body.default_name();
    let stl = stl(std::slice::from_ref(&triangles));
    let count = u32::from_le_bytes(stl[80..84].try_into().expect("four bytes")) as usize;
    assert_eq!(count, triangles.triangles.len(), "{name}");
    assert_eq!(stl.len(), 84 + 50 * count, "{name}");
    assert_eq!(
        three_mf_objects(three_mf(&[(name.clone(), triangles)])),
        [(name.clone(), count)]
    );

    let shaded = ShadedTriangles::of(&body.shape, refinement).expect("the body meshes");
    let enclosed = stl_volume(&stl);
    let as_obj = obj_volume(&obj(&[(name.clone(), shaded)]), count, &name);
    assert!(
        (as_obj - enclosed).abs() <= 1e-6 * enclosed.abs(),
        "{name} encloses {as_obj} as OBJ, {enclosed} as STL"
    );

    let properties = BodyProperties::of(&body.shape).expect("the body measures");
    if let Some((volume, _)) = properties.solid {
        let off = properties.area * refinement.deflection();
        assert!(
            (enclosed - volume).abs() <= off,
            "{name} encloses {enclosed} as STL, {volume} as a solid"
        );
    }

    let faces = first_two(
        body.shape
            .faces()
            .map(|f| (f.centroid_and_area(), Target::Face(f))),
    );
    let edges = first_two(
        body.shape
            .edges()
            .map(|e| (e.centroid_and_length(), Target::Edge(e))),
    );
    let alone = |targets: &[Target]| {
        targets
            .first()
            .map(|t| measurement(&measure(std::slice::from_ref(t))))
    };
    json!({
        "name": name,
        "body": properties.quantities().iter().map(quantity).collect::<Vec<_>>(),
        "part": measurement(&measure(&[
            Target::Part(body.shape.clone()),
            Target::Point([0.0, 0.0, 0.0]),
        ])),
        "face": alone(&faces),
        "faces": measurement(&measure(&faces)),
        "edge": alone(&edges),
        "edges": measurement(&measure(&edges)),
    })
}

fn record_of(file: &str) -> Value {
    let view = open(file);
    let cache = ModelCache::new(modules::kinds());
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let mut parts = Vec::new();
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            if view.open_data_by_id::<ModelingModule>(*data).is_none() {
                continue;
            }
            let built = cache.built(&view, *data).expect("the part builds");
            parts.push(json!({
                "name": format!("{} {index}", document.name()),
                "bodies": built.bodies.iter().map(body_record).collect::<Vec<_>>(),
            }));
        }
    }
    Value::Array(parts)
}

fn check(name: &str) {
    let now = record_of(&format!("{name}.cadara"));
    let record = format!("{name}-measure.json");
    if common::recording() {
        let text = serde_json::to_string_pretty(&now).expect("a record serializes");
        std::fs::write(path(&record), text + "\n").expect("the record is writable");
        common::written(&record);
    }
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(path(&record)).expect("the record exists, CADARA_RECORD=1 writes it"),
    )
    .expect("the record is JSON");
    let mut out = Vec::new();
    common::differences(name, &recorded, &now, 1e-6, &mut out);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

macro_rules! baselines {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                check($name);
            }
        )*

        #[test]
        fn every_baseline_is_exported_and_measured() {
            let mut missing: Vec<String> = std::fs::read_dir(path(""))
                .expect("the baselines are listed")
                .map(|entry| entry.expect("the baselines are listed").path())
                .filter(|file| file.extension().is_some_and(|e| e == "cadara"))
                .filter_map(|file| Some(file.file_stem()?.to_str()?.to_owned()))
                .filter(|name| ![$($name),*].contains(&name.as_str()))
                .collect();
            missing.sort();
            assert!(missing.is_empty(), "Add {missing:?} to `baselines!`.");
        }
    };
}

baselines! {
    coil: "coil",
    drybox: "Drybox",
    drybox_1: "Drybox-1",
    example: "example",
    example_desk_lamp: "example-desk-lamp",
    holes: "holes",
    pin_in_hole: "pin-in-hole",
    polygons: "polygons",
    settled_angle: "settled-angle",
    settled_sketch: "settled-sketch",
    sketch_fillets: "sketch-fillets",
    sketch_offset: "sketch-offset",
    sweep_chain: "sweep-chain",
    tester_a: "tester-a",
    tester_b: "tester-b",
    tester_b_limits: "tester-b-limits",
    contour_flange: "contour-flange",
    flange: "flange",
    convert_to_sheet: "convert-to-sheet",
}
