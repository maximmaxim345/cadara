//! The mesh the view draws of every part and assembly of the baseline
//! projects names, places and attributes its faces and edges as recorded in
//! `data/baselines/<name>-mesh.json`, which `CADARA_RECORD=1` writes, and
//! reads back from the bytes the web worker sends unchanged. The triangles
//! vary by platform, so only what they add up to per face and edge is
//! recorded, within a tolerance of their own. A model placing others records
//! each placed instance once, summed over its faces and edges, since the
//! record of its source holds them one by one.
//!
//! The record holds on Linux, Windows and macOS: faces and edges are listed
//! by labels every platform gives alike, and kernel results compare within
//! 1e-4. It leaves out what the kernel builds differently by platform: the
//! plane normal and curve numbers of a fingerprint, the centroid of an edge's
//! fingerprint and whether an edge is smooth.
//!
//! Shading normals are not recorded. Each vertex's is checked to be a unit
//! vector, or zero where its surface has none, on the outer side of every
//! triangle it belongs to that is higher than the view's deflection.

mod common;
use common::{baseline_path, open_baseline};

use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::RichMesh;
use model_mesh::snap::SnapPoint;
use modeling_module::persistent_data::Derive;
use modeling_module::VIEW_DEFLECTION;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A short key of `value` that stays the same on every platform and toolchain.
fn key(value: &impl serde::Serialize) -> String {
    let bytes = serde_json::to_vec(value).expect("names serialize to JSON");
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

fn keys<T: serde::Serialize>(values: &[T]) -> String {
    let mut keys: Vec<String> = values.iter().map(key).collect();
    keys.sort();
    key(&keys)
}

/// How far kernel results may differ by platform, relative to their size and at least 1.
const EXACT: f64 = 1e-4;
/// How far the areas and summed normals of the mesh may be off.
const MESHED: f64 = 2e-3;
/// How far the summed normal of a curved face may lean, for each square millimeter of it. Platforms
/// place the triangles of a thread differently, which leans a narrow face of it by up to 4e-4.
const LEAN: f64 = 1e-3;

/// Baselines whose parts another baseline records, of which only the assemblies are recorded.
const ASSEMBLIES_ONLY: &[&str] = &["tester-b-limits"];

/// The kind of `snap` with `at`, where it or the snaps sharing its label lie summed.
fn snap(snap: &SnapPoint, at: glam::DVec3) -> Value {
    json!([format!("{:?}", snap.kind), at.to_array()])
}

/// The area of `triangles`, their normals summed by area and their centroid.
fn surface(mesh: &RichMesh, triangles: &[u32]) -> (f64, glam::DVec3, glam::DVec3) {
    let (area, normal, moment) = triangles.as_chunks::<3>().0.iter().fold(
        (0.0, glam::DVec3::ZERO, glam::DVec3::ZERO),
        |(area, normal, moment), triangle| {
            let [a, b, c] = triangle.map(|i| mesh.mesh.vertices[i as usize].as_dvec3());
            let cross = (b - a).cross(c - a) / 2.0;
            let size = cross.length();
            (
                area + size,
                normal + cross,
                moment + size * (a + b + c) / 3.0,
            )
        },
    );
    (
        area,
        normal,
        if area > 0.0 { moment / area } else { moment },
    )
}

/// The total length of `polylines` and their centroid.
fn lines<'a>(polylines: impl IntoIterator<Item = &'a Vec<glam::Vec3>>) -> (f64, glam::DVec3) {
    let (length, moment) = polylines
        .into_iter()
        .flat_map(|polyline| polyline.windows(2))
        .fold((0.0, glam::DVec3::ZERO), |(length, moment), pair| {
            let [a, b] = [pair[0].as_dvec3(), pair[1].as_dvec3()];
            let size = a.distance(b);
            (length + size, moment + size * (a + b) / 2.0)
        });
    (
        length,
        if length > 0.0 {
            moment / length
        } else {
            moment
        },
    )
}

/// `items` under a label every platform gives them alike, each label holding those it can't tell apart.
fn labelled<T>(items: &[T], label: impl Fn(&T) -> String) -> BTreeMap<String, Vec<&T>> {
    let mut labelled: BTreeMap<String, Vec<&T>> = BTreeMap::new();
    for item in items {
        labelled.entry(label(item)).or_default().push(item);
    }
    labelled
}

/// What `mesh` shows, split into the part exact on every platform and the part its triangles make.
/// Faces and edges are labelled by their name and what else tells them apart without numbers,
/// with the numbers of those sharing a label summed.
fn record_of_mesh(mesh: &RichMesh) -> (Value, Value) {
    let triangles_of = |face: &model_mesh::rich_mesh::PickableFace| {
        &mesh.mesh.indices[face.start..face.start + face.count]
    };
    let bodies_of = |face: &model_mesh::rich_mesh::PickableFace| {
        let mut bodies: Vec<u32> = triangles_of(face)
            .iter()
            .map(|node| mesh.bodies[*node as usize])
            .collect();
        bodies.sort_unstable();
        bodies.dedup();
        bodies
    };
    let faces = labelled(&mesh.faces, |face| {
        key(&json!([
            key(&face.name),
            keys(&face.adjacency.to_vec()),
            face.planar,
            face.axial,
            face.cylinder.map(|c| format!("{c:?}")),
            face.snap.as_ref().map(|s| format!("{:?}", s.kind)),
            keys(&face.edges.to_vec()),
            bodies_of(face),
            geometry_kind(&face.fingerprint),
        ]))
    });
    let edges = labelled(&mesh.edges, |edge| {
        key(&json!([
            key(&edge.name),
            keys(&edge.adjacency.to_vec()),
            edge.axial,
            edge.snaps
                .iter()
                .map(|s| format!("{:?}", s.kind))
                .collect::<Vec<_>>(),
            geometry_kind(&edge.fingerprint),
        ]))
    });

    let mut exact_faces = Vec::new();
    let mut meshed_faces = Vec::new();
    for (label, group) in &faces {
        let face = group[0];
        let (mut size, mut centroid, mut at) = (0.0, glam::DVec3::ZERO, glam::DVec3::ZERO);
        let (mut area, mut normal, mut middle) = (0.0, glam::DVec3::ZERO, glam::DVec3::ZERO);
        for face in group {
            size += face.fingerprint.size;
            centroid += glam::DVec3::from_array(face.fingerprint.centroid);
            at += face
                .snap
                .as_ref()
                .map_or(glam::DVec3::ZERO, |s| s.at.as_dvec3());
            let (a, n, c) = surface(mesh, triangles_of(face));
            (area, normal, middle) = (area + a, normal + n, middle + c);
        }
        exact_faces.push(json!({
            "name": label,
            "count": group.len(),
            "size": size,
            "centroid": centroid.to_array(),
            "geometry": geometry_kind(&face.fingerprint),
            "adjacency": keys(&face.adjacency.to_vec()),
            "planar": face.planar,
            "axial": face.axial,
            "cylinder": face.cylinder.map(|c| format!("{c:?}")),
            "snap": face.snap.as_ref().map(|s| snap(s, at)),
            "edges": keys(&face.edges.to_vec()),
            "bodies": bodies_of(face),
        }));
        meshed_faces.push(json!({
            "name": label,
            "area": area,
            "normal": normal.to_array(),
            "centroid": middle.to_array(),
        }));
    }
    let mut exact_edges = Vec::new();
    let mut meshed_edges = Vec::new();
    for (label, group) in &edges {
        let edge = group[0];
        let mut snaps = vec![glam::DVec3::ZERO; edge.snaps.len()];
        for edge in group {
            for (sum, s) in snaps.iter_mut().zip(&edge.snaps) {
                *sum += s.at.as_dvec3();
            }
        }
        exact_edges.push(json!({
            "name": label,
            "count": group.len(),
            "size": group.iter().map(|edge| edge.fingerprint.size).sum::<f64>(),
            "geometry": geometry_kind(&edge.fingerprint),
            "adjacency": keys(&edge.adjacency.to_vec()),
            "axial": edge.axial,
            "snaps": edge.snaps.iter().zip(snaps).map(|(s, at)| snap(s, at)).collect::<Vec<_>>(),
        }));
        meshed_edges.push(json!({
            "name": label,
            "length": lines(group.iter().map(|edge| &edge.polyline)).0,
        }));
    }
    let mut bodies = mesh.bodies.clone();
    bodies.sort_unstable();
    bodies.dedup();
    let exact = json!({
        "faces": exact_faces,
        "edges": exact_edges,
        "unnamed": mesh.unnamed,
        "unnamed_edges": mesh.unnamed_edges.len(),
        "bodies": bodies,
        "parts": mesh.parts.iter().map(|(part, number)| json!([key(part), number])).collect::<Vec<_>>(),
        "errors": mesh.errors.len(),
        "warnings": mesh.warnings.len(),
        "notes": mesh.notes.len(),
        "datum_frames": mesh.datum_frames.len(),
        "pieces": mesh.pieces.len(),
        "preview": mesh.preview.is_some(),
    });
    let meshed = json!({
        "faces": meshed_faces,
        "edges": meshed_edges,
        "unnamed_edges": lines(&mesh.unnamed_edges).0,
        "edge_centroid": lines(mesh.edges.iter().map(|edge| &edge.polyline)).1.to_array(),
    });
    (exact, meshed)
}

/// The kind of surface or curve of `fingerprint`, without its numbers.
fn geometry_kind(fingerprint: &modeling_module::topo::name::Fingerprint) -> String {
    match serde_json::to_value(fingerprint.geometry).expect("a fingerprint serializes to JSON") {
        Value::Object(map) => map.keys().cloned().collect(),
        other => other.to_string(),
    }
}

/// What each instance placed in `mesh` shows, summed over its faces and edges, split as in [`record_of_mesh`].
fn record_of_placed(mesh: &RichMesh) -> (Value, Value) {
    let mut exact_instances = Vec::new();
    let mut meshed_instances = Vec::new();
    for piece in &mesh.pieces {
        let faces: Vec<_> = mesh
            .faces
            .iter()
            .filter(|face| piece.indices.contains(&face.start))
            .collect();
        let edges = &mesh.edges[piece.edges.clone()];
        let mut steps: Vec<String> = faces
            .iter()
            .map(|face| key(&face.name.step))
            .chain(edges.iter().map(|edge| key(&edge.name.step)))
            .collect();
        steps.sort();
        steps.dedup();
        let face_keys: Vec<String> = faces
            .iter()
            .map(|face| {
                key(&json!([
                    key(&face.name),
                    keys(&face.adjacency.to_vec()),
                    face.planar,
                    face.axial,
                    face.cylinder.map(|c| format!("{c:?}")),
                    face.snap.as_ref().map(|s| format!("{:?}", s.kind)),
                    keys(&face.edges.to_vec()),
                    geometry_kind(&face.fingerprint),
                ]))
            })
            .collect();
        let edge_keys: Vec<String> = edges
            .iter()
            .map(|edge| {
                key(&json!([
                    key(&edge.name),
                    keys(&edge.adjacency.to_vec()),
                    edge.axial,
                    edge.snaps
                        .iter()
                        .map(|s| format!("{:?}", s.kind))
                        .collect::<Vec<_>>(),
                    geometry_kind(&edge.fingerprint),
                ]))
            })
            .collect();
        let sized =
            |fingerprints: &mut dyn Iterator<Item = &modeling_module::topo::name::Fingerprint>| {
                fingerprints.fold([0.0; 4], |sum, f| {
                    [
                        sum[0] + f.size,
                        sum[1] + f.centroid[0] * f.size,
                        sum[2] + f.centroid[1] * f.size,
                        sum[3] + f.centroid[2] * f.size,
                    ]
                })
            };
        let snap_points = faces
            .iter()
            .filter_map(|face| face.snap.as_ref())
            .chain(edges.iter().flat_map(|edge| &edge.snaps))
            .fold(glam::DVec3::ZERO, |sum, s| sum + s.at.as_dvec3());
        let ends = edges
            .iter()
            .flat_map(|edge| [edge.polyline.first(), edge.polyline.last()])
            .flatten()
            .fold(glam::DVec3::ZERO, |sum, p| sum + p.as_dvec3());
        let mut bodies: Vec<u32> = mesh.bodies[piece.vertices.clone()].to_vec();
        bodies.sort_unstable();
        bodies.dedup();
        let name = key(&steps);
        exact_instances.push(json!({
            "name": name,
            "named": [faces.len(), edges.len(), piece.unnamed_edges.len()],
            "face_keys": keys(&face_keys),
            "edge_keys": keys(&edge_keys),
            "face_fingerprints": sized(&mut faces.iter().map(|face| &face.fingerprint)),
            "edge_sizes": edges.iter().map(|edge| edge.fingerprint.size).sum::<f64>(),
            "snaps": snap_points.to_array(),
            "ends": ends.to_array(),
            "bodies": bodies,
        }));
        let (area, normal, centroid) = surface(mesh, &mesh.mesh.indices[piece.indices.clone()]);
        let (length, edge_centroid) = lines(
            edges
                .iter()
                .map(|edge| &edge.polyline)
                .chain(&mesh.unnamed_edges[piece.unnamed_edges.clone()]),
        );
        meshed_instances.push(json!({
            "name": name,
            "area": area,
            "normal": normal.to_array(),
            "centroid": centroid.to_array(),
            "length": length,
            "edge_centroid": edge_centroid.to_array(),
        }));
    }
    let mut bodies = mesh.bodies.clone();
    bodies.sort_unstable();
    bodies.dedup();
    let exact = json!({
        "instances": exact_instances,
        "unnamed": mesh.unnamed,
        "bodies": bodies,
        "parts": mesh.parts.iter().map(|(part, number)| json!([key(part), number])).collect::<Vec<_>>(),
        "errors": mesh.errors.len(),
        "warnings": mesh.warnings.len(),
        "notes": mesh.notes.len(),
        "datum_frames": mesh.datum_frames.len(),
        "preview": mesh.preview.is_some(),
    });
    (exact, json!({ "instances": meshed_instances }))
}

/// Checks that every shading normal of `mesh` is a unit vector or zero and lies on the outer side
/// of each triangle of its vertex.
fn assert_normals_face_out(name: &str, mesh: &RichMesh) {
    assert_eq!(
        mesh.normals.len(),
        mesh.mesh.vertices.len(),
        "{name}: a normal per vertex"
    );
    for triangle in mesh.mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| mesh.mesh.vertices[i as usize]);
        let facet = (b - a).cross(c - a);
        let longest = (b - a).length().max((c - a).length()).max((c - b).length());
        // The mesh strays from its surface by the deflection, so a triangle lower than that may lean anywhere.
        #[allow(clippy::cast_possible_truncation)]
        let facet = (facet.length() > longest * VIEW_DEFLECTION as f32).then(|| facet.normalize());
        for &vertex in triangle {
            let normal = mesh.normals[vertex as usize];
            if normal == glam::Vec3::ZERO {
                continue;
            }
            assert!(
                (normal.length() - 1.0).abs() < 1e-5,
                "{name}: the normal of vertex {vertex} has length {}",
                normal.length()
            );
            assert!(
                facet.is_none_or(|facet| normal.dot(facet) > 0.0),
                "{name}: the normal of vertex {vertex} faces into a triangle of it"
            );
        }
    }
}

/// Checks that the pieces of `mesh` follow one another over all of its vertices, triangles
/// and edges, each triangle within its piece's vertices and each face within one piece.
fn assert_pieces_tile(name: &str, mesh: &RichMesh) {
    let mut at = [0; 5];
    for (index, piece) in mesh.pieces.iter().enumerate() {
        let ranges = [
            &piece.vertices,
            &piece.indices,
            &piece.edges,
            &piece.unnamed_edges,
            &piece.thread_lines,
        ];
        assert_eq!(
            ranges.map(|range| range.start),
            at,
            "{name}: piece {index} starts where the one before it ends"
        );
        assert!(
            ranges.iter().all(|range| range.start <= range.end),
            "{name}: piece {index} runs forward"
        );
        assert_eq!(
            piece.indices.len() % 3,
            0,
            "{name}: piece {index} holds whole triangles"
        );
        assert!(
            mesh.mesh.indices[piece.indices.clone()]
                .iter()
                .all(|node| piece.vertices.contains(&(*node as usize))),
            "{name}: the triangles of piece {index} use its own vertices"
        );
        at = ranges.map(|range| range.end);
    }
    assert_eq!(
        at,
        [
            mesh.mesh.vertices.len(),
            mesh.mesh.indices.len(),
            mesh.edges.len(),
            mesh.unnamed_edges.len(),
            mesh.thread_lines.len()
        ],
        "{name}: the pieces cover the whole mesh"
    );
    for face in &mesh.faces {
        assert!(
            mesh.pieces
                .iter()
                .any(|piece| piece.indices.contains(&face.start)
                    && face.start + face.count <= piece.indices.end),
            "{name}: every face lies within one piece"
        );
    }
}

/// Checks that the bytes the worker sends of `mesh` read back as the same mesh.
fn assert_sent_unchanged(name: &str, mesh: &RichMesh) {
    let sent = RichMesh::from_bytes(&mesh.to_bytes()).expect("a sent mesh reads back");
    assert_eq!(sent.mesh.vertices, mesh.mesh.vertices, "{name}");
    assert_eq!(sent.mesh.indices, mesh.mesh.indices, "{name}");
    assert_eq!(sent.bodies, mesh.bodies, "{name}");
    assert_eq!(sent.faces, mesh.faces, "{name}");
    assert_eq!(sent.edges, mesh.edges, "{name}");
    assert_eq!(sent.unnamed_edges, mesh.unnamed_edges, "{name}");
    assert_eq!(sent.thread_lines, mesh.thread_lines, "{name}");
    assert_eq!(sent.pieces, mesh.pieces, "{name}");
    assert_eq!(sent.notes, mesh.notes, "{name}");
}

fn record_of(file: &str, assemblies_only: bool) -> (Value, Value) {
    let view = open_baseline(file);
    let cache = ModelCache::new(modules::kinds());
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let (mut exact, mut meshed) = (Vec::new(), Vec::new());
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            let Some(shown) = cache.shown(&view, *data) else {
                continue;
            };
            let placing = !shown.model().occurrences.is_empty();
            if assemblies_only && !placing {
                continue;
            }
            let name = format!("{} {index}", document.name());
            let mesh = cache
                .attached::<MeshCache>()
                .mesh(&SharedModel(Arc::clone(shown.model()), true));
            assert_sent_unchanged(&name, &mesh);
            assert_pieces_tile(&name, &mesh);
            assert_normals_face_out(&name, &mesh);
            let (e, m) = if placing {
                record_of_placed(&mesh)
            } else {
                record_of_mesh(&mesh)
            };
            exact.push(json!({ "name": name, "mesh": e }));
            meshed.push(json!({ "name": name, "mesh": m }));
        }
    }
    (Value::Array(exact), Value::Array(meshed))
}

/// `value` with each fraction to 8 significant digits and anything below 1e-9 as 0.
fn rounded(value: Value) -> Value {
    match value {
        Value::Number(number) if number.is_f64() => {
            let x = number.as_f64().expect("a fraction is an f64");
            json!(if x.abs() < 1e-9 {
                0.0
            } else {
                format!("{x:.7e}")
                    .parse::<f64>()
                    .expect("a written number reads back")
            })
        }
        Value::Array(items) => Value::Array(items.into_iter().map(rounded).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, rounded(v))).collect())
        }
        other => other,
    }
}

/// `value` as JSON with each face, edge and instance on a line of its own.
fn written(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            for (index, (key, item)) in map.iter().enumerate() {
                out.push_str(&format!("{}: ", Value::from(key.as_str())));
                if matches!(key.as_str(), "faces" | "edges" | "instances") {
                    let lines: Vec<String> = item
                        .as_array()
                        .expect("faces, edges and instances are lists")
                        .iter()
                        .map(Value::to_string)
                        .collect();
                    out.push_str(&format!("[\n{}\n]", lines.join(",\n")));
                } else {
                    written(item, out);
                }
                out.push_str(if index + 1 < map.len() { ",\n" } else { "\n" });
            }
            out.push('}');
        }
        Value::Array(items) if items.iter().any(Value::is_object) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                written(item, out);
                out.push_str(if index + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Where `now` differs from `recorded` by more than a platform may.
fn differences(name: &str, recorded: &Value, mut now: Value) -> Vec<String> {
    allow_leaning(recorded, &mut now["meshed"]);
    let mut out = Vec::new();
    common::differences(name, &recorded["exact"], &now["exact"], EXACT, &mut out);
    common::differences(name, &recorded["meshed"], &now["meshed"], MESHED, &mut out);
    out
}

/// Gives each curved face of `meshed` its recorded normal where it leans by no more than [`LEAN`].
fn allow_leaning(recorded: &Value, meshed: &mut Value) {
    for (part, now) in meshed.as_array_mut().into_iter().flatten().enumerate() {
        let recorded = |kind: &str| &recorded[kind][part]["mesh"]["faces"];
        // An assembly has instances instead.
        let faces = now.pointer_mut("/mesh/faces");
        let faces = faces.and_then(Value::as_array_mut);
        for (index, face) in faces.into_iter().flatten().enumerate() {
            let was = &recorded("meshed")[index];
            let most = LEAN * was["area"].as_f64().unwrap_or(0.0);
            let near = (0..3).all(|axis| {
                let [was, now] = [was, &*face].map(|face| face["normal"][axis].as_f64());
                was.zip(now)
                    .is_some_and(|(was, now)| (was - now).abs() <= most)
            });
            if near && recorded("exact")[index]["planar"] == json!(false) {
                face["normal"] = was["normal"].clone();
            }
        }
    }
}

fn check(name: &str) {
    let (exact, meshed) = record_of(&format!("{name}.cadara"), ASSEMBLIES_ONLY.contains(&name));
    let now = json!({ "exact": exact, "meshed": meshed });
    let record = format!("{name}-mesh.json");
    if common::recording() {
        let mut text = String::new();
        written(&rounded(now.clone()), &mut text);
        std::fs::write(baseline_path(&record), text + "\n").expect("the record is writable");
        common::written(&record);
    }
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(baseline_path(&record))
            .expect("the record exists, CADARA_RECORD=1 writes it"),
    )
    .expect("the record is JSON");
    let out = differences(name, &recorded, now);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn a_face_that_leans_more_than_a_platform_makes_it_is_found() {
    let bytes = std::fs::read(baseline_path("thread-mesh.json")).expect("the record exists");
    let recorded: Value = serde_json::from_slice(&bytes).expect("the record is JSON");
    // Faces standing upright, whose normals have nothing along Z that would allow for more.
    let leaned = |planar: bool, by: f64| {
        let [exact, meshed] = ["exact", "meshed"].map(|kind| &recorded[kind][0]["mesh"]["faces"]);
        let index = (0..exact.as_array().map_or(0, Vec::len))
            .find(|i| exact[*i]["planar"] == json!(planar) && meshed[*i]["normal"][2] == json!(0.0))
            .expect("the screw has upright faces, flat and curved ones");
        let mut now = recorded.clone();
        let face = &mut now["meshed"][0]["mesh"]["faces"][index];
        let area = face["area"].as_f64().expect("a face has an area");
        let along = face["normal"][2].as_f64().expect("a face has a normal");
        face["normal"][2] = json!(along + by * area);
        differences("thread", &recorded, now).len()
    };
    assert_eq!(leaned(false, 4e-4), 0);
    assert_eq!(leaned(false, 1.1e-3), 1);
    assert_eq!(leaned(true, 1.1e-3), 1);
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
        fn every_baseline_mesh_is_recorded() {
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
