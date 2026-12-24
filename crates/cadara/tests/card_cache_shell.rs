//! The app keeps the card of each project it writes, so it lists them after a restart without
//! replaying any, and the card it keeps is the one a replay reads.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use storage::layout::card_cache_path;
use workspace_kit::ui::library::{replays, scan, Listing};

fn card(project: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(card_cache_path(project)).unwrap()).unwrap()
}

/// The documents of the `card.cache` of `project`, in one order.
fn kept_documents(project: &std::path::Path) -> Vec<serde_json::Value> {
    let mut documents = card(project)["documents"].as_array().unwrap().clone();
    documents.sort_by_key(|d| d["id"].to_string());
    documents
}

#[test]
fn a_restarted_app_lists_the_projects_it_wrote_without_replaying_them() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("newdoc");
    shell.msg("save");
    let project = shell.projects_dir().join("New project");
    let kept = kept_documents(&project);
    assert_eq!(kept.len(), 2);

    let before = replays();
    shell.restart();
    assert_eq!(replays() - before, 0);

    let user = serde_json::from_value(card(&project)["user"].clone()).unwrap();
    std::fs::remove_file(card_cache_path(&project)).unwrap();
    let before = replays();
    let _ = scan(
        shell.projects_dir(),
        &modules::registry(),
        user,
        &Listing::default(),
        &[],
    );
    assert_eq!(replays() - before, 1);
    assert_eq!(
        kept_documents(&project),
        kept,
        "a replay reads the card autosave kept"
    );
}
