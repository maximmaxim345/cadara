//! Names of faces made from each other hundreds of times open again, natively and on the web.

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::topo::name::{
    CapSide, Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::ModelingModule;
use project::deep::{self, MAX_NESTED, MAX_READ, PLAIN};
use project::{ChangeBuilder, Project, ViewChanges};
use std::hash::{DefaultHasher, Hash, Hasher};
use uuid::Uuid;
use wasm_bindgen_test::wasm_bindgen_test;

/// The end face of `levels` Extrudes on a first face, each made from the one before.
fn tower(levels: usize) -> TopoName {
    let name = |step: usize, parents| TopoName {
        step: Uuid::from_u128(step as u128),
        kind: SubshapeKind::Face,
        tag: NameTag::FaceExtrudeCap { side: CapSide::End },
        parents,
    };
    (1..=levels).fold(name(0, vec![]), |below, step| name(step, vec![below]))
}

/// The JSON of [`tower`] as a file holds it.
fn nested(levels: usize) -> Vec<u8> {
    deep::to_vec(&tower(levels)).unwrap()
}

/// Everything a build and a draft do with a name, at the depth of the deepest name that is read,
/// on the stack of this thread, which a browser can't grow.
fn use_it(name: &TopoName) {
    let copy = name.clone();
    assert!(copy == *name && copy.cmp(name).is_eq());
    let hash = |name: &TopoName| {
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        hasher.finish()
    };
    assert_eq!(hash(&copy), hash(name));
    let json = serde_json::to_vec(name).unwrap();
    assert!(serde_json::from_slice::<TopoName>(&json).unwrap() == *name);
    let value = serde_json::to_value(name).unwrap();
    assert!(serde_json::from_value::<TopoName>(value).unwrap() == *name);
    assert!(name.untwined() == *name);
    assert!(name.unnumbered() == *name && name.without_order() == *name);
    assert!(name.first_copy() == *name && name.unsplit() == *name);
    assert!(name.with_holes(&|_, center| center) == *name);
    assert!(name.untwins_to(&copy) && name.alike_but_pieces(&copy));
    assert!(!name.holds_twin() && name.hole().is_none() && name.holes().is_empty());
    assert!(name.copies().is_empty() && name.heap_size() > 0);
    assert!(!name.holds_order_index() && !name.numbered_by_split());
}

#[wasm_bindgen_test(unsupported = test)]
fn the_deepest_name_that_is_read_needs_no_more_stack() {
    use_it(&tower(MAX_READ));
}

#[wasm_bindgen_test(unsupported = test)]
fn deep_names_match_by_all_they_were_made_from() {
    let edge = |parents| TopoName {
        step: Uuid::from_u128(7),
        kind: SubshapeKind::Edge,
        tag: NameTag::EdgeBetween { index: 0 },
        parents,
    };
    // All three are alike down to the first face.
    let on = |first: u128| {
        let mut names = tower(MAX_READ - 1);
        let mut name = &mut names;
        while !name.parents.is_empty() {
            name = &mut name.parents[0];
        }
        name.step = Uuid::from_u128(first);
        names
    };
    let (a, b, c) = (on(1 << 64), on(2 << 64), on(3 << 64));
    let found = edge(vec![a.clone().twin(1), b.clone()]);
    assert!(found.untwins_to(&edge(vec![b.clone(), a.clone()])));
    assert!(!found.untwins_to(&edge(vec![b.clone(), b.clone()])));
    assert!(!found.untwins_to(&edge(vec![c.clone(), a.clone()])));
    assert!(found.alike_but_order(&edge(vec![b.clone().twin(3), a.clone()])));
    assert!(!found.alike_but_order(&edge(vec![a, c])));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_deep_name_reads_from_the_nested_json_of_a_file() {
    for levels in [1, PLAIN - 1, PLAIN, PLAIN + 1, 300, MAX_READ] {
        let json = nested(levels);
        let text = std::str::from_utf8(&json).unwrap();
        assert!(!text.contains("\\u0001"), "{levels}");
        let folded = deep::fold(&json).unwrap();
        assert!(serde_json::from_slice::<TopoName>(&folded).unwrap() == tower(levels));
        // What was in memory and what is read again are the same bytes, so a window knows its own.
        assert_eq!(
            folded,
            serde_json::to_vec(&tower(levels)).unwrap(),
            "{levels}"
        );
        assert_eq!(deep::unfold(folded.into_owned()), json, "{levels}");
    }
    // One level more, as another program could write it. It has the levels of the two in it.
    let half = nested(MAX_READ / 2 + 1);
    let inner = std::str::from_utf8(&half).unwrap();
    let deeper = inner.replacen("\"parents\":[]", &format!("\"parents\":[{inner}]"), 1);
    assert_eq!(deep::fold(deeper.as_bytes()), Err(deep::TooDeep));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_text_that_only_looks_folded_stays_a_text() {
    let deep_enough = "[{\"parents\":".repeat(30) + "[]" + &"}]".repeat(30);
    for names in [
        "",
        "]",
        "[]",
        "[{}]",
        &"[".repeat(500),
        &(deep_enough.clone() + "]"),
    ] {
        let json = serde_json::to_vec(&serde_json::json!({"parents": deep::mark(names)})).unwrap();
        assert_eq!(deep::unfold(json.clone()), json, "{names}");
        assert!(serde_json::from_slice::<TopoName>(&json).is_err());
    }
    // In a text of the user the quotes are escaped.
    let noted =
        serde_json::json!({"note": format!("\"parents\":\"{}\"", deep::mark(&deep_enough))});
    let json = serde_json::to_vec(&noted).unwrap();
    assert_eq!(deep::unfold(json.clone()), json);
}

#[wasm_bindgen_test(unsupported = test)]
fn damaged_folded_names_are_refused() {
    let json = String::from_utf8(serde_json::to_vec(&tower(40)).unwrap()).unwrap();
    assert!(serde_json::from_str::<TopoName>(&json).is_ok());
    for (from, to) in [
        ("[]", "[}"),
        ("[]", ""),
        ("\\\"kind\\\":\\\"Face\\\",", ""),
        (",\\\"parents\\\":[]", ""),
        ("\\\"Face\\\"", "\\\"Fa"),
    ] {
        assert!(json.contains(from), "{from}");
        assert!(
            serde_json::from_str::<TopoName>(&json.replacen(from, to, 1)).is_err(),
            "{from}"
        );
    }
}

/// An Extrude on the end face of `levels` others.
fn step(levels: usize) -> ModelingTransaction {
    let face = TopoRef {
        name: tower(levels),
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    ModelingTransaction::Create(Create {
        id: Uuid::from_u128(levels as u128),
        before: None,
        name: format!("Extrude {levels}"),
        operation: ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            faces: vec![face],
            ..Extrude::default()
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    })
}

#[wasm_bindgen_test(unsupported = test)]
fn a_project_of_deep_steps_opens_again() {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Tower".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    for levels in [1, 55, 300, MAX_NESTED] {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        data.apply_persistent(step(levels), &mut cb);
        project.apply_changes(cb, &reg).unwrap();
    }
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    assert_eq!(data.persistent.steps().len(), 4);

    let opened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    let read = opened.create_view(&reg).unwrap();
    let there = read.open_data_by_id::<ModelingModule>(part).unwrap();
    assert!(*there.persistent == *data.persistent);

    // What a web worker gets.
    let bytes = view.changes_since(None).to_bytes();
    let sent = ViewChanges::from_bytes(&bytes, &reg).unwrap();
    let sent = sent.apply(None, &reg);
    let there = sent.open_data_by_id::<ModelingModule>(part).unwrap();
    assert!(*there.persistent == *data.persistent);

    // There is no such face, which a build finds out by looking for it under all its names.
    assert_eq!(there.persistent.build().errors.len(), 4);
}
