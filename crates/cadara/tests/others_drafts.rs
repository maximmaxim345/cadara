//! The drafts the people in a live session have open, shown to each other.

mod session_shells;

use cadara_lib::harness::ShellHarness;
use modeling_module::persistent_data::{Create, ModelingTransaction, Step};
use modeling_module::session_data::{Draft, DraftOrigin};
use modeling_module::shared_data::OthersDraft;
use modeling_module::ModelingModule;
use project::{Access, ChangeBuilder, DataId, LogKey, ProjectView};
use serde_json::{json, Value};
use session::GuestSession;
use session_shells::common::App;
use session_shells::{dumped, is_all_stored, Hosted, Joining};
use std::time::{Duration, Instant};

const LABEL: &str = "draft 0 Alex: Adding Coil 1 hidden=false";
const HIDDEN: &str = "draft 0 Alex: Adding Coil 1 hidden=true";

fn part_of(view: &ProjectView) -> DataId {
    let document = view.documents().next().unwrap();
    document.primary()
}

/// How many drafts of others the shell draws, and its steps.
fn drawn(shell: &ShellHarness) -> (usize, usize) {
    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(part_of(&view));
    let part = part.unwrap();
    (part.shared_data.drafts.len(), part.persistent.steps().len())
}

fn values(guest: &GuestSession) -> Vec<Value> {
    let (peer, _) = guest.peer();
    let values = peer.unsaved();
    values
        .map(|one| serde_json::from_str(one.json).unwrap())
        .collect()
}

/// Opens the dialog of a coil in the shell.
fn open_coil(shell: &mut ShellHarness) {
    shell.workspace_msg("add:coil");
    shell.workspace_msg("axis:z");
}

/// The coil the dialog of the shell makes, as a new step of its own.
fn coil() -> Step {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    open_coil(&mut shell);
    let view = shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(part_of(&view));
    part.unwrap().session_data.draft.clone().unwrap().item
}

/// What an app sends of a new step.
fn value(app: &App, step: &Step, accepted: Option<LogKey>) -> Value {
    let draft = Draft {
        item: step.clone(),
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    let view = app.project().create_view(&app.reg).unwrap();
    let mut value = json!({
        "by": "Alex",
        "branch": app.project().current_branch(),
        "module": view.module_of(part_of(&view)),
        "draft": OthersDraft::from(&draft),
    });
    if let Some(key) = accepted {
        value["accepted"] = json!(key);
    }
    value
}

fn shown_part(app: &App) -> DataId {
    part_of(&app.project().create_view(&app.reg).unwrap())
}

/// One where the shell hosts and draws a coil Alex has open.
fn with_a_draft_of_alex(test: &str) -> (Hosted, Step) {
    let mut both = Hosted::joined(test, "shared");
    let step = coil();
    let (part, value) = (shown_part(&both.alex), value(&both.alex, &step, None));
    let peer = both.guest.peer_mut();
    peer.set_unsaved(part.uuid(), &value).unwrap();
    both.until("the draft", |shell, _, _| dumped(shell, LABEL) == 1);
    assert_eq!(drawn(&both.shell), (1, 0));
    (both, step)
}

fn accept(app: &mut App, step: &Step) -> LogKey {
    let part = shown_part(app);
    let project = app.project.as_mut().unwrap();
    let view = project.create_view(&app.reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let create = Create {
        id: step.id,
        before: None,
        name: step.name.clone(),
        operation: step.operation.clone(),
        part_number: step.part_number,
        folder: None,
    };
    part.apply_persistent(ModelingTransaction::Create(create), &mut changes);
    project.apply_changes(changes, &app.reg).unwrap();
    app.save();
    app.project().log().last().unwrap().key()
}

#[test]
fn an_open_draft_reaches_the_others_and_goes_on_cancel() {
    let mut both = Hosted::joined("drafts-cancel", "shared");
    open_coil(&mut both.shell);
    both.until("the draft", |_, _, guest| values(guest).len() == 1);
    let first = values(&both.guest).remove(0);
    assert_eq!(first["by"], "Robin");
    assert_eq!(first["draft"]["step"]["name"], "Coil 1");
    both.shell.workspace_msg("value:revolutions=3");
    both.until("the typed number", |_, _, guest| {
        values(guest).first().is_some_and(|now| *now != first)
    });
    let log = both.alex.project().log_len();
    both.shell.workspace_msg("cancel");
    both.until("nothing", |_, _, guest| values(guest).is_empty());
    assert_eq!(both.alex.project().log_len(), log);
}

#[test]
fn an_accepted_draft_stays_until_its_change_is_there() {
    let mut both = Hosted::joined("drafts-accept", "shared");
    open_coil(&mut both.shell);
    both.until("the draft", |_, _, guest| values(guest).len() == 1);
    let log = both.alex.project().log_len();
    both.shell.workspace_msg("accept");
    both.until("the change", |_, app, _| app.project().log_len() > log);
    let accepted = values(&both.guest).remove(0);
    let accepted: LogKey = serde_json::from_value(accepted["accepted"].clone()).unwrap();
    assert_eq!(both.alex.project().log().last().unwrap().key(), accepted);
    both.until("nothing", |_, _, guest| values(guest).is_empty());
}

/// What a draft of somebody else leaves alone: the log, Undo, what the tab holds and the files.
fn kept(shell: &ShellHarness) -> impl PartialEq {
    let mut files: Vec<_> = walk(shell.projects_dir());
    files.sort();
    let bytes = files.iter().map(|file| std::fs::read(file).unwrap());
    let bytes: Vec<_> = bytes.collect();
    let entries = shell.log_len();
    (entries, shell.history_names(), shell.dump(), files, bytes)
}

/// Every file below `folder` but the thumbnails.
fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths
        .flat_map(|path| {
            if path.is_dir() {
                walk(&path)
            } else {
                vec![path]
            }
        })
        .filter(|path| path.extension().is_none_or(|kind| kind != "png"))
        .collect()
}

#[test]
fn a_draft_of_somebody_else_only_draws_and_hides() {
    let mut both = Hosted::joined("drafts-hide", "shared");
    let part = shown_part(&both.alex);
    let coil_of_alex = value(&both.alex, &coil(), None);
    let before = kept(&both.shell);
    let peer = both.guest.peer_mut();
    peer.set_unsaved(part.uuid(), &coil_of_alex).unwrap();
    both.until("the draft", |shell, _, _| dumped(shell, LABEL) == 1);
    assert_eq!(drawn(&both.shell), (1, 0));
    assert!(!both.shell.has_draft());
    assert!(kept(&both.shell) == before);
    both.shell.msg("hidedraft:0");
    assert_eq!(dumped(&both.shell, HIDDEN), 1);
    assert_eq!(drawn(&both.shell), (0, 0));
    both.shell.msg("hidedraft:0");
    assert_eq!(dumped(&both.shell, LABEL), 1);
    assert_eq!(drawn(&both.shell), (1, 0));
    assert!(kept(&both.shell) == before);

    // Hiding ends with the draft.
    both.shell.msg("hidedraft:0");
    let next = value(&both.alex, &coil(), None);
    both.guest.peer_mut().clear_unsaved(part.uuid());
    both.until("nothing", |shell, _, _| dumped(shell, "draft 0") == 0);
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &next)
        .unwrap();
    both.until("the next draft", |shell, _, _| dumped(shell, LABEL) == 1);
}

#[test]
fn a_hidden_draft_stays_hidden_until_it_ends() {
    let (mut both, _) = with_a_draft_of_alex("drafts-stay-hidden");
    both.shell.msg("hidedraft:0");
    assert_eq!(dumped(&both.shell, HIDDEN), 1);
    let ways = [
        ["history", "present"],
        ["branch:new:Try", "branch:switch:Main"],
        ["closetab:1", "opendoc:0"],
    ];
    for [away, back] in ways {
        both.shell.msg(away);
        both.until("nothing", |shell, _, _| dumped(shell, "draft 0") == 0);
        both.shell.msg(back);
        both.until("the label", |shell, _, _| dumped(shell, "draft 0") == 1);
        assert_eq!(dumped(&both.shell, HIDDEN), 1, "after {away}");
        assert_eq!(drawn(&both.shell), (0, 0));
    }
}

#[test]
fn an_accepted_draft_of_somebody_else_gives_way_to_its_step() {
    let (mut both, step) = with_a_draft_of_alex("drafts-accepted");
    let part = shown_part(&both.alex);
    let key = accept(&mut both.alex, &step);
    let accepted = value(&both.alex, &step, Some(key));
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &accepted)
        .unwrap();
    both.until("the step", |shell, _, _| {
        // Never both and never neither.
        let (drafts, steps) = drawn(shell);
        assert_eq!(drafts + steps, 1);
        steps == 1
    });
    assert_eq!(dumped(&both.shell, "draft 0"), 0);
}

#[test]
fn an_accepted_edit_of_a_step_shows_only_until_its_change_is_there() {
    let (mut both, step) = with_a_draft_of_alex("drafts-edited");
    let part = shown_part(&both.alex);
    accept(&mut both.alex, &step);
    let edit = |accepted| {
        let mut value = value(&both.alex, &step, accepted);
        value["draft"]["place"] = json!("Edit");
        value
    };
    let last = both.alex.project().log().last().unwrap().key();
    let later = LogKey {
        lamport: last.lamport + 100,
        ..last
    };
    let (on_its_way, there) = (edit(Some(later)), edit(Some(last)));
    let peer = both.guest.peer_mut();
    peer.set_unsaved(part.uuid(), &on_its_way).unwrap();
    both.until("the edit", |shell, _, _| {
        dumped(shell, "draft 0 Alex: Editing Coil 1 hidden=false") == 1
    });
    assert_eq!(drawn(&both.shell), (1, 1));
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &there)
        .unwrap();
    both.until("the step alone", |shell, _, _| drawn(shell) == (0, 1));
}

#[test]
fn a_draft_goes_with_its_writer_and_with_the_branch() {
    let (mut both, step) = with_a_draft_of_alex("drafts-leave");
    let part = shown_part(&both.alex);
    let mut elsewhere = value(&both.alex, &step, None);
    elsewhere["branch"] = json!(project::BranchId::from_uuid(uuid::Uuid::from_u128(7)));
    let here = value(&both.alex, &step, None);
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &elsewhere)
        .unwrap();
    both.until("nothing", |shell, _, _| drawn(shell) == (0, 0));
    assert_eq!(dumped(&both.shell, "draft 0"), 0);
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &here)
        .unwrap();
    both.until("the draft", |shell, _, _| drawn(shell) == (1, 0));

    // A viewer shows none.
    both.shell.msg("access:0:view");
    both.until("nothing", |shell, _, _| drawn(shell) == (0, 0));
    both.shell.msg("access:0:shared");
    both.until("the draft", |shell, _, _| drawn(shell) == (1, 0));

    both.guest.disconnect();
    both.until("nothing", |shell, _, _| drawn(shell) == (0, 0));
    assert_eq!(dumped(&both.shell, "draft 0"), 0);
}

#[test]
fn what_is_no_draft_shows_nothing_and_holds_nothing_up() {
    let (mut both, step) = with_a_draft_of_alex("drafts-hostile");
    let part = shown_part(&both.alex);
    let good = value(&both.alex, &step, None);
    let changed = |change: fn(&mut Value)| {
        let mut value = good.clone();
        change(&mut value);
        value
    };
    let hostile = [
        json!(null),
        json!({ "by": "Alex" }),
        json!("x".repeat(3_000_000)),
        changed(|value| value["by"] = json!("Alex\u{202e}")),
        changed(|value| value["module"] = json!(uuid::Uuid::from_u128(5))),
        changed(|value| value["draft"] = json!([[[1e300]]])),
        changed(|value| value["draft"]["step"]["name"] = json!("x".repeat(300_000))),
        changed(|value| {
            value["draft"]["place"] = json!({ "New": { "before": uuid::Uuid::from_u128(9) } })
        }),
    ];
    for (n, value) in hostile.into_iter().enumerate() {
        both.guest
            .peer_mut()
            .set_unsaved(part.uuid(), &value)
            .unwrap();
        both.until("nothing", |shell, _, _| drawn(shell).0 == 0);
        assert_eq!(dumped(&both.shell, "draft 0"), 0, "value {n}");
        both.guest
            .peer_mut()
            .set_unsaved(part.uuid(), &good)
            .unwrap();
        both.until("the draft", |shell, _, _| drawn(shell).0 == 1);
    }
    // A long name with control characters is cut and one without a readable name shows none.
    let named = changed(|value| value["draft"]["step"]["name"] = json!("y".repeat(200)));
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &named)
        .unwrap();
    both.until("the long name", |shell, _, _| {
        dumped(shell, &format!("Adding {} hidden", "y".repeat(53))) == 1
    });
    let named = changed(|value| value["draft"]["step"]["name"] = json!("a\nb"));
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &named)
        .unwrap();
    both.until("no name", |shell, _, _| {
        dumped(shell, "draft 0 Alex: - ") == 1
    });

    both.alex.draw("/Lid");
    both.until("the lid", |shell, alex, guest| {
        session_shells::documents(shell) == 2 && is_all_stored(alex, guest)
    });
}

#[test]
fn a_draft_waits_for_what_it_goes_to() {
    let (mut both, _) = with_a_draft_of_alex("drafts-early");
    let part = shown_part(&both.alex);
    let base = coil();
    let mut early = value(&both.alex, &coil(), None);
    early["draft"]["place"] = json!({ "New": { "before": base.id } });
    both.guest
        .peer_mut()
        .set_unsaved(part.uuid(), &early)
        .unwrap();
    both.until("nothing", |shell, _, _| drawn(shell) == (0, 0));
    accept(&mut both.alex, &base);
    both.until("the draft", |shell, _, _| drawn(shell) == (1, 1));
}

#[test]
fn a_viewer_sees_the_draft_of_the_host_until_the_connection_ends() {
    let mut both = Joining::joined("drafts-viewer", "Workshop", Access::View);
    both.shell.msg("opendoc:0");
    let step = coil();
    let (part, value) = (shown_part(&both.robin), value(&both.robin, &step, None));
    let peer = both.host.peer_mut().unwrap();
    peer.set_unsaved(part.uuid(), &value).unwrap();
    both.until("the draft", |shell, _, _| dumped(shell, LABEL) == 1);
    assert_eq!(drawn(&both.shell), (1, 0));
    both.shell.msg("hidedraft:0");
    assert_eq!(drawn(&both.shell), (0, 0));
    both.shell.msg("hidedraft:0");
    both.shell.msg("disconnect");
    both.until("nothing", |shell, _, _| drawn(shell) == (0, 0));
}

#[test]
fn many_edits_of_a_draft_go_out_at_a_pace() {
    let mut both = Hosted::joined("drafts-pace", "shared");
    open_coil(&mut both.shell);
    both.until("the draft", |_, _, guest| values(guest).len() == 1);
    let start = Instant::now();
    let (mut states, mut last) = (0, values(&both.guest));
    let mut turns = 2.0;
    while start.elapsed() < Duration::from_secs(1) {
        turns += 0.01;
        both.shell
            .workspace_msg(&format!("value:revolutions={turns:.2}"));
        both.shell.poll();
        both.alex.pump_guest(&mut both.guest);
        let now = values(&both.guest);
        states += usize::from(now != last);
        last = now;
    }
    assert!((2..=11).contains(&states), "{states} states in a second");
    // The last one gets there without another edit.
    let view = both.shell.project_view().unwrap();
    let part = view.open_data_by_id::<ModelingModule>(part_of(&view));
    let draft = part.unwrap().session_data.draft.clone().unwrap();
    let typed = json!(OthersDraft::from(&draft));
    both.until("the last number", |_, _, guest| {
        values(guest)[0]["draft"] == typed
    });
}
