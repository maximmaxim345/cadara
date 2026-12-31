//! What a project refuses of another peer because of its size, on receipt and from the entry
//! alone, while its own edits, its file and copies of it keep such an entry
//! (`docs/specs/sync.md` section 7).

use module::{CheckError, DataSection, Module};
use project::{
    Change, ChangeBuilder, DataId, DocumentId, Follower, Invalid, LoadReport, LogEntry, LogKey,
    LogPayload, ModuleRegistry, Project, SessionId, UserId, MAX_TEXT,
};
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use wasm_bindgen_test::wasm_bindgen_test;

const TOO_MANY: CheckError = CheckError("No build writes more than ten.");

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Notes(Vec<Note>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Note {
    text: String,
    size: f32,
    count: u32,
}

impl Hash for Note {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (&self.text, self.size.to_bits(), self.count).hash(state);
    }
}

fn note(text: &str) -> Note {
    Note {
        text: text.into(),
        size: 1.0,
        count: 1,
    }
}

impl DataSection for Notes {
    type Args = Note;

    fn apply(&mut self, note: Note) {
        self.0.push(note);
    }

    fn check(note: &Note) -> Result<(), CheckError> {
        if note.count > 10 {
            Err(TOO_MANY)
        } else {
            Ok(())
        }
    }

    fn undo_history_name(_: &Note) -> String {
        "Note".into()
    }
}

/// [`Notes`] at version `V`.
#[derive(Debug, Clone, Default)]
struct NotesModule<const V: u32>;

impl<const V: u32> Module for NotesModule<V> {
    type PersistentData = Notes;
    type PersistentUserData = Notes;
    type SessionData = Notes;
    type SharedData = Notes;

    fn name() -> String {
        "Notes".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("0f8f7c0e-7a43-4c1b-9b5e-5f5a3f0f6a11")
    }

    fn version() -> u32 {
        V
    }
}

fn registry<const V: u32>() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<NotesModule<V>>();
    reg
}

/// A project holding notes, and another peer's copy of it.
fn two_peers(reg: &ModuleRegistry) -> (Project, Project, DataId) {
    let mut project = Project::new();
    project.set_user(UserId::new(), None);
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.create_data::<NotesModule<1>>(&mut cb);
    project.apply_changes(cb, reg).unwrap();
    let peer = project.fork_replica(UserId::new());
    (project, peer, data)
}

fn write(project: &mut Project, reg: &ModuleRegistry, data: DataId, note: Note) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let open = view.open_data_by_id::<NotesModule<1>>(data).unwrap();
    open.apply_persistent(note, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

fn texts(project: &Project, reg: &ModuleRegistry, data: DataId) -> usize {
    let view = project.create_view(reg).unwrap();
    let open = view.open_data_by_id::<NotesModule<1>>(data).unwrap();
    open.persistent.0.len()
}

/// Notes past each bound with what refuses them.
fn past() -> Vec<(Note, Invalid)> {
    let long = "x".repeat(MAX_TEXT + 1);
    let sized = |size| Note { size, ..note("") };
    let many = Note {
        count: 11,
        ..note("")
    };
    vec![
        (note(&long), Invalid::TextTooLong),
        (sized(f32::INFINITY), Invalid::NumberNotFinite),
        (sized(f32::NAN), Invalid::NumberNotFinite),
        (many, Invalid::Args(TOO_MANY)),
    ]
}

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_past_a_bound_is_refused_and_what_builds_on_it_waits() {
    let reg = registry::<1>();
    for (past, why) in past() {
        let (mut project, mut peer, data) = two_peers(&reg);
        write(&mut peer, &reg, data, past);
        let refused = peer.log().last().unwrap().clone();
        assert_eq!(refused.past_bounds(&reg), Some(why));
        write(&mut peer, &reg, data, note("after"));
        let sent = peer.missing_in(&project);
        for one in sent.iter().rev() {
            project.receive(std::slice::from_ref(one), &reg);
        }
        assert_eq!(project.refused(), [refused.key()], "{why:?}");
        assert_eq!(project.waiting().count(), 1);
        assert_eq!(texts(&project, &reg, data), 0);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn an_entry_at_the_bounds_is_taken() {
    let reg = registry::<1>();
    let (mut project, mut peer, data) = two_peers(&reg);
    let at = Note {
        size: f32::MAX,
        count: 10,
        ..note(&"x".repeat(MAX_TEXT))
    };
    write(&mut peer, &reg, data, at);
    project.receive(&peer.missing_in(&project), &reg);
    assert_eq!(project.refused(), []);
    assert_eq!(texts(&project, &reg, data), 1);
}

/// Every text counts, also those no module holds.
#[wasm_bindgen_test(unsupported = test)]
fn an_entry_written_past_the_year_9999_is_refused() {
    let end = 253_402_300_799_999;
    for (time, taken) in [(end, true), (end + 1, false), (u64::MAX, false)] {
        let mut project = Project::new();
        let (lamport, session) = (0, SessionId::new());
        let start = LogPayload::NewSession {
            user: UserId::new(),
            branch: project::BranchId::main(),
            root: None,
            name: None,
        };
        let key = LogKey { lamport, session };
        let entry = LogEntry::new(key, time, None, Some(vec![]), start);
        let delivery = project.receive(&[entry], &registry::<1>());
        assert_eq!(delivery.refused, usize::from(!taken), "{time}");
        assert_eq!(project.log_len(), usize::from(taken), "{time}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_name_too_long_is_refused_wherever_it_stands() {
    let reg = registry::<1>();
    let long = "x".repeat(MAX_TEXT + 1);
    let key = LogKey {
        lamport: 0,
        session: SessionId::from_uuid(uuid::Uuid::from_u128(7)),
    };
    let document: DocumentId =
        serde_json::from_value(serde_json::json!(uuid::Uuid::nil())).unwrap();
    let payloads = [
        LogPayload::NewSession {
            user: UserId::new(),
            branch: project::BranchId::main(),
            root: None,
            name: Some(long.clone()),
        },
        LogPayload::Changes(vec![Change::RenameDocument {
            id: document,
            new_name: long.clone(),
        }]),
        LogPayload::Changes(vec![Change::CreateFolder(
            format!("/{long}").as_str().try_into().unwrap(),
        )]),
    ];
    for payload in payloads {
        let entry = LogEntry::new(key, 0, None, Some(vec![]), payload);
        assert_eq!(entry.invalid(), None);
        assert_eq!(entry.past_bounds(&reg), Some(Invalid::TextTooLong));
        let mut project = Project::new();
        assert_eq!(project.receive(&[entry], &reg).refused, 1);
    }
}

/// A text that looks like folded names passes as such only where names stand.
#[wasm_bindgen_test(unsupported = test)]
fn a_text_is_not_longer_for_looking_like_names() {
    let reg = registry::<1>();
    let names = |first: &str| "[{\"parents\":".repeat(30) + first + &"}]".repeat(30);
    let long = " ".repeat(MAX_TEXT);
    let key = LogKey {
        lamport: 1,
        session: SessionId::new(),
    };
    let past = |payload| LogEntry::new(key, 0, None, Some(vec![]), payload).past_bounds(&reg);
    for text in [long.clone(), names(&format!("[{long}]")), names("[]")] {
        let marked = project::deep::mark(&text);
        let too_long = (marked.len() > MAX_TEXT).then_some(Invalid::TextTooLong);
        let name = LogPayload::Changes(vec![Change::RenameDocument {
            id: DocumentId::from_uuid(uuid::Uuid::new_v4()),
            new_name: marked.clone(),
        }]);
        assert_eq!(past(name), too_long);
        let target = serde_json::json!({ "parents": marked });
        let choice = LogPayload::Changes(vec![Change::Resolve {
            kind: "field".into(),
            id: None,
            target: Some(target),
            settles: vec![],
            args: None,
        }]);
        let no_names = (text == long).then_some(Invalid::TextTooLong);
        assert_eq!(past(choice), no_names);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn own_edits_and_copies_of_the_file_keep_an_entry_past_the_bounds() {
    let reg = registry::<1>();
    let long = note(&"x".repeat(MAX_TEXT + 1));
    let (mut project, _, data) = two_peers(&reg);
    let mut before = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    write(&mut project, &reg, data, long);
    let key = project.log().last().unwrap().key();

    let opened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(texts(&opened, &reg, data), 1);
    assert!(opened
        .load_reports()
        .contains(&LoadReport::Invalid(key, Invalid::TextTooLong)));

    before.merge_remote(&project, &reg).unwrap();
    assert_eq!(texts(&before, &reg, data), 1, "a second copy of the file");
    assert_eq!(before.refused(), []);
}

/// The copy that replays what others wrote takes the own edits before that.
#[wasm_bindgen_test(unsupported = test)]
fn a_follower_takes_own_edits_past_the_bounds() {
    let reg = registry::<1>();
    let (mut project, mut peer, data) = two_peers(&reg);
    project.defer_arrivals(true);
    let mut follower = Follower::new(&project);
    write(&mut project, &reg, data, note(&"x".repeat(MAX_TEXT + 1)));
    write(&mut peer, &reg, data, note("theirs"));
    project.receive(&peer.missing_in(&project), &reg);
    let news = follower.news(&project);
    let caught_up = follower.catch_up(&news, &reg).unwrap();
    project.take_caught_up(caught_up, &reg).unwrap();
    assert_eq!(project.refused(), []);
    assert_eq!(texts(&project, &reg, data), 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_build_with_other_bounds_judges_a_refused_entry_again() {
    let reg = registry::<1>();
    let (mut project, mut peer, data) = two_peers(&reg);
    let (past, _) = past().pop().unwrap();
    write(&mut peer, &reg, data, past);
    project.receive(&peer.missing_in(&project), &reg);
    let refused = project.refused().to_vec();
    assert_eq!(refused.len(), 1);
    let waiting = project.waiting_to_bytes(&reg).unwrap().unwrap();
    let file = project.to_bytes(&reg).unwrap();

    let restarted = |reg: &ModuleRegistry| {
        let mut again = Project::from_bytes(&file, reg).unwrap();
        again.read_waiting(&waiting, reg).unwrap();
        again
    };
    assert_eq!(restarted(&reg).refused(), refused, "the same build");
    let later = registry::<2>();
    let again = restarted(&later);
    assert_eq!(again.refused(), []);
    let sent = peer.missing_in(&again);
    let sent: Vec<LogKey> = sent.iter().map(LogEntry::key).collect();
    assert_eq!(sent, refused, "the peer sends it again");
}
