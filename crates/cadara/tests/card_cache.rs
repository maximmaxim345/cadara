//! The Projects page draws its cards from the `card.cache` of each project folder, which names
//! the log it was read from, so a listing replays only the projects whose log changed.
//!
//! Each test lists from its own thread, so `replays()` counts its own scans only.

use modeling_module::ModelingModule;
use project::{ChangeBuilder, ModuleId, ModuleRegistry, Project};
use std::path::{Path, PathBuf};
use storage::files::write_project;
use storage::fs::Revision;
use storage::layout::{card_cache_path, card_key_path, log_path};
use workspace_kit::ui::library::{keep_card, read_waiting, replays, scan, Listing, Reads};

fn registry(newer: bool) -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    if newer {
        reg.pretend_newer_version(ModuleId::from_module::<ModelingModule>());
    }
    reg
}

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-cards-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// A project holding one part document at each of `documents`.
fn project_with(reg: &ModuleRegistry, documents: &[&str]) -> Project {
    let mut project = Project::new();
    for document in documents {
        let view = project.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let _ = view.create_document::<ModelingModule>(&mut cb, (*document).try_into().unwrap());
        project.apply_changes(cb, reg).unwrap();
    }
    project
}

fn write_folder(reg: &ModuleRegistry, path: &Path, documents: &[&str]) -> Project {
    let project = project_with(reg, documents);
    std::fs::create_dir_all(path).unwrap();
    write_project(&log_path(path), &project, reg).unwrap();
    project
}

/// Lists `root` as a window that just started does, with no listing of its own yet, returning
/// the listing and how many projects it replayed.
fn list(root: &Path, reg: &ModuleRegistry) -> (Listing, usize) {
    list_as(project::UserId::local(), root, reg)
}

fn list_as(user: project::UserId, root: &Path, reg: &ModuleRegistry) -> (Listing, usize) {
    let before = replays();
    let listing = scan(root, reg, user, &Listing::default(), &[], Reads::Now);
    (listing, replays() - before)
}

fn document_names(listing: &Listing, path: &Path) -> Vec<String> {
    let card = listing.project(path).unwrap();
    let documents = card.documents.read().unwrap().iter();
    documents.map(|d| d.name.clone()).collect()
}

#[test]
fn a_listing_of_100_projects_with_their_cards_kept_replays_none() {
    let reg = registry(false);
    let root = fresh_root();
    let paths: Vec<PathBuf> = (0..100)
        .map(|n| {
            let path = root.join(format!("Project {n}"));
            write_folder(&reg, &path, &[&format!("/Part {n}")]);
            path
        })
        .collect();

    let (cold, replayed) = list(&root, &reg);
    assert_eq!(replayed, 100, "no project has a card kept yet");
    assert!(paths.iter().all(|path| card_cache_path(path).exists()));

    let (warm, replayed) = list(&root, &reg);
    assert_eq!(replayed, 0);
    assert_eq!(warm, cold);

    write_folder(&reg, &paths[42], &["/Part 42", "/Bracket"]);
    let (changed, replayed) = list(&root, &reg);
    assert_eq!(replayed, 1, "only the project whose log changed");
    let mut names = document_names(&changed, &paths[42]);
    names.sort_unstable();
    assert_eq!(names, ["Bracket", "Part 42"]);
}

#[test]
fn deleting_every_kept_card_changes_nothing_in_the_listing() {
    let reg = registry(false);
    let root = fresh_root();
    write_folder(&reg, &root.join("Engine"), &["/Parts/Crankshaft", "/Block"]);
    write_folder(&reg, &root.join("Work/Drone"), &["/Frame"]);
    let (kept, _) = list(&root, &reg);

    std::fs::remove_file(card_cache_path(&root.join("Engine"))).unwrap();
    std::fs::remove_file(card_cache_path(&root.join("Work/Drone"))).unwrap();
    let (read_again, replayed) = list(&root, &reg);

    assert_eq!(replayed, 2);
    assert_eq!(read_again, kept);
}

#[test]
fn a_card_shows_the_branch_its_user_has_open() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Desk");
    let mut project = write_folder(&reg, &path, &["/Leg"]);
    let user = project::UserId::new();
    project.set_user(user, None);
    let tall = project::BranchId::new();
    project.create_branch(tall, "Tall", &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/Top".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    write_project(&log_path(&path), &project, &reg).unwrap();

    let (on_tall, _) = list_as(user, &root, &reg);
    assert_eq!(on_tall.project(&path).unwrap().branch, tall);
    assert_eq!(document_names(&on_tall, &path).len(), 2);
    let (again, replayed) = list_as(user, &root, &reg);
    assert_eq!((again, replayed), (on_tall.clone(), 0));

    let other = project::UserId::new();
    let (on_main, _) = list_as(other, &root, &reg);
    assert_eq!(
        on_main.project(&path).unwrap().branch,
        project::BranchId::main()
    );
    assert_eq!(document_names(&on_main, &path), ["Leg"]);

    // The project of a window that stays on Main while another window switched to Tall.
    let log = Revision::of(&std::fs::read(log_path(&path)).unwrap());
    std::fs::remove_file(card_cache_path(&path)).unwrap();
    project.switch_branch(project::BranchId::main());
    let view = project.create_view(&reg).unwrap();
    keep_card(&root, &path, log, &project, &view, &reg);
    assert_eq!(list_as(user, &root, &reg), (on_tall, 1));
}

#[test]
fn a_card_kept_for_a_log_another_window_replaced_is_read_again() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Shared");
    let first = write_folder(&reg, &path, &["/First"]);
    let first_log = std::fs::read(log_path(&path)).unwrap();

    // The other window stores its log, then this window keeps the card of the log it wrote.
    write_folder(&reg, &path, &["/Second"]);
    let view = first.create_view(&reg).unwrap();
    keep_card(&root, &path, Revision::of(&first_log), &first, &view, &reg);
    let (listing, replayed) = list(&root, &reg);

    assert_eq!(replayed, 1);
    assert_eq!(document_names(&listing, &path), ["Second"]);
    let (_, replayed) = list(&root, &reg);
    assert_eq!(replayed, 0, "the card was kept anew for the stored log");
}

#[test]
fn a_card_kept_by_a_newer_cadara_still_says_this_one_cant_open_it() {
    let newer = registry(true);
    let root = fresh_root();
    let path = root.join("From the future");
    write_folder(&newer, &path, &["/Part"]);
    let (listing, _) = list(&root, &newer);
    assert_eq!(listing.project(&path).unwrap().error, None);
    let kept_by_newer = std::fs::read(card_cache_path(&path)).unwrap();

    let reg = registry(false);
    let (listing, replayed) = list(&root, &reg);

    assert_eq!(replayed, 1);
    let card = listing.project(&path).unwrap();
    assert!(
        card.error.is_some(),
        "a newer module version can't be opened"
    );
    assert!(card.documents.shown().is_empty());
    assert_eq!(
        std::fs::read(card_cache_path(&path)).unwrap(),
        kept_by_newer,
        "no card is kept for a project this build can't open"
    );
}

#[test]
fn no_card_is_kept_for_a_project_that_cant_be_read() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Damaged");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(log_path(&path), b"not a project log").unwrap();

    let (listing, replayed) = list(&root, &reg);

    assert_eq!(replayed, 1);
    assert!(listing.project(&path).unwrap().error.is_some());
    assert!(!card_cache_path(&path).exists());
}

#[test]
fn a_damaged_or_other_layout_card_is_read_again() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Engine");
    write_folder(&reg, &path, &["/Block"]);
    let (kept, _) = list(&root, &reg);
    let card = std::fs::read_to_string(card_cache_path(&path)).unwrap();

    std::fs::write(card_cache_path(&path), &card[..card.len() / 2]).unwrap();
    let (damaged, replayed) = list(&root, &reg);
    assert_eq!((replayed, damaged), (1, kept.clone()));

    let other_layout = card.replacen("\"layout\":5", "\"layout\":3", 1);
    assert_ne!(other_layout, card);
    std::fs::write(card_cache_path(&path), other_layout).unwrap();
    let (other, replayed) = list(&root, &reg);
    assert_eq!((replayed, other), (1, kept));
}

#[test]
fn a_damaged_card_waits_for_its_log_when_an_app_starts() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Engine");
    write_folder(&reg, &path, &["/Block"]);
    let (kept, _) = list(&root, &reg);
    let user = project::UserId::local();
    for damaged in ["[]", "3", "\"card\"", "null", "{}", "{\"user\":", ""] {
        std::fs::write(card_cache_path(&path), damaged).unwrap();
        let before = replays();
        let none = Listing::default();
        let mut listing = scan(&root, &reg, user, &none, &[], Reads::Later);
        assert_eq!(replays() - before, 0);
        let card = listing.project(&path).unwrap();
        assert!(card.waits(), "{damaged:?} is taken for a card");
        assert_eq!(card.documents.read(), None);

        let read = read_waiting(&root, &reg, user, card);
        listing.take_cards([(path.clone(), read)].into());
        assert_eq!(listing, kept, "the log fills the card after {damaged:?}");
    }
}

#[test]
fn a_card_copied_in_from_another_projects_root_is_read_again() {
    let reg = registry(false);
    let (elsewhere, root) = (fresh_root(), fresh_root());
    write_folder(&reg, &elsewhere.join("Engine"), &["/Block"]);
    let (kept_elsewhere, _) = list(&elsewhere, &reg);
    let path = root.join("Engine");
    write_folder(&reg, &root.join("Other"), &["/Other"]);
    let _ = list(&root, &reg);

    std::fs::create_dir_all(&path).unwrap();
    for file in [log_path, card_cache_path] {
        std::fs::copy(file(&elsewhere.join("Engine")), file(&path)).unwrap();
    }
    let (listing, replayed) = list(&root, &reg);

    assert_eq!(replayed, 1, "its card names the key of the other root");
    assert_eq!(
        listing.project(&path).unwrap().documents,
        kept_elsewhere
            .project(&elsewhere.join("Engine"))
            .unwrap()
            .documents
    );
    let (_, replayed) = list(&root, &reg);
    assert_eq!(replayed, 0, "the card was kept anew under this root's key");
}

#[test]
fn a_card_made_by_hand_for_a_damaged_log_does_not_hide_its_error() {
    let reg = registry(false);
    let root = fresh_root();
    let engine = root.join("Engine");
    write_folder(&reg, &engine, &["/Block"]);
    let _ = list(&root, &reg);
    let path = root.join("Damaged");
    std::fs::create_dir_all(&path).unwrap();
    let log = b"not a project log";
    std::fs::write(log_path(&path), log).unwrap();
    // The card of a sound project, made to name the plain hash of the damaged log.
    let mut card: serde_json::Value =
        serde_json::from_slice(&std::fs::read(card_cache_path(&engine)).unwrap()).unwrap();
    card["log"] = Revision::of(log).hex().into();
    std::fs::write(card_cache_path(&path), serde_json::to_vec(&card).unwrap()).unwrap();

    let (listing, replayed) = list(&root, &reg);

    assert_eq!(replayed, 1);
    let card = listing.project(&path).unwrap();
    assert!(card.error.is_some());
    assert!(card.documents.shown().is_empty());
}

#[test]
fn a_lost_card_key_reads_every_card_again_once() {
    let reg = registry(false);
    let root = fresh_root();
    write_folder(&reg, &root.join("Engine"), &["/Block"]);
    write_folder(&reg, &root.join("Work/Drone"), &["/Frame"]);
    let (kept, _) = list(&root, &reg);
    let key = std::fs::read(card_key_path(&root)).unwrap();

    std::fs::remove_file(card_key_path(&root)).unwrap();
    let (read_again, replayed) = list(&root, &reg);
    assert_eq!((replayed, read_again), (2, kept));
    assert_ne!(std::fs::read(card_key_path(&root)).unwrap(), key);

    let (_, replayed) = list(&root, &reg);
    assert_eq!(replayed, 0);
}

#[test]
fn a_card_that_cant_be_written_leaves_the_listing_as_the_log_says() {
    let reg = registry(false);
    let root = fresh_root();
    let path = root.join("Engine");
    write_folder(&reg, &path, &["/Block"]);
    // A folder where the card goes refuses every write of it, as a full disk does.
    std::fs::create_dir_all(card_cache_path(&path).join("taken")).unwrap();

    for _ in 0..2 {
        let (listing, replayed) = list(&root, &reg);
        assert_eq!(
            replayed, 1,
            "a card never kept is read from the log each time"
        );
        assert_eq!(document_names(&listing, &path), ["Block"]);
        assert_eq!(listing.project(&path).unwrap().error, None);
    }
    let left: Vec<_> = std::fs::read_dir(&path)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "no temporary file is left beside {left:?}");
}
