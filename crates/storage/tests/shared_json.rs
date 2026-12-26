//! Windows that know different versions of one JSON file keep the changes of each other.
#![cfg(not(target_arch = "wasm32"))]

use serde_json::{json, Value};
use std::path::PathBuf;
use storage::shared_json::{change, look, DatedList, Fields};

const LISTS: &[DatedList] = &[DatedList {
    field: "recent",
    id: &["path", "data"],
    time: "opened",
}];

fn fields(value: &Value) -> Fields {
    value.as_object().unwrap().clone()
}

/// A folder with one file.
struct Shared {
    file: PathBuf,
}

impl Shared {
    fn new(stored: &Value) -> Self {
        let dir = std::env::temp_dir().join(format!("cadara-shared-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        std::fs::write(&file, stored.to_string()).unwrap();
        Self { file }
    }

    /// Changes the file in a window that last read it as `before`.
    fn change(&self, before: &Value, after: &Value) {
        change(&self.file, fields(before), fields(after), LISTS).unwrap();
    }

    fn stored(&self) -> Value {
        serde_json::from_slice(&std::fs::read(&self.file).unwrap()).unwrap()
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.file.parent().unwrap());
    }
}

#[test]
fn a_window_writes_only_what_it_changed_itself() {
    let read =
        json!({ "touch": false, "sides": null, "folders": { "Work": { "icon": 1, "text": "" } } });
    let shared = Shared::new(&read);

    shared.change(
        &read,
        &json!({ "touch": false, "sides": 5, "folders": { "Work": { "icon": 2, "text": "" } } }),
    );
    shared.change(
        &read,
        &json!({ "touch": true, "sides": null, "folders": { "Work": { "icon": 1, "text": "Clients" }, "Toys": {} } }),
    );

    assert_eq!(
        shared.stored(),
        json!({ "touch": true, "sides": 5, "folders": { "Work": { "icon": 2, "text": "Clients" }, "Toys": {} } })
    );
}

#[test]
fn a_window_that_removes_one_value_leaves_the_others_and_unknown_ones() {
    let read = json!({ "folders": { "Work": {}, "Toys": {} } });
    let shared =
        Shared::new(&json!({ "folders": { "Work": {}, "Toys": {}, "New": {} }, "newer": [1] }));

    shared.change(&read, &json!({ "folders": { "Toys": {} } }));

    assert_eq!(
        shared.stored(),
        json!({ "folders": { "Toys": {}, "New": {} }, "newer": [1] })
    );
}

#[test]
fn the_later_time_of_an_entry_wins_whichever_window_writes_last() {
    let read = json!({ "recent": [{ "path": "A", "opened": 1 }] });
    let shared = Shared::new(&json!({ "recent": [
        { "path": "B", "opened": 7 }, { "path": "C", "opened": 5 }, { "path": "A", "opened": 4 }
    ] }));

    shared.change(
        &read,
        &json!({ "recent": [
            { "path": "C", "data": null, "opened": 6 }, { "path": "A", "data": null, "opened": 3 }
        ] }),
    );

    assert_eq!(
        shared.stored(),
        json!({ "recent": [
            { "path": "B", "opened": 7 },
            { "path": "C", "data": null, "opened": 6 },
            { "path": "A", "opened": 4 }
        ] })
    );
}

#[test]
fn a_dropped_entry_goes_unless_another_window_renewed_it() {
    let read = json!({ "recent": [{ "path": "B", "opened": 2 }, { "path": "A", "opened": 1 }] });
    let shared = Shared::new(&json!({ "recent": [
        { "path": "A", "opened": 9 }, { "path": "C", "opened": 3 }, { "path": "B", "opened": 2 }
    ] }));

    shared.change(&read, &json!({ "recent": [] }));

    assert_eq!(
        shared.stored(),
        json!({ "recent": [{ "path": "A", "opened": 9 }, { "path": "C", "opened": 3 }] })
    );
}

#[test]
fn a_missing_or_damaged_file_becomes_what_the_window_holds() {
    let read = json!({ "touch": false, "sides": 4 });
    let after = json!({ "touch": true, "sides": 4 });
    let shared = Shared::new(&read);
    for damaged in [None, Some("not json")] {
        std::fs::remove_file(&shared.file).unwrap();
        if let Some(damaged) = damaged {
            std::fs::write(&shared.file, damaged).unwrap();
        }
        shared.change(&read, &after);
        assert_eq!(shared.stored(), after);
    }
}

#[test]
fn looking_or_changing_nothing_leaves_the_file_as_it_is() {
    let read = json!({ "touch": false });
    let shared = Shared::new(&read);

    shared.change(&read, &read);
    assert!(!look(&shared.file, LISTS).unwrap());

    assert_eq!(
        std::fs::read_to_string(&shared.file).unwrap(),
        read.to_string()
    );
}
