//! Writing, answering, resolving and deleting comments on one replica
//! (`docs/specs/comments.md` sections 2 and 3).

mod common;

use annotations::{
    Annotations, AnnotationsChange, Comment, Pin, Siblings, Target, WriteCommentError,
};
use common::{project, registry, Writer};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{ChangeBuilder, ModuleRegistry};
use std::collections::BTreeSet;
use uuid::Uuid;

fn writer(reg: &ModuleRegistry) -> Writer<'_> {
    let (project, document, data) = project(reg);
    Writer {
        reg,
        project,
        document,
        data,
    }
}

#[test]
fn an_answer_opens_a_resolved_thread_and_deleting_it_settles_the_thread_again() {
    let reg = registry();
    let mut ana = writer(&reg);
    let thread = ana.post("Too thin for an M6 screw");
    assert!(!ana.is_resolved(thread));
    ana.resolve(thread);
    assert!(ana.is_resolved(thread));
    let answer = ana.answer(thread, "Still too thin");
    assert!(!ana.is_resolved(thread));
    ana.delete(thread, answer);
    assert!(ana.is_resolved(thread));
    ana.write(AnnotationsChange::Reopen { thread });
    assert!(!ana.is_resolved(thread));
}

#[test]
fn a_thread_has_the_words_of_everyone_who_wrote_in_it_until_they_delete_them() {
    let reg = registry();
    let mut ana = writer(&reg);
    let thread = ana.post("Too thin");
    let mut ben = ana.replica();
    let (by_ana, by_ben) = (ana.project.user(), ben.project.user());
    let has = |ben: &Writer<'_>, user| ben.comments().thread(thread).unwrap().has_words_of(user);
    assert!(has(&ben, by_ana) && !has(&ben, by_ben));
    let answer = ben.answer(thread, "8 mm now");
    assert!(has(&ben, by_ana) && has(&ben, by_ben));
    ben.delete(thread, answer);
    assert!(!has(&ben, by_ben));
}

#[test]
fn a_deleted_comment_keeps_its_place_and_a_thread_without_others_goes_with_its_number() {
    let reg = registry();
    let mut ana = writer(&reg);
    let (first, second) = (ana.post("One"), ana.post("Two"));
    ana.answer(second, "Answer");
    ana.delete(first, ana.first(first));
    ana.delete(second, ana.first(second));
    ana.post("Three");
    assert_eq!(
        ana.texts(),
        [
            (2, vec![String::new(), "Answer".to_owned()]),
            (3, vec!["Three".to_owned()])
        ]
    );
}

#[test]
fn an_edit_marks_its_comment_and_leaves_a_deleted_one_deleted() {
    let reg = registry();
    let mut ana = writer(&reg);
    let thread = ana.post("Too thni");
    let comment = ana.first(thread);
    let edit = |text: &str| AnnotationsChange::EditText {
        thread,
        comment,
        text: text.into(),
    };
    ana.write(edit("Too thin"));
    let written = ana.comments().thread(thread).unwrap().comments[0].clone();
    assert_eq!((written.text.as_str(), written.edited), ("Too thin", true));
    ana.delete(thread, comment);
    ana.write(edit("Back again"));
    let gone = ana.comments().thread(thread).unwrap().comments[0].clone();
    assert!(gone.deleted && gone.text.is_empty(), "{gone:?}");
}

#[test]
fn undo_of_the_design_never_reaches_a_comment_and_a_comment_keeps_its_redo() {
    let reg = registry();
    let mut ana = writer(&reg);
    let step = |ana: &mut Writer<'_>, name: &str| {
        let view = ana.project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<ModelingModule>(ana.data)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::RenameParameter {
                    from: name.into(),
                    to: name.into(),
                },
                &mut cb,
            );
        ana.project.apply_changes_in(cb, ana.data, &reg).unwrap();
    };
    step(&mut ana, "a");
    ana.tick();
    let thread = ana.post("First");
    ana.project.undo_in(ana.data);
    assert!(ana.project.can_redo_in(ana.data));
    ana.answer(thread, "Second");
    ana.resolve(thread);
    assert!(
        ana.project.can_redo_in(ana.data),
        "posting keeps the design's Redo"
    );
    assert!(!ana.project.can_undo_in(ana.data));
    ana.project.undo_in(ana.data);
    ana.project.undo();
    assert_eq!(
        ana.texts(),
        [(1, vec!["First".to_owned(), "Second".to_owned()])]
    );
}

fn face(at: [f64; 3], radius: f64, other: [f64; 3]) -> Target {
    Target::Item {
        instance: None,
        on: Box::new(TopoRef {
            name: TopoName {
                step: Uuid::from_u128(1),
                kind: SubshapeKind::Face,
                tag: NameTag::FilletFace,
                parents: vec![],
            },
            selector: RefSelector::Single,
            fingerprint: Fingerprint {
                centroid: [0.0; 3],
                size: 1.0,
                geometry: GeometryKey::Sphere { radius },
            },
            adjacency: vec![],
        }),
        at,
        numbered: Siblings::Middles(vec![other]),
        holes: Siblings::Middles(vec![[1.0; 3]]),
        copies: vec![3],
    }
}

#[test]
fn what_a_file_could_not_hold_and_blank_text_are_refused() {
    let reg = registry();
    let mut ana = writer(&reg);
    let add = |text: &str, on: Target| AnnotationsChange::AddThread {
        thread: Uuid::new_v4(),
        pin: Pin { data: ana.data, on },
        comment: Comment::new(ana.project.user(), 1, text.into()),
    };
    let blank = add(" \n", Target::Whole);
    let endless = [
        face([0.0, f64::NAN, 0.0], 1.0, [2.0; 3]),
        face([0.0; 3], f64::NAN, [2.0; 3]),
        face([0.0; 3], 1.0, [2.0, 2.0, f64::INFINITY]),
    ]
    .map(|on| add("Here", on));
    let elsewhere = AnnotationsChange::Reopen {
        thread: Uuid::new_v4(),
    };
    let entries = ana.project.log_len();
    let mut refused = |change| {
        annotations::write_change(&mut ana.project, &reg, ana.document, change).unwrap_err()
    };
    assert!(matches!(refused(blank.clone()), WriteCommentError::Blank));
    for endless in &endless {
        let refused = refused(endless.clone());
        assert!(matches!(refused, WriteCommentError::NotFinite));
    }
    assert!(matches!(
        refused(elsewhere),
        WriteCommentError::UnknownThread
    ));
    assert_eq!(ana.project.log_len(), entries, "a refusal writes nothing");

    let mut data = Annotations::default();
    data.apply(blank);
    for endless in endless {
        data.apply(endless);
    }
    assert_eq!(
        data,
        Annotations::default(),
        "nor does replay take them from a peer"
    );
}

#[test]
fn the_design_never_sees_a_comment() {
    let reg = registry();
    let mut ana = writer(&reg);
    let design = |ana: &Writer<'_>| -> PersistentData {
        let view = ana.project.create_view(&reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(ana.data).unwrap();
        part.persistent.clone()
    };
    let before = design(&ana);
    let thread = ana.post("Here");
    ana.write(AnnotationsChange::SetPin {
        thread,
        pin: Pin {
            data: ana.data,
            on: face([1.0, 2.0, 3.0], 1.0, [2.0; 3]),
        },
    });
    ana.write(AnnotationsChange::Resolve {
        thread,
        settles: BTreeSet::new(),
    });
    assert_eq!(design(&ana), before);
    let view = ana.project.create_view(&reg).unwrap();
    assert_eq!(
        view.open_document(ana.document).unwrap().primary(),
        ana.data
    );
    assert!(view
        .references(annotations::annotations_id(&view, ana.document).unwrap())
        .is_empty());
}
