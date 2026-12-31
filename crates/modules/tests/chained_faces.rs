//! Parts whose steps are each built on a face the step before made, so the names of their faces
//! nest one level deeper with every step.

#[path = "common/peers.rs"]
mod peers;

use modeling_module::body::BodyId;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData, SetBodyMaterial};
use modeling_module::persistent_user_data::UserChange;
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use peers::{create, plain_rectangle, Peer, EXTRUDE, SKETCH};
use project::deep::{MAX_NESTED, MAX_READ};
use project::{
    ApplyError, BranchId, ChangeBuilder, GrowingLog, LogEntry, ModuleId, ModuleRegistry, Project,
    ViewChanges, WriteRefusal,
};
use storage::recovery::{self, OpenDraft};
use uuid::Uuid;

const HEIGHT: f64 = 1.0;

fn step(nth: usize) -> Uuid {
    Uuid::from_u128(1000 + nth as u128)
}

fn extrude(faces: Vec<TopoRef>) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: SKETCH,
        extent: ExtrudeExtent::Blind { depth: HEIGHT },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces,
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// The top face of the model, picked as the app does.
fn top(part: &PersistentData) -> TopoRef {
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (face, fingerprint) = (built.shape.faces())
        .map(|face| Shape::from_face(&face))
        .map(|face| (NameRegistry::fingerprint(&face), face))
        .max_by(|(a, _), (b, _)| a.centroid[2].total_cmp(&b.centroid[2]))
        .map(|(fingerprint, face)| (face, fingerprint))
        .expect("the part has faces");
    TopoRef {
        name: built.names.name_of(&face).expect("it has a name").clone(),
        selector: RefSelector::Single,
        fingerprint,
        adjacency: vec![],
    }
}

/// The end face of the Extrude `nth`, made of `face`.
fn end_of(nth: usize, mut face: TopoRef) -> TopoRef {
    face.name = TopoName {
        step: step(nth),
        kind: SubshapeKind::Face,
        tag: NameTag::FaceExtrudeCap { side: CapSide::End },
        parents: vec![face.name],
    };
    face.fingerprint.centroid[2] += HEIGHT;
    face
}

/// The end face of the last of `count` Extrudes, as [`chain`] picks it for the next one.
fn end_of_chain(count: usize) -> TopoRef {
    let first = top(&chain(0).data(&modules::registry()));
    (0..count).fold(first, |face, nth| end_of(nth, face))
}

/// A box with `count` Extrudes, each on the end face of the one before.
fn chain(count: usize) -> Peer {
    let reg = modules::registry();
    let mut project = Project::new();
    project.set_user(peers::user(1), Some("Alex".into()));
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Tower".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();
    let mut alex = Peer::open(project, part);
    alex.commit(&reg, create(SKETCH, "Sketch 1", plain_rectangle()));
    alex.commit(&reg, create(EXTRUDE, "Extrude 1", extrude(vec![])));
    let mut face = top(&alex.data(&reg));
    for nth in 0..count {
        let name = format!("Extrude {}", nth + 2);
        alex.commit(&reg, create(step(nth), &name, extrude(vec![face.clone()])));
        face = end_of(nth, face);
        if nth < 3 {
            assert_eq!(top(&alex.data(&reg)).name, face.name);
        }
    }
    alex
}

/// The tower of `count` Extrudes, of which the part takes only the changes and builds nothing.
fn tower(count: usize) -> (ModuleRegistry, Peer) {
    (modules::registry(), chain(count))
}

/// The JSON a file of `project` holds.
fn json_of(bytes: &[u8]) -> String {
    String::from_utf8(project::format::decode(bytes).unwrap()).unwrap()
}

/// An entry of the tower as somebody else could write it, with its names `levels` deep.
fn hostile(levels: usize, reg: &ModuleRegistry) -> Vec<u8> {
    let (_, alex) = tower(1);
    let json = json_of(&alex.project.to_bytes(reg).unwrap());
    let parents = "\"parents\":[";
    let at = json.rfind(parents).unwrap() + parents.len();
    let end = at + json[at..].find(']').unwrap();
    let name = json[json[..at].rfind("{\"step\"").unwrap()..at].to_string();
    let deep = name.repeat(levels) + &"]}".repeat(levels);
    project::format::encode((json[..at].to_string() + &deep + &json[end..]).as_bytes())
}

#[test]
fn a_part_built_on_its_own_faces_opens_again() {
    for count in [54, 55, 300, 1000] {
        let (reg, alex) = tower(count);
        let bytes = alex.project.to_bytes(&reg).unwrap();
        // The form of the file is the one from before, whatever the depth.
        let json = json_of(&bytes);
        assert!(!json.contains("\\u0001"), "{count}");
        assert!(json.contains(&"]}".repeat(count)), "{count}");
        let mut growing = GrowingLog::default();
        growing.take(&alex.project, &reg).unwrap();
        assert_eq!(json_of(&growing.file()), json);
        let opened = Peer::open(Project::from_bytes(&bytes, &reg).unwrap(), alex.part);
        assert!(opened.project.load_reports().is_empty(), "{count}");
        assert!(opened.data(&reg) == alex.data(&reg), "{count}");
        assert_eq!(json_of(&opened.project.to_bytes(&reg).unwrap()), json);
    }
}

#[test]
fn a_part_built_on_its_own_faces_builds_after_it_was_opened() {
    let (reg, alex) = tower(55);
    let bytes = alex.project.to_bytes(&reg).unwrap();
    let opened = Peer::open(Project::from_bytes(&bytes, &reg).unwrap(), alex.part);
    let built = opened.data(&reg).build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(top(&opened.data(&reg)).name, end_of_chain(55).name);
}

#[test]
fn a_worker_reads_a_part_built_on_its_own_faces() {
    let (reg, alex) = tower(1000);
    let view = alex.project.create_view(&reg).unwrap();
    let bytes = view.changes_since(None).to_bytes();
    let there = ViewChanges::from_bytes(&bytes, &reg)
        .unwrap()
        .apply(None, &reg);
    let data = there.open_data_by_id::<ModelingModule>(alex.part).unwrap();
    assert!(*data.persistent == alex.data(&reg));
}

#[test]
fn a_draft_on_a_deep_face_comes_back() {
    let (reg, alex) = tower(1);
    let document = alex
        .project
        .create_view(&reg)
        .unwrap()
        .documents()
        .next()
        .unwrap()
        .id;
    let face = end_of_chain(1000);
    let draft = OpenDraft {
        branch: BranchId::main(),
        document,
        data: alex.part,
        module: ModuleId::from_module::<ModelingModule>(),
        draft: storage::sorted_json::to_string(&face).unwrap(),
    };
    let bytes = recovery::encode(std::slice::from_ref(&draft), &reg).unwrap();
    assert!(!json_of(&bytes).contains("\\u0001"));
    let read = recovery::decode(&bytes, &reg).unwrap();
    // A window knows its drafts by their text.
    assert_eq!(OpenDraft::from(&read[0]), draft);
    assert!(serde_json::from_value::<TopoRef>(read[0].draft.clone()).unwrap() == face);
}

#[test]
fn a_peer_takes_the_steps_of_a_deep_part() {
    let (reg, alex) = tower(300);
    let mut sam = alex.fork(2);
    sam.project = Project::from_bytes(&sam.project.to_bytes(&reg).unwrap(), &reg).unwrap();
    let mut entries = b"[".to_vec();
    entries.append(&mut alex.project.log().last().unwrap().to_json().unwrap());
    entries.push(b']');
    let read = LogEntry::read_all(&entries, &reg).unwrap();
    assert_eq!(read[0].past_bounds(&reg), None);
    assert_eq!(sam.project.receive(&read, &reg).duplicates, 1);
}

#[test]
fn an_edit_that_might_not_open_again_is_refused() {
    let (reg, mut alex) = tower(1);
    let mut part = |levels: usize| {
        let view = alex.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(alex.part).unwrap();
        let args = create(
            Uuid::from_u128(7),
            "Extrude",
            extrude(vec![end_of_chain(levels)]),
        );
        data.apply_persistent(args, &mut cb);
        let before = alex.project.log().len();
        let applied = alex.project.apply_changes_in(cb, alex.part, &reg);
        (applied, alex.project.log().len() - before)
    };
    let (refused, written) = part(MAX_NESTED + 1);
    assert_eq!(written, 0);
    assert!(matches!(
        refused,
        Err(ApplyError::Refused(WriteRefusal::NestedTooDeep))
    ));
    let (applied, written) = part(MAX_NESTED);
    assert!(applied.is_ok() && written > 0);
    let bytes = alex.project.to_bytes(&reg).unwrap();
    assert!(Project::from_bytes(&bytes, &reg).is_ok());
}

/// A Section on the last face an edit may still build on: that edit's own end face lies past the
/// limit, and an entry naming it would end every live session of the project.
#[test]
fn a_section_nobody_else_would_take_is_refused() {
    let (reg, mut alex) = tower(1);
    let mut section = |levels: usize| {
        let view = alex.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(alex.part).unwrap();
        let section = SectionView {
            id: Uuid::from_u128(8),
            name: "Section 1".into(),
            plane: SectionPlane::Face(end_of_chain(levels).name),
            offset: 0.0,
            eye: [0.0; 3],
            flip: false,
            shown: true,
        };
        data.apply_persistent_user(UserChange::Section(SectionChange::Set(section)), &mut cb);
        let before = alex.project.log().len();
        let applied = alex.project.apply_user_state(cb, &reg);
        (applied, alex.project.log().len() - before)
    };
    let (refused, written) = section(MAX_NESTED + 1);
    assert_eq!(written, 0);
    assert!(matches!(
        refused,
        Err(ApplyError::Refused(WriteRefusal::NestedTooDeep))
    ));
    let (applied, written) = section(MAX_NESTED);
    assert!(applied.is_ok() && written > 0);
    alex.commit(
        &reg,
        create(step(1), "Extrude 3", extrude(vec![end_of_chain(1)])),
    );
    for entry in alex.project.log() {
        assert_eq!(entry.past_bounds(&reg), None, "everything can be shared");
    }
}

#[test]
fn an_entry_of_somebody_else_is_refused_past_the_limit() {
    let reg = modules::registry();
    for (levels, refused) in [(MAX_NESTED - 10, 0), (MAX_NESTED + 100, 1)] {
        let theirs = Project::from_bytes(&hostile(levels, &reg), &reg).unwrap();
        let mut here = Project::new();
        let delivery = here.receive(theirs.log(), &reg);
        assert_eq!(delivery.refused, refused, "{levels}");
        assert_eq!(delivery.exposed, theirs.log().len() - refused, "{levels}");
    }
}

#[test]
fn a_file_nested_without_end_says_so_and_ends_nothing() {
    let reg = modules::registry();
    let refused = |bytes: &[u8]| Project::from_bytes(bytes, &reg).unwrap_err().to_string();
    let said = "This project can't be opened, since its data is nested too deeply.";
    for levels in [MAX_READ + 1, 1_000_000] {
        assert_eq!(refused(&hostile(levels, &reg)), said, "{levels}");
    }
    for nested in ["[", "{\"a\":", "{\"parents\":["] {
        let json = format!("{{\"modules\":{{}},\"uuid\":{}", nested.repeat(1_000_000));
        assert_eq!(
            refused(&project::format::encode(json.as_bytes())),
            said,
            "{nested}"
        );
    }
}

/// A choice of a merge stays made when a build from before names were folded wrote it, which
/// ordered the keys of the names in its target by the alphabet.
#[test]
fn a_choice_on_a_deep_body_stays_made() {
    let (reg, mut alex) = tower(1);
    let body = BodyId {
        step: step(29),
        seed: Some(end_of_chain(30).name),
        index: 0,
    };
    let material = |n| {
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: body.clone(),
            material: Some(Uuid::from_u128(n)),
        })
    };
    let mut sam = alex.fork(2);
    alex.commit(&reg, material(1));
    sam.commit(&reg, material(2));
    alex.receive(&sam, &reg);
    let items = alex.items(&reg);
    let [item] = &items[..] else {
        panic!("{items:?}");
    };
    let value = item.alternatives[0].1.clone();
    alex.project.choose(&reg, item, &value).unwrap();
    assert_eq!(alex.items(&reg), []);

    let json = json_of(&alex.project.to_bytes(&reg).unwrap());
    let at = json.find("\"target\":").unwrap() + "\"target\":".len();
    let end = json.find(",\"settles\":").unwrap();
    let target: serde_json::Value = serde_json::from_str(&json[at..end]).unwrap();
    let before = format!("{}{target}{}", &json[..at], &json[end..]);
    assert_ne!(json, before);
    for json in [&json, &before] {
        let bytes = project::format::encode(json.as_bytes());
        let opened = Peer::open(Project::from_bytes(&bytes, &reg).unwrap(), alex.part);
        assert_eq!(opened.items(&reg), []);
        assert_eq!(json_of(&opened.project.to_bytes(&reg).unwrap()), *json);
    }
}
