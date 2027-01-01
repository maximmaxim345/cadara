//! Which answers other branches hold that the open one lacks (`docs/specs/comments.md` 5.8).

mod common;

use annotations::{answers_elsewhere, AnnotationsChange};
use common::{project, registry, Writer};
use project::{BranchId, DataId};
use uuid::Uuid;

/// The branch, the text and the comment here before each answer to `thread`.
fn about(writer: &Writer<'_>, data: DataId, thread: Uuid) -> Vec<(BranchId, String, Uuid)> {
    let view = writer.project.create_view(writer.reg).unwrap();
    let mut all = answers_elsewhere(&writer.project, writer.reg, &view, data);
    let answers = all.remove(&thread).unwrap_or_default().into_iter();
    answers
        .map(|answer| (answer.branch, answer.comment.text, answer.after))
        .collect()
}

fn elsewhere(writer: &Writer<'_>, thread: Uuid) -> Vec<(BranchId, String, Uuid)> {
    about(writer, writer.data, thread)
}

/// A thread on Main and a new branch, which is open.
fn asked(reg: &project::ModuleRegistry) -> (Writer<'_>, Uuid, BranchId) {
    let (project, document, data) = project(reg);
    let mut ana = Writer {
        reg,
        project,
        document,
        data,
    };
    let asked = ana.post("Wider?");
    let own = BranchId::new();
    ana.project.create_branch(own, "Codex", reg).unwrap();
    (ana, asked, own)
}

#[test]
fn an_answer_on_another_branch_is_found_until_it_comes_here_or_goes() {
    let reg = registry();
    let (mut ana, asked, own) = asked(&reg);
    let main = BranchId::main();
    let first = ana.first(asked);
    let answer = ana.answer(asked, "30 mm now.");
    // A thread that Main does not have is not announced there.
    let there = ana.post("New here");
    ana.answer(there, "Yes");
    assert!(elsewhere(&ana, asked).is_empty());

    ana.project.switch_branch(main);
    assert_eq!(
        elsewhere(&ana, asked),
        [(own, "30 mm now.".to_owned(), first)]
    );
    assert!(elsewhere(&ana, there).is_empty());

    let mut deleted = ana.replica();
    deleted.project.switch_branch(own);
    deleted.delete(asked, answer);
    deleted.project.switch_branch(main);
    assert!(elsewhere(&deleted, asked).is_empty());

    let mut merged = ana.replica();
    merged.project.switch_branch(main);
    merged.project.merge_branch(own, main);
    assert!(elsewhere(&merged, asked).is_empty());

    ana.project.delete_branch(own, &reg).unwrap();
    assert!(elsewhere(&ana, asked).is_empty());
}

#[test]
fn answers_keep_the_order_of_the_log_among_those_here() {
    let reg = registry();
    let (mut ana, asked, own) = asked(&reg);
    let main = BranchId::main();
    let first = ana.first(asked);
    ana.answer(asked, "30 mm now.");
    ana.answer(asked, "It weighs 40 g.");
    ana.project.switch_branch(main);
    let thanks = ana.answer(asked, "Thanks");
    ana.project.switch_branch(own);
    ana.answer(asked, "Anything else?");

    ana.project.switch_branch(main);
    let said = |text: &str, after| (own, text.to_owned(), after);
    assert_eq!(
        elsewhere(&ana, asked),
        [
            said("30 mm now.", first),
            said("It weighs 40 g.", first),
            said("Anything else?", thanks)
        ]
    );
    // The answer written on Main is found from the other branch.
    ana.project.switch_branch(own);
    let from_there: Vec<_> = elsewhere(&ana, asked)
        .into_iter()
        .map(|(on, text, _)| (on, text))
        .collect();
    assert_eq!(from_there, [(main, "Thanks".to_owned())]);
}

#[test]
fn an_answer_reads_as_on_the_branch_it_was_written_on() {
    let reg = registry();
    let (mut ana, asked, own) = asked(&reg);
    let answer = ana.answer(asked, "30 mm now.");
    let edit = |text: &str| AnnotationsChange::EditText {
        thread: asked,
        comment: answer,
        text: text.into(),
    };
    ana.write(edit("32 mm now."));
    // A third branch that holds the answer too changes its own copy of it only.
    let third = BranchId::new();
    ana.project.create_branch(third, "Third", &reg).unwrap();
    ana.write(edit("Not from here"));
    ana.delete(asked, answer);

    ana.project.switch_branch(BranchId::main());
    let texts = |writer: &Writer<'_>| -> Vec<_> {
        let answers = elsewhere(writer, asked).into_iter();
        answers.map(|(on, text, _)| (on, text)).collect()
    };
    assert_eq!(texts(&ana), [(own, "32 mm now.".to_owned())]);
    // Until that branch is merged into the one with the answer.
    ana.project.switch_branch(own);
    ana.project.merge_branch(third, own);
    ana.project.switch_branch(BranchId::main());
    assert!(texts(&ana).is_empty());
}

#[test]
fn a_copy_of_the_document_does_not_show_answers_to_the_original() {
    let reg = registry();
    let (mut ana, asked, own) = asked(&reg);
    ana.project.switch_branch(BranchId::main());
    let to = "/Copy".try_into().unwrap();
    let copy = ana.project.duplicate_document(ana.document, to, &reg);
    let copy = copy.unwrap();
    let view = ana.project.create_view(&reg).unwrap();
    let data = view.open_document(copy).unwrap().primary();
    let copied = annotations::threads_about(&view, data);
    assert_eq!(copied[0].thread.id, asked, "a copy keeps the ids");

    ana.project.switch_branch(own);
    ana.answer(asked, "30 mm now.");
    ana.project.switch_branch(BranchId::main());
    assert_eq!(elsewhere(&ana, asked).len(), 1);
    assert!(about(&ana, data, asked).is_empty());
}

#[test]
fn an_answer_that_arrived_late_stands_where_a_merge_puts_it() {
    let reg = registry();
    let (mut ana, asked, own) = asked(&reg);
    let main = BranchId::main();
    let mut codex = ana.replica();
    codex.project.switch_branch(own);
    let held = ana.project.log_len();
    ana.project.switch_branch(main);
    let thanks = ana.answer(asked, "Thanks");
    codex.tick();
    codex.answer(asked, "30 mm now.");
    codex.project.receive(&ana.project.log()[held..], codex.reg);

    codex.project.switch_branch(main);
    assert_eq!(
        elsewhere(&codex, asked),
        [(own, "30 mm now.".to_owned(), thanks)]
    );
    codex.project.merge_branch(own, main);
    let merged = ["Wider?", "Thanks", "30 mm now."].map(str::to_owned);
    assert_eq!(codex.texts(), [(1, merged.to_vec())]);
}
