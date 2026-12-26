use modeling_module::expression::LengthUnit;
use std::path::{Path, PathBuf};
use storage::layout::library_dir;
use workspace_kit::ui::library::{
    load_state, open_state, record_opened, SaveStateError, StateReset,
};

fn fresh_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("cadara-state-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(library_dir(&root)).unwrap();
    root
}

fn write_state(root: &Path, json: &str) {
    std::fs::write(library_dir(root).join("state.json"), json).unwrap();
}

const WRITTEN_BY_THE_TIP: &str = r#"{
  "recent": [{ "path": "Drybox", "opened": 1793441522 }],
  "recent_documents": [
    {
      "path": "Drybox",
      "document": "3a293d19-9356-45ac-9c79-17a70638b44c",
      "data": null,
      "opened": 1793441665
    }
  ],
  "collections": { "Work": { "icon": "Bulb", "description": "Client parts" } },
  "show_constraints": true,
  "draw_variants": ["Rectangle", "Circle", "Arc"],
  "joint_intro_dismissed": true,
  "scroll_input": "Touchpad",
  "touch_density": true,
  "new_document_length": "Inch"
}"#;

#[test]
fn a_state_file_of_today_reads_without_a_reset() {
    let root = fresh_root();
    write_state(&root, WRITTEN_BY_THE_TIP);

    let (state, reset) = open_state(&root);

    assert!(reset.is_none());
    assert_eq!(state.recent[0].path, "Drybox");
    assert_eq!(state.recent_documents.len(), 1);
    assert_eq!(state.collections["Work"].description, "Client parts");
    assert!(state.show_constraints && state.joint_intro_dismissed && state.touch_density);
    assert_eq!(state.new_document_length, LengthUnit::Inch);
    assert!(!library_dir(&root).join("state.unreadable.json").exists());
}

#[test]
fn an_unreadable_value_resets_only_its_own_field_and_keeps_the_file() {
    let root = fresh_root();
    let newer = WRITTEN_BY_THE_TIP
        .replace(r#""Touchpad""#, r#""Pen""#)
        .replace(r#""icon": "Bulb""#, r#""icon": "Rocket""#);
    write_state(&root, &newer);

    let (state, reset) = open_state(&root);

    assert!(
        matches!(reset, Some(StateReset::Kept(ref kept)) if kept.ends_with("state.unreadable.json"))
    );
    assert_eq!(state.scroll_input, Default::default());
    assert_eq!(state.collections["Work"].description, "Client parts");
    assert_eq!(state.recent[0].path, "Drybox");
    assert!(state.show_constraints);
    let kept = std::fs::read_to_string(library_dir(&root).join("state.unreadable.json")).unwrap();
    assert_eq!(kept, newer);
    assert_eq!(load_state(&root), state);
    assert!(open_state(&root).1.is_none());
}

#[test]
fn a_second_unreadable_file_never_replaces_the_first_one_kept() {
    let root = fresh_root();
    write_state(&root, "first damage");
    let _ = open_state(&root);
    write_state(&root, "second damage");

    let (state, reset) = open_state(&root);

    assert_eq!(state, Default::default());
    assert!(
        matches!(reset, Some(StateReset::Kept(ref kept)) if kept.ends_with("state.unreadable-2.json"))
    );
    let dir = library_dir(&root);
    assert_eq!(
        std::fs::read_to_string(dir.join("state.unreadable.json")).unwrap(),
        "first damage"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("state.unreadable-2.json")).unwrap(),
        "second damage"
    );
}

#[test]
fn fields_of_a_newer_build_survive_a_save() {
    let root = fresh_root();
    write_state(
        &root,
        r#"{ "show_constraints": true, "grid": { "step": 5 } }"#,
    );

    record_opened(&root, &root.join("Drybox"), 1).unwrap();

    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(library_dir(&root).join("state.json")).unwrap())
            .unwrap();
    assert_eq!(saved["grid"]["step"], 5);
    assert_eq!(saved["show_constraints"], true);
}

fn is_locked(error: &SaveStateError) -> bool {
    matches!(error, SaveStateError::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock)
}

#[test]
fn projects_opened_in_two_windows_at_once_all_stay_in_the_recents() {
    let root = fresh_root();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for window in ["Left", "Right"] {
            let (root, start) = (&root, &start);
            scope.spawn(move || {
                start.wait();
                for n in 0..40 {
                    let project = root.join(format!("{window} {n}"));
                    // On a busy machine the other window can hold the file for too long, which is
                    // an error and changes nothing.
                    while let Err(error) = record_opened(root, &project, n) {
                        assert!(is_locked(&error), "{error}");
                    }
                }
            });
        }
    });

    assert_eq!(load_state(&root).recent.len(), 80);
}

#[test]
fn a_lesson_of_a_newer_build_survives_a_save_and_a_bad_value_resets_only_the_lessons() {
    let root = fresh_root();
    write_state(
        &root,
        r#"{ "show_constraints": true, "lessons": { "offer": true, "done": { "gear": 7 } } }"#,
    );
    workspace_kit::ui::library::change_lessons(&root, |lessons| lessons.offer = false).unwrap();
    let state = load_state(&root);
    assert!(!state.lessons.offer);
    assert_eq!(state.lessons.done["gear"], 7);

    write_state(
        &root,
        r#"{ "show_constraints": true, "lessons": { "offer": "maybe" } }"#,
    );
    let (state, reset) = open_state(&root);
    assert!(reset.is_some());
    assert_eq!(state.lessons, Default::default());
    assert!(state.show_constraints);
}
