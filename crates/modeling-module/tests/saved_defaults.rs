//! Fields added between the user test build of 2026-11-30 (8a68e48ac) and
//! the log of `crates/cadara/tests/every_change.rs` read as recorded when a
//! change saved by that build leaves them out. Fields added later need no
//! case here, since the log's older lines lack them and its recorded state
//! holds what they read as.

use modeling_module::operation::sweep::Sweep;
use modeling_module::profile::RegionRef;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

fn reads_as<T: Serialize + DeserializeOwned>(saved: &Value, read: &Value) {
    let value: T = serde_json::from_value(saved.clone()).expect("the saved value reads");
    assert_eq!(
        &serde_json::to_value(value).expect("the value serializes"),
        read,
        "{saved}"
    );
}

#[test]
fn fields_newer_than_the_user_test_build_read_as_recorded() {
    let region = json!({
        "key": {
            "sketch": "00000000-0000-4000-8000-000000000001",
            "ordinal": 0,
            "boundary": []
        },
        "probe": { "x": 1.0, "y": 2.0 },
        "boundary": [],
        "pattern": null
    });
    reads_as::<RegionRef>(&region, &region);

    let sweep = json!({
        "profile_sketch": "00000000-0000-4000-8000-000000000001",
        "regions": "All",
        "path_sketch": "00000000-0000-4000-8000-000000000002",
        "path": ["00000000-0000-4000-8000-000000000003"],
        "mode": "Add"
    });
    let mut read = sweep.clone();
    read["chain"] = json!(true);
    read["start_on_profile"] = json!(false);
    reads_as::<Sweep>(&sweep, &read);
}
