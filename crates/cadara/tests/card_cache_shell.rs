//! The app keeps the card of each project it writes, so it lists them after a restart without
//! replaying any, and the card it keeps is the one a replay reads.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use storage::layout::card_cache_path;
use workspace_kit::ui::library::{replays, scan, Listing, Reads};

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
        Reads::Now,
    );
    assert_eq!(replays() - before, 1);
    assert_eq!(
        kept_documents(&project),
        kept,
        "a replay reads the card autosave kept"
    );
}

/// A shell whose restart finds no current card of any of its five projects, the example and four of
/// its own, the one of `New project` being that of another build.
fn updated_shell() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    for _ in 0..4 {
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        shell.msg("save");
    }
    shell.restart();
    for (name, ..) in shell.listed_cards() {
        let project = shell.projects_dir().join(&name);
        let path = card_cache_path(&project);
        if name == "New project" {
            let mut outdated = card(&project);
            outdated["layout"] = 0.into();
            outdated["info"]["description"] = "Said before the update".into();
            std::fs::write(path, outdated.to_string()).unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }
    shell
}

#[test]
fn an_updated_app_shows_its_projects_before_it_replays_them() {
    let mut shell = updated_shell();
    let listed = shell.listed_cards();
    assert_eq!(listed.len(), 5, "as many as the page shows");

    let before = replays();
    shell.restart_unread();
    assert_eq!(replays() - before, 0, "nothing holds up the first frame");
    let first: Vec<_> = (listed.iter())
        .map(|(name, documents, _)| {
            let known = name == "New project";
            (name.clone(), if known { *documents } else { 0 }, true)
        })
        .collect();
    assert_eq!(shell.listed_cards(), first);
    for (name, ..) in &listed {
        assert!(shell.shows_text(name), "{name} shows");
    }
    assert!(shell.shows_text("Reading…"));
    assert!(shell.shows_text("Said before the update"));

    let start = std::time::Instant::now();
    while shell.listed_cards() == first {
        assert!(start.elapsed().as_secs() < 30, "the cards are read");
        std::thread::sleep(std::time::Duration::from_millis(1));
        shell.poll();
    }
    assert_eq!(shell.listed_cards(), listed, "all land in one frame");
    assert!(!shell.shows_text("Reading…"));
    assert!(!shell.shows_text("Said before the update"));

    let before = replays();
    shell.restart();
    assert_eq!(replays() - before, 0, "the thread kept every card");
}

#[test]
fn a_project_opened_before_its_card_is_read_lists_what_it_holds() {
    let mut shell = updated_shell();
    let listed = shell.listed_cards();
    shell.restart_unread();
    shell.msg("openproject:0");
    shell.msg("newdoc");
    shell.settle();
    while shell.listed_cards().iter().any(|(.., waits)| *waits) {
        std::thread::sleep(std::time::Duration::from_millis(1));
        shell.poll();
    }
    let mut now = listed;
    now[0].1 += 1;
    let mut cards = shell.listed_cards();
    cards.sort_unstable();
    now.sort_unstable();
    assert_eq!(cards, now);
}

/// Restarts `shell` with no current card of any project, reading one per frame, so they wait until
/// the test draws a frame.
fn restart_without_cards(shell: &mut ShellHarness) {
    shell.quit();
    shell.restart();
    for (name, ..) in shell.listed_cards() {
        std::fs::remove_file(card_cache_path(&shell.projects_dir().join(name))).unwrap();
    }
    shell.restart_unread_by_frame();
}

#[test]
fn the_delete_question_counts_the_documents_of_a_project_still_to_be_read() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    for documents in [1, 2] {
        shell.msg("newproject:Personal");
        for _ in 0..documents {
            shell.msg("newdoc");
        }
        shell.msg("save");
    }
    restart_without_cards(&mut shell);
    let two = shell.project_index("New project (2)");
    assert_eq!(shell.listed_cards()[two].1, 0, "nothing is known of it");

    shell.msg(&format!("delproject:{two}"));

    let question =
        "Delete the project New project (2) and the 2 documents inside it? It will be moved to the Trash.";
    assert!(shell.shows_text(question), "{:?}", shell.texts());
    let other = shell.project_index("New project");
    assert!(shell.listed_cards()[other].2, "the other one still waits");
}

#[test]
fn a_browser_reads_one_project_per_frame_whatever_else_happens() {
    let mut shell = updated_shell();
    shell.restart_unread_by_frame();
    let before = replays();
    for frame in 1..=5 {
        for _ in 0..3 {
            shell.poll();
        }
        assert_eq!(replays() - before, frame - 1, "messages between two frames");
        assert!(shell.listed_cards().iter().all(|(.., waits)| *waits));
        shell.card_frame();
        assert_eq!(replays() - before, frame);
    }
    assert!(shell.listed_cards().iter().all(|(.., waits)| !waits));
    shell.card_frame();
    assert_eq!(replays() - before, 5);
}
