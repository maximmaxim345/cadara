//! A log saved piece by piece through a [`GrowingLog`] holds the JSON `Project::to_bytes` saves,
//! and saving again costs the entries it gained, not the whole log.

#[path = "common/minimal_test_module.rs"]
mod minimal_test_module;

use minimal_test_module::MinimalTestModule;
use module::{DataSection, Module};
use project::{
    format, ChangeBuilder, DataId, Denial, GrowingLog, ModuleRegistry, Project, ToBytesError,
    UserId,
};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use wasm_bindgen_test::wasm_bindgen_test;

/// The steps between the lengths a test goes over, far fewer than the 257 bytes it looks for.
const LENGTHS: usize = 20;

thread_local! {
    /// Notes serialized by this thread.
    static SERIALIZED: Cell<usize> = const { Cell::new(0) };
}

/// Text that counts how often it is serialized.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
struct Note(String);

impl Serialize for Note {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SERIALIZED.set(SERIALIZED.get() + 1);
        serializer.serialize_newtype_struct("Note", &self.0)
    }
}

impl DataSection for Note {
    type Args = Self;

    fn apply(&mut self, args: Self) {
        *self = args;
    }

    fn undo_history_name(_: &Self) -> String {
        "Note".into()
    }
}

#[derive(Clone, Debug, Default)]
struct NoteModule;

impl Module for NoteModule {
    type PersistentData = Note;
    type PersistentUserData = Note;
    type SessionData = Note;
    type SharedData = Note;

    fn name() -> String {
        "Note".into()
    }

    fn uuid() -> uuid::Uuid {
        uuid::uuid!("0c0b8a53-0d5b-4c7e-9f0c-6d3a4f1f0b2e")
    }

    fn version() -> u32 {
        3
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<NoteModule>();
    reg.register::<MinimalTestModule>();
    reg
}

fn document<M: Module>(project: &mut Project, reg: &ModuleRegistry, path: &str) -> DataId {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    let data = view
        .create_document::<M>(&mut cb, path.try_into().unwrap())
        .primary;
    project.apply_changes(cb, reg).unwrap();
    data
}

fn note(project: &mut Project, reg: &ModuleRegistry, data: DataId, text: &str) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&*project);
    view.open_data_by_id::<NoteModule>(data)
        .unwrap()
        .apply_persistent(Note(text.into()), &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

/// Text of `len` characters that hardly compresses.
fn noise(len: usize) -> String {
    let mut seed = 1_u64;
    std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        char::from(b' ' + u8::try_from((seed >> 40) % 90).unwrap())
    })
    .take(len)
    .collect()
}

/// Checks that `growing` saves `project` as [`Project::to_bytes`] does, and gives the file.
fn save(growing: &mut GrowingLog, project: &Project, reg: &ModuleRegistry) -> Vec<u8> {
    growing.take(project, reg).unwrap();
    let file = growing.file();
    let whole = project.to_bytes(reg).unwrap();
    assert_eq!(file[..8], whole[..8], "the same prefix");
    assert_eq!(
        String::from_utf8(format::decode(&file).unwrap()).unwrap(),
        String::from_utf8(format::decode(&whole).unwrap()).unwrap()
    );
    file
}

#[test]
#[wasm_bindgen_test]
fn a_log_saved_piece_by_piece_holds_what_a_whole_save_holds() {
    let reg = registry();
    let mut project = Project::new();
    let mut growing = GrowingLog::default();
    save(&mut growing, &project, &reg);
    let data = document::<NoteModule>(&mut project, &reg, "/a");
    save(&mut growing, &project, &reg);
    for round in 0..60_usize {
        for i in 0..round % 7 {
            note(
                &mut project,
                &reg,
                data,
                &format!("{round} \u{2264} \"{}\"", i * 977),
            );
        }
        if round % 11 == 5 {
            project.undo_in(data);
        }
        if round == 30 {
            // Longer than the window and the buffers of the compressor.
            note(&mut project, &reg, data, &noise(300_000));
        }
        if round == 40 {
            document::<MinimalTestModule>(&mut project, &reg, "/b");
        }
        let file = save(&mut growing, &project, &reg);
        assert_eq!(growing.file(), file, "nothing new saves the same file");
        let loaded = Project::from_bytes(&file, &reg).unwrap();
        assert_eq!(loaded.log_len(), project.log_len());
    }
}

#[test]
#[wasm_bindgen_test]
fn saving_again_serializes_only_the_new_entries() {
    let reg = registry();
    let mut project = Project::new();
    let data = document::<NoteModule>(&mut project, &reg, "/a");
    for i in 0..200 {
        note(&mut project, &reg, data, &i.to_string());
    }
    let mut growing = GrowingLog::default();
    growing.take(&project, &reg).unwrap();
    let before = growing.file().len();
    note(&mut project, &reg, data, "one more");
    SERIALIZED.set(0);
    growing.take(&project, &reg).unwrap();
    assert_eq!(SERIALIZED.get(), 1);
    assert!(growing.file().len() - before < 400);
}

#[test]
#[wasm_bindgen_test]
fn a_log_that_does_not_go_on_from_the_saved_one_is_saved_whole() {
    let reg = registry();
    let mut project = Project::new();
    let data = document::<NoteModule>(&mut project, &reg, "/a");
    let short = project.fork_replica(UserId::local());
    note(&mut project, &reg, data, "mine");
    note(&mut project, &reg, data, "mine too");
    let mut growing = GrowingLog::default();
    save(&mut growing, &project, &reg);
    save(&mut growing, &short, &reg);
    save(&mut growing, &project, &reg);
    let mut other = short;
    note(&mut other, &reg, data, "theirs");
    note(&mut other, &reg, data, "theirs too");
    note(&mut other, &reg, data, "theirs again");
    save(&mut growing, &other, &reg);
    save(&mut growing, &Project::new(), &reg);
}

/// The host refused two edits and later sent one of them back, behind an edit of its own. So the
/// log is as long as before and ends with the same entry.
#[test]
#[wasm_bindgen_test]
fn a_log_whose_middle_was_dropped_is_saved_whole() {
    let reg = registry();
    let mut host = Project::new();
    let data = document::<NoteModule>(&mut host, &reg, "/a");
    let edited = |text: &str| {
        let mut copy = host.fork_replica(UserId::new());
        note(&mut copy, &reg, data, text);
        copy
    };
    let (mut guest, window, other) = (edited("refused"), edited("sent back"), edited("other"));
    let shared = host.log_len();
    guest.merge_remote(&window, &reg).unwrap();
    let mut growing = GrowingLog::default();
    save(&mut growing, &guest, &reg);
    let (len, last) = (guest.log_len(), guest.log().last().unwrap().key());

    let refused = guest.log()[shared..].iter().map(|entry| entry.key());
    let refused = refused.map(|key| (key, Denial::ViewOnly)).collect();
    let work = guest.refused_work(&refused).unwrap();
    guest.drop_refused(&work).unwrap();
    for sent in [&other, &window] {
        host.merge_remote(sent, &reg).unwrap();
        guest.receive(&host.missing_in(&guest), &reg);
    }
    assert_eq!(guest.log_len(), len);
    assert_eq!(guest.log().last().unwrap().key(), last);
    save(&mut growing, &guest, &reg);
}

#[test]
#[wasm_bindgen_test]
fn an_entry_that_can_not_be_saved_leaves_what_was_taken() {
    let reg = registry();
    let mut project = Project::new();
    document::<NoteModule>(&mut project, &reg, "/a");
    let mut growing = GrowingLog::default();
    let file = save(&mut growing, &project, &reg);
    document::<MinimalTestModule>(&mut project, &reg, "/b");
    let mut lacking = ModuleRegistry::new();
    lacking.register::<NoteModule>();
    assert!(matches!(
        growing.take(&project, &lacking),
        Err(ToBytesError::UnknownModule(_))
    ));
    assert_eq!(growing.file(), file);
    save(&mut growing, &project, &reg);
}

/// The compressor closes a block by itself after some 58,000 bytes of such a note and keeps the
/// last bytes of a piece ending right after that.
#[test]
#[wasm_bindgen_test]
fn a_piece_that_ends_where_the_compressor_closes_a_block_is_saved_whole() {
    let reg = registry();
    let mut start = Project::new();
    let data = document::<NoteModule>(&mut start, &reg, "/a");
    for len in (56_800..=57_800).step_by(LENGTHS) {
        let mut project = start.fork_replica(UserId::local());
        let mut growing = GrowingLog::default();
        save(&mut growing, &project, &reg);
        note(&mut project, &reg, data, &noise(len));
        save(&mut growing, &project, &reg);
        save(&mut GrowingLog::default(), &project, &reg);
        note(&mut project, &reg, data, "after");
        save(&mut growing, &project, &reg);
    }
}

#[cfg(debug_assertions)]
#[test]
#[wasm_bindgen_test]
fn a_damaged_piece_is_replaced_by_the_whole_log() {
    let reg = registry();
    let mut project = Project::new();
    let data = document::<NoteModule>(&mut project, &reg, "/a");
    let mut growing = GrowingLog::default();
    // As the first piece, as a later one and twice in a row.
    for spoiled in [true, false, false, true, true, false] {
        note(&mut project, &reg, data, &noise(3_000));
        if spoiled {
            growing.spoil();
        }
        let file = save(&mut growing, &project, &reg);
        if spoiled {
            assert_eq!(file, project.to_bytes(&reg).unwrap());
        }
        save(&mut growing, &project, &reg);
    }
}
