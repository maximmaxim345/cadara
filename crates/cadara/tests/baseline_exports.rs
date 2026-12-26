//! Every body of the baseline projects exports as STL, 3MF and OBJ enclosing its
//! volume, and Measure reads it, its first faces and its first edges as
//! recorded in `data/baselines/<name>-measure.json`, which
//! `CADARA_RECORD=1` writes. The triangles themselves vary by platform, so
//! only the measurements are recorded.

mod common;
use common::{baseline_path, open_baseline};

use model_cache::ModelCache;
use model_io::measure::{measure, BodyProperties, Measurement, Quantity, Target};
use model_io::mesh_export::{self, obj, stl, three_mf, Refinement, ShadedTriangles, Triangles};
use modeling_module::body::Body;
use modeling_module::ModelingModule;
use serde_json::{json, Value};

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
    let object = mesh_export::Body {
        name: name.clone(),
        base: None,
        triangles,
    };
    assert_eq!(
        three_mf_objects(three_mf(&[object.into()])),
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
            .map(|e| (e.centroid_and_length(), Target::Edge(e)))
            // The tip of a cone is an edge without a length, whose centroid differs by platform.
            .filter(|(at, _)| at.is_some_and(|(_, length)| length > 1e-6)),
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

/// The largest extent of `body` in millimeters, at least 1.
fn size(body: &Body) -> f64 {
    let (low, high) = body.shape.bounding_box().expect("the body has a box");
    (0..3)
        .map(|axis| high[axis] - low[axis])
        .fold(1.0, f64::max)
}

/// The record of a baseline and the size of each of its bodies.
fn record_of(file: &str) -> (Value, Vec<f64>) {
    let view = open_baseline(file);
    let cache = ModelCache::new(modules::kinds());
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let mut parts = Vec::new();
    let mut sizes = Vec::new();
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            if view.open_data_by_id::<ModelingModule>(*data).is_none() {
                continue;
            }
            let built = cache.built(&view, *data).expect("the part builds");
            sizes.extend(built.bodies.iter().map(size));
            parts.push(json!({
                "name": format!("{} {index}", document.name()),
                "bodies": built.bodies.iter().map(body_record).collect::<Vec<_>>(),
            }));
        }
    }
    (Value::Array(parts), sizes)
}

/// What Measure lists of each body of a record.
fn listed(record: &mut Value) -> impl Iterator<Item = &mut Value> {
    let parts = record.as_array_mut().into_iter().flatten();
    parts
        .filter_map(|part| part["bodies"].as_array_mut())
        .flatten()
        .map(|body| &mut body["body"])
}

/// Takes the center of mass out of what Measure lists of a body.
fn take_center(listed: &mut Value) -> Option<[f64; 3]> {
    let center = listed
        .as_array_mut()?
        .iter_mut()
        .find_map(|quantity| quantity.as_object_mut()?.get_mut("center_of_mass"))?
        .take();
    serde_json::from_value(center).ok()
}

/// Where `now` differs from `recorded` by more than 1e-6 of a number, and of the body's size for
/// its center of mass, which is a place on the body and may lie at zero.
fn differences(name: &str, mut recorded: Value, mut now: Value, sizes: &[f64]) -> Vec<String> {
    let mut out = Vec::new();
    let bodies = listed(&mut recorded).zip(listed(&mut now)).zip(sizes);
    for (index, ((recorded, now), size)) in bodies.enumerate() {
        let (recorded, now) = (take_center(recorded), take_center(now));
        let close = match (recorded, now) {
            (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-6 * size),
            _ => recorded == now,
        };
        if !close {
            out.push(format!(
                "{name} body {index}, {size} mm: center of mass recorded {recorded:?}, now {now:?}"
            ));
        }
    }
    common::differences(name, &recorded, &now, 1e-6, &mut out);
    out
}

fn recorded(name: &str) -> Value {
    serde_json::from_slice(
        &std::fs::read(baseline_path(&format!("{name}-measure.json")))
            .expect("the record exists, CADARA_RECORD=1 writes it"),
    )
    .expect("the record is JSON")
}

fn check(name: &str) {
    let (now, sizes) = record_of(&format!("{name}.cadara"));
    if common::recording() {
        let record = format!("{name}-measure.json");
        let text = serde_json::to_string_pretty(&now).expect("a record serializes");
        std::fs::write(baseline_path(&record), text + "\n").expect("the record is writable");
        common::written(&record);
    }
    let out = differences(name, recorded(name), now, &sizes);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn a_center_of_mass_off_by_a_hundred_thousandth_of_the_body_is_found() {
    let (now, sizes) = record_of("settled-sketch.cadara");
    let moved = |axis: usize, by: f64| {
        let mut moved = now.clone();
        let mut bodies = listed(&mut moved);
        let quantities = bodies.next().and_then(Value::as_array_mut);
        let center = quantities
            .into_iter()
            .flatten()
            .find_map(|quantity| quantity.get_mut("center_of_mass"))
            .expect("the first body has a center of mass");
        center[axis] = json!(center[axis].as_f64().expect("a number") + by * sizes[0]);
        drop(bodies);
        differences("moved", now.clone(), moved, &sizes)
    };
    for axis in 0..3 {
        assert_eq!(moved(axis, 5e-7), [""; 0]);
        assert_eq!(moved(axis, 1e-5).len(), 1);
        assert_eq!(moved(axis, -1e-5).len(), 1);
    }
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
            let mut missing: Vec<String> = std::fs::read_dir(baseline_path(""))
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
    align: "align",
    ball_arms: "ball-arms",
    body_materials: "body-materials",
    closed_loft: "closed-loft",
    coil: "coil",
    comments: "comments",
    combine_gap: "combine-gap",
    datum_axes: "datum-axes",
    draft: "draft",
    taper: "taper",
    datum_planes: "datum-planes",
    delete_face: "delete-face",
    copies_of_copies: "copies-of-copies",
    drybox: "Drybox",
    drybox_1: "Drybox-1",
    door_on_two_hinges: "door-on-two-hinges",
    drawing: "drawing",
    example: "example",
    example_desk_lamp: "example-desk-lamp",
    exploded_views: "exploded-views",
    flat_loft: "flat-loft",
    four_bar: "four-bar",
    hole_pockets: "hole-pockets",
    gears: "gears",
    four_bar_together: "four-bar-together",
    flexible_door: "flexible-door",
    holes: "holes",
    joint_conflict: "joint-conflict",
    lid: "lid",
    move_face: "move-face",
    materials: "materials",
    named_views: "named-views",
    offset_face: "offset-face",
    thicken: "thicken",
    merged_peers: "merged-peers",
    lid_snap: "lid-snap",
    pin_in_hole: "pin-in-hole",
    ball_in_socket: "ball-in-socket",
    polygons: "polygons",
    round_holes: "round-holes",
    settled_angle: "settled-angle",
    settled_copies: "settled-copies",
    settled_sketch: "settled-sketch",
    shared_copy_ids: "shared-copy-ids",
    sketch_fillets: "sketch-fillets",
    sketch_offset: "sketch-offset",
    sketch_offset_curves: "sketch-offset-curves",
    slider_crank: "slider-crank",
    step_assembly: "step-assembly",
    step_assembly_replaced: "step-assembly-replaced",
    step_import: "step-import",
    step_import_mirrored: "step-import-mirrored",
    step_replaced: "step-replaced",
    sweep_chain: "sweep-chain",
    tangent_loft: "tangent-loft",
    tester_a: "tester-a",
    tester_b: "tester-b",
    tester_b_limits: "tester-b-limits",
    rib: "rib",
    contour_flange: "contour-flange",
    flange: "flange",
    convert_to_sheet: "convert-to-sheet",
    thread: "thread",
    text_on_curves: "text-on-curves",
}
