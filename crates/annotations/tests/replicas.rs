//! Two users on two replicas of one project exchanging comments (`docs/specs/comments.md`
//! section 3), each ending the same in both orders of delivery.

mod common;

use common::{project, registry, Writer};
use project::fixed::{ANNOTATIONS, ANNOTATIONS_MODULE};
use project::BranchId;

/// Both take each other's entries and end with the same comments.
fn exchange(a: &mut Writer<'_>, b: &mut Writer<'_>) {
    let (from_a, from_b) = (a.project.log().to_vec(), b.project.log().to_vec());
    a.project.receive(&from_b, a.reg);
    b.project.receive(&from_a, b.reg);
    assert_eq!(a.comments(), b.comments());
}

/// Runs `check` with what Ana writes landing before and after what Ben writes.
fn in_both_orders(check: impl Fn(Writer<'_>, &dyn Fn(&mut Writer<'_>, &mut Writer<'_>))) {
    let reg = registry();
    for ana_later in [false, true] {
        let (project, document, data) = project(&reg);
        let ana = Writer {
            reg: &reg,
            project,
            document,
            data,
        };
        check(ana, &|ana, ben| {
            if ana_later {
                ana.tick();
            } else {
                ben.tick();
            }
        });
    }
}

#[test]
fn two_first_comments_written_offline_end_in_one_list() {
    in_both_orders(|mut ana, order| {
        let mut ben = ana.replica();
        order(&mut ana, &mut ben);
        ana.post("From Ana");
        ben.post("From Ben");
        exchange(&mut ana, &mut ben);
        let mut texts: Vec<String> = ana.texts().into_iter().flat_map(|(_, t)| t).collect();
        texts.sort();
        assert_eq!(texts, ["From Ana", "From Ben"]);
        let numbers: Vec<usize> = ana.texts().iter().map(|(number, _)| *number).collect();
        assert_eq!(numbers, [1, 2]);

        let view = ana.project.create_view(ana.reg).unwrap();
        let document = view.open_document(ana.document).unwrap();
        let lists: Vec<_> = document
            .data()
            .iter()
            .filter(|d| view.module_of(**d) == Some(ANNOTATIONS_MODULE))
            .collect();
        assert_eq!(
            lists,
            [&ana.project.fixed_id(Some(ana.document), ANNOTATIONS)]
        );
        assert!(view.reports().is_empty(), "{:?}", view.reports());
    });
}

#[test]
fn an_answer_the_resolver_had_not_seen_leaves_the_thread_open() {
    in_both_orders(|mut ana, order| {
        let thread = ana.post("Too thin");
        let mut ben = ana.replica();
        order(&mut ana, &mut ben);
        ana.answer(thread, "Also on the other side");
        ben.resolve(thread);
        assert!(ben.is_resolved(thread));
        exchange(&mut ana, &mut ben);
        assert!(!ana.is_resolved(thread));
        ben.resolve(thread);
        exchange(&mut ana, &mut ben);
        assert!(ana.is_resolved(thread));
    });
}

#[test]
fn two_resolves_settle_what_either_writer_saw() {
    in_both_orders(|mut ana, order| {
        let thread = ana.post("Too thin");
        let mut ben = ana.replica();
        order(&mut ana, &mut ben);
        ana.answer(thread, "8 mm now");
        ana.resolve(thread);
        ben.resolve(thread);
        exchange(&mut ana, &mut ben);
        assert!(ana.is_resolved(thread));
    });
}

#[test]
fn an_answer_survives_deleting_the_comment_above_it() {
    in_both_orders(|mut ana, order| {
        let thread = ana.post("Too thin");
        let comment = ana.first(thread);
        let mut ben = ana.replica();
        order(&mut ana, &mut ben);
        ana.delete(thread, comment);
        assert!(ana.texts().is_empty());
        ben.answer(thread, "8 mm now");
        exchange(&mut ana, &mut ben);
        assert_eq!(
            ben.texts(),
            [(1, vec![String::new(), "8 mm now".to_owned()])]
        );
    });
}

#[test]
fn a_comment_deleted_on_one_device_and_edited_on_another_stays_deleted() {
    in_both_orders(|mut ana, order| {
        let thread = ana.post("Too thin");
        let comment = ana.first(thread);
        let mut phone = ana.replica();
        order(&mut ana, &mut phone);
        ana.delete(thread, comment);
        phone.write(annotations::AnnotationsChange::EditText {
            thread,
            comment,
            text: "Too thin here".into(),
        });
        exchange(&mut ana, &mut phone);
        let left = ana.comments().thread(thread).unwrap().comments[0].clone();
        assert!(left.deleted && left.text.is_empty(), "{left:?}");
    });
}

#[test]
fn a_merged_branch_brings_its_comments_along() {
    let reg = registry();
    let (project, document, data) = project(&reg);
    let mut ana = Writer {
        reg: &reg,
        project,
        document,
        data,
    };
    let main = ana.project.current_branch();
    let thread = ana.post("On main");
    let branch = BranchId::new();
    ana.project.merge_branch(main, branch);
    ana.project.switch_branch(branch);
    ana.answer(thread, "On the branch");
    ana.post("Only there");

    ana.project.switch_branch(main);
    ana.post("Meanwhile on main");
    assert_eq!(ana.texts().len(), 2, "the branch keeps its comments");
    ana.project.merge_branch(branch, main);
    let mut texts: Vec<Vec<String>> = ana.texts().into_iter().map(|(_, t)| t).collect();
    texts.sort();
    assert_eq!(
        texts,
        [
            vec!["Meanwhile on main"],
            vec!["On main", "On the branch"],
            vec!["Only there"]
        ]
    );
}
