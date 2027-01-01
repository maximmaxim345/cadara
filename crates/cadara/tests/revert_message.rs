//! What a refused Revert says goes away once the next Revert or Undo works
//! (`docs/specs/history.md`, Revert an assistant batch on desktop).
#![cfg(all(debug_driver, not(target_arch = "wasm32")))]

mod common;

use cadara_lib::harness::ShellHarness;
use common::drawing::serial;
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, LogEntry, UserId};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// A window on a new part with a box 10 mm high.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
    shell.comes_to_rest();
    shell.settle();
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
    }
    for message in ["finish", "add:extrude", "value:10", "accept"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
    shell
}

/// The height of the box.
fn height(shell: &ShellHarness) -> f64 {
    let view = shell.project_view().expect("a project is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    match &part.persistent.steps()[1].operation {
        ModelingOperation::Extrude(extrude) => match extrude.extent {
            ExtrudeExtent::Blind { depth } => depth,
            _ => panic!("a height"),
        },
        _ => panic!("an extrude"),
    }
}

/// An assistant makes the box `depth` mm high.
fn assistant_sets(shell: &mut ShellHarness, depth: f64) {
    // The author of a batch is marked as one (`assistants/design/authors.rs`).
    let mut author = Uuid::new_v4().into_bytes();
    author[..4].copy_from_slice(b"MCB1");
    author[6] = (author[6] & 0x0f) | 0x50;
    let mut project = shell
        .project()
        .fork_replica(UserId::from_uuid(Uuid::from_bytes(author)));
    let data = shell.tab_data().expect("a tab is on screen");
    let held = project.log_len();
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let change = ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth });
    let edit = ModelingTransaction::Edit {
        step_id: part.persistent.steps()[1].id,
        change: ModelingChange::Extrude(change),
    };
    part.apply_persistent(edit, &mut cb);
    project.apply_changes(cb, &reg).expect("it applies");
    let written: Vec<LogEntry> = project.log()[held..].to_vec();
    shell.assistant_writes(&written);
    shell.settle_builds();
}

/// The person makes the box `depth` mm high in the dialog of the Extrude.
fn person_sets(shell: &mut ShellHarness, depth: f64) {
    for message in ["edit:1", &format!("value:{depth}"), "accept"] {
        shell.driver_msg(message);
        shell.settle_builds();
    }
}

/// Presses Revert on the change `back` steps before the present, and waits for its answer.
fn revert(shell: &mut ShellHarness, back: usize) {
    shell.msg("history");
    shell.settle();
    for _ in 0..back {
        shell.msg("historyprev");
        shell.settle();
    }
    let held = shell.project_log().len();
    shell.msg("historyrevert");
    let start = Instant::now();
    while shell.project_log().len() == held && shell.file_error().is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "it answers");
        std::thread::sleep(Duration::from_millis(5));
        shell.poll_assistants();
    }
    shell.settle_builds();
}

#[test]
fn a_refused_revert_is_forgotten_once_the_next_one_or_an_undo_works() {
    let _serial = serial();
    let mut shell = part();
    assistant_sets(&mut shell, 6.0);
    person_sets(&mut shell, 7.0);
    revert(&mut shell, 1);
    let refused = shell.file_error().expect("the height changed since");
    assert!(
        refused.starts_with("Could not revert this change."),
        "{refused}"
    );

    // What an assistant does next takes nothing away the person may not have read yet.
    assistant_sets(&mut shell, 8.0);
    assert!(shell.file_error().is_some());
    revert(&mut shell, 0);
    assert!((height(&shell) - 7.0).abs() < 1e-9, "{}", height(&shell));
    assert_eq!(shell.file_error(), None);

    person_sets(&mut shell, 9.0);
    assistant_sets(&mut shell, 8.0);
    person_sets(&mut shell, 5.0);
    revert(&mut shell, 1);
    assert!(shell.file_error().is_some());
    shell.driver_msg("undo");
    shell.settle_builds();
    assert!((height(&shell) - 8.0).abs() < 1e-9, "{}", height(&shell));
    assert_eq!(shell.file_error(), None);
}
