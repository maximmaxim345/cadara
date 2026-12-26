//! Comments on the app's own kinds through the core crates: what a save, a reload, a `.cadara`
//! archive, a copy of the document and an older build do with them, and that they build nothing
//! (`docs/specs/comments.md` sections 2 and 3).

#[path = "common/outside_tool.rs"]
mod outside_tool;

use annotations::{
    annotations, annotations_id, lost_with, open_counts, plan_change_in, threads_about,
    Annotations, AnnotationsChange, AssemblyPins, Comment, PartPins, Pin, PinState, Siblings,
    Target,
};
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::{move_to_own_document, new_inline_part, AssemblyModule};
use model_cache::ModelCache;
use modeling_module::placement::Placement;
use modeling_module::session_data::{Rollback, ShownSession};
use modeling_module::ModelingModule;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use outside_tool::{archive, bracket, built, deepen, open, DEEPENED};
use project::fixed::{ANNOTATIONS, ANNOTATIONS_MODULE};
use project::{BranchId, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

const THREAD: Uuid = Uuid::from_u128(1000);

fn document_of(project: &Project, part: DataId) -> DocumentId {
    let view = project.create_view(&modules::registry()).unwrap();
    view.owner_of(part).unwrap()
}

fn comments(project: &Project, document: DocumentId) -> Annotations {
    let view = project.create_view(&modules::registry()).unwrap();
    annotations(&view, document).cloned().unwrap_or_default()
}

fn write(project: &mut Project, document: DocumentId, change: AnnotationsChange) {
    annotations::write_change(project, &modules::registry(), document, change).unwrap();
}

fn comment(project: &Project, text: &str) -> Comment {
    Comment::new(project.user(), 1_766_500_000_000, text.into())
}

/// The bracket of the outside tool with a comment on the top of its Extrude, 10 mm up.
fn commented() -> (Project, DocumentId, DataId) {
    let (mut project, part) = bracket();
    let document = document_of(&project, part);
    let at = [55.0, 6.0, 10.0];
    let model = built(&project, part);
    let point = Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])));
    let top = model
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| face.distance(&point).is_some_and(|d| d.value < 1e-6))
        .unwrap();
    let on = Box::new(model.names.reference(&top, &model.shape).unwrap());
    let comment = comment(&project, "Too thin for an M6 screw");
    let pin = Pin {
        data: part,
        on: Target::Item {
            instance: None,
            on,
            at,
            numbered: Siblings::default(),
            holes: Siblings::default(),
            copies: Vec::new(),
        },
    };
    write(
        &mut project,
        document,
        AnnotationsChange::AddThread {
            thread: THREAD,
            pin,
            comment,
        },
    );
    (project, document, part)
}

/// How high the comment of `document` sits on its face.
fn height(project: &Project, document: DocumentId) -> f64 {
    let view = project.create_view(&modules::registry()).unwrap();
    let pin = &annotations(&view, document)
        .unwrap()
        .thread(THREAD)
        .unwrap()
        .pin;
    let part = view.open_data_by_id::<ModelingModule>(pin.data).unwrap();
    let model = built(project, pin.data);
    let shown = ShownSession {
        draft: None,
        rollback: Rollback::End,
        hidden_parts: &BTreeSet::new(),
        handle_drag: false,
    };
    match PartPins::new(part.persistent, &model, shown).state(pin) {
        PinState::Found { at } => at[2],
        other => panic!("{other:?}"),
    }
}

#[test]
fn comments_survive_a_reload_and_a_cadara_archive() {
    let (project, document, _) = commented();
    let reg = modules::registry();
    let saved = comments(&project, document);
    assert_eq!(saved.threads().count(), 1);
    let reloaded = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    let imported = open(&archive(&project));
    for project in [reloaded, imported] {
        assert_eq!(comments(&project, document), saved);
        assert_eq!(
            annotations_id(&project.create_view(&reg).unwrap(), document),
            Some(project.fixed_id(Some(document), ANNOTATIONS))
        );
    }
}

#[test]
fn a_copy_of_the_document_has_the_comments_pinned_to_its_own_part() {
    let (mut project, document, part) = commented();
    let reg = modules::registry();
    let copy = project
        .duplicate_document(document, "/Bracket (2)".try_into().unwrap(), &reg)
        .unwrap();
    let view = project.create_view(&reg).unwrap();
    assert_eq!(
        annotations_id(&view, copy),
        Some(project.fixed_id(Some(copy), ANNOTATIONS))
    );
    let copied = comments(&project, copy);
    let thread = copied.thread(THREAD).unwrap();
    assert_eq!(thread.pin.data, view.open_document(copy).unwrap().primary());

    deepen(&mut project, part);
    assert!((height(&project, document) - DEEPENED).abs() < 1e-6);
    assert!((height(&project, copy) - 10.0).abs() < 1e-6);
    write(&mut project, copy, thread.resolve());
    assert!(!comments(&project, document)
        .thread(THREAD)
        .unwrap()
        .is_resolved());
}

/// Applies `plan` to a fresh view of `project`.
fn change<T>(project: &mut Project, plan: impl FnOnce(&ProjectView, &mut ChangeBuilder) -> T) -> T {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = plan(&view, &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    planned
}

/// Starts a thread on the whole of `data`, saved in `document`.
fn post(project: &mut Project, document: DocumentId, data: DataId, text: &str) {
    let thread = AnnotationsChange::AddThread {
        thread: Uuid::new_v4(),
        pin: Pin {
            data,
            on: Target::Whole,
        },
        comment: comment(project, text),
    };
    write(project, document, thread);
}

/// The number, the data and the text of each comment `document` shows.
fn shown(project: &Project, document: DocumentId) -> Vec<(usize, DataId, String)> {
    comments(project, document)
        .threads()
        .map(|(number, thread)| (number, thread.pin.data, thread.comments[0].text.clone()))
        .collect()
}

#[test]
fn a_copy_leaves_out_the_comments_on_a_part_that_moved_to_its_own_document() {
    let mut project = Project::new();
    let (document, table) = change(&mut project, |view, cb| {
        let table = view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap());
        (table.id, table.primary)
    });
    let [leg, top] = [(); 2].map(|()| {
        change(&mut project, |view, cb| {
            new_inline_part(view, cb, table, Placement::default()).unwrap()
        })
    });
    post(&mut project, document, leg, "Print it");
    post(&mut project, document, table, "Which bolts?");
    post(&mut project, document, top, "Oak");
    change(&mut project, |view, cb| {
        move_to_own_document(view, cb, table, leg).unwrap()
    });
    let kept = [
        (1, leg, "Print it".to_string()),
        (2, table, "Which bolts?".to_string()),
        (3, top, "Oak".to_string()),
    ];
    assert_eq!(shown(&project, document), kept);

    let reg = modules::registry();
    let copy = project
        .duplicate_document(document, "/Table (2)".try_into().unwrap(), &reg)
        .unwrap();
    let view = project.create_view(&reg).unwrap();
    let copied_document = view.open_document(copy).unwrap();
    let copied_table = copied_document.primary();
    let copied_top = copied_document
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap()
        .id;
    assert_eq!(
        shown(&project, copy),
        [
            (2, copied_table, "Which bolts?".to_string()),
            (3, copied_top, "Oak".to_string()),
        ]
    );
    assert_eq!(shown(&project, document), kept, "the original keeps all");
    post(&mut project, copy, copied_table, "Which wood?");
    assert_eq!(shown(&project, copy)[2].0, 4);
}

/// An Assembly placing the bracket twice, 100 mm apart, with a comment on the top of the second one,
/// and that placement.
fn commented_assembly() -> (Project, DocumentId, Uuid) {
    let (mut project, part) = bracket();
    let (document, table) = change(&mut project, |view, cb| {
        let table = view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap());
        (table.id, table.primary)
    });
    let second = Uuid::from_u128(2);
    for (id, x) in [(Uuid::from_u128(1), 0.0), (second, 100.0)] {
        change(&mut project, |view, cb| {
            let table = view.open_data_by_id::<AssemblyModule>(table).unwrap();
            let instance = Instance {
                id,
                source: part,
                target: InstanceTarget::Whole,
                name: String::new(),
                number: table.persistent.next_number(part),
                placement: Placement {
                    translation: [x, 0.0, 0.0],
                    ..Placement::default()
                },
                grounded: false,
                expressions: Default::default(),
                overrides: Default::default(),
                flexible: None,
                origin: None,
            };
            table.apply_persistent(table.persistent.add_instance(instance), cb);
        });
    }
    let at = [155.0, 6.0, 10.0];
    let model = built(&project, table);
    let point = Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])));
    let top = model
        .shape
        .faces()
        .map(|face| Shape::from_face(&face))
        .find(|face| face.distance(&point).is_some_and(|d| d.value < 1e-6))
        .unwrap();
    let on = model.names.reference(&top, &model.shape).unwrap();
    let view = project.create_view(&modules::registry()).unwrap();
    let pin = annotations::pin_on_part(&view, table, &model, &on, at).unwrap();
    let comment = comment(&project, "Too thin for an M6 screw");
    let thread = AnnotationsChange::AddThread {
        thread: THREAD,
        pin,
        comment,
    };
    write(&mut project, document, thread);
    (project, document, second)
}

/// Where the comment of the Assembly `document` sits.
fn on_placed(project: &Project, document: DocumentId) -> PinState {
    let view = project.create_view(&modules::registry()).unwrap();
    let comments = annotations(&view, document).unwrap();
    let pin = &comments.thread(THREAD).unwrap().pin;
    let model = built(project, pin.data);
    let pins = std::iter::once((THREAD, pin));
    AssemblyPins::default().look_up(&view, pin.data, &model, true, pins)[&THREAD]
}

#[track_caller]
fn assert_sits_at(state: PinState, at: [f64; 3]) {
    let PinState::Found { at: found } = state else {
        panic!("{state:?}")
    };
    let close = found.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(close, "{found:?}");
}

/// Changes the Assembly `document` by `transaction`.
fn change_assembly(project: &mut Project, document: DocumentId, transaction: AssemblyTransaction) {
    change(project, |view, cb| {
        let table = view.open_document(document).unwrap().primary();
        let table = view.open_data_by_id::<AssemblyModule>(table).unwrap();
        table.apply_persistent(transaction, cb);
    });
}

#[test]
fn a_copy_of_an_assembly_has_the_comment_on_its_own_placed_part() {
    let (mut project, document, second) = commented_assembly();
    let there = [155.0, 6.0, 10.0];
    assert_sits_at(on_placed(&project, document), there);
    let copy = project
        .duplicate_document(
            document,
            "/Table (2)".try_into().unwrap(),
            &modules::registry(),
        )
        .unwrap();
    assert_sits_at(on_placed(&project, copy), there);
    let remove = AssemblyTransaction::RemoveInstance(second);
    change_assembly(&mut project, document, remove);
    assert_eq!(on_placed(&project, document), PinState::PartGone);
    assert_sits_at(on_placed(&project, copy), there);
}

#[test]
fn a_comment_merged_onto_a_part_the_other_branch_deleted_says_so() {
    let (mut project, document, second) = commented_assembly();
    let reg = modules::registry();
    let main = project.current_branch();
    let branch = BranchId::new();
    project.merge_branch(main, branch);
    let remove = AssemblyTransaction::RemoveInstance(second);
    change_assembly(&mut project, document, remove);
    project.switch_branch(branch);
    let answer = AnnotationsChange::Answer {
        thread: THREAD,
        comment: comment(&project, "8 mm now"),
    };
    write(&mut project, document, answer);
    assert_sits_at(on_placed(&project, document), [155.0, 6.0, 10.0]);
    project.switch_branch(main);
    project.merge_branch(branch, main);
    assert_eq!(on_placed(&project, document), PinState::PartGone);
    let merged = comments(&project, document);
    assert_eq!(merged.thread(THREAD).unwrap().comments.len(), 2);
    let view = project.create_view(&reg).unwrap();
    assert!(view.reports().is_empty(), "{:?}", view.reports());
}

/// The number, the document and the text of each comment about `data`.
fn about(project: &Project, data: DataId) -> Vec<(usize, Option<DocumentId>, String)> {
    let view = project.create_view(&modules::registry()).unwrap();
    threads_about(&view, data)
        .into_iter()
        .map(|listed| {
            let text = listed.thread.comments[0].text.clone();
            (listed.number, view.owner_of(listed.saved_in), text)
        })
        .collect()
}

#[test]
fn a_part_moved_to_its_own_document_is_followed_by_its_comments() {
    let mut project = Project::new();
    let (document, table) = change(&mut project, |view, cb| {
        let table = view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap());
        (table.id, table.primary)
    });
    let leg = change(&mut project, |view, cb| {
        new_inline_part(view, cb, table, Placement::default()).unwrap()
    });
    post(&mut project, document, table, "Which bolts?");
    post(&mut project, document, leg, "Print it");
    post(&mut project, document, leg, "In PETG");
    let moved = change(&mut project, |view, cb| {
        move_to_own_document(view, cb, table, leg).unwrap()
    });
    let kept = [
        (2, Some(document), "Print it".to_string()),
        (3, Some(document), "In PETG".to_string()),
    ];
    assert_eq!(about(&project, leg), kept);
    post(&mut project, moved, leg, "Done");
    let new = (4, Some(moved), "Done".to_string());
    assert_eq!(about(&project, leg)[2], new);

    let view = project.create_view(&modules::registry()).unwrap();
    assert_eq!(open_counts(&view).get(&leg), Some(&3));
    assert_eq!(lost_with(&view, &[document]), [(leg, 2)]);
    assert_eq!(lost_with(&view, &[document, moved]), []);
    assert_eq!(lost_with(&view, &[moved]), []);

    // A deleted comment keeps its number, so the later one keeps its own.
    let last = threads_about(&view, leg)[1].thread;
    let delete = AnnotationsChange::DeleteComment {
        thread: last.id,
        comment: last.comments[0].id,
    };
    write(&mut project, document, delete);
    assert_eq!(about(&project, leg), [kept[0].clone(), new.clone()]);

    project
        .duplicate_document(
            document,
            "/Table (2)".try_into().unwrap(),
            &modules::registry(),
        )
        .unwrap();
    let kept = [kept[0].clone(), new];
    assert_eq!(about(&project, leg), kept, "the copy counts for none");

    change(&mut project, |view, cb| {
        view.open_document(document).unwrap().delete(cb);
    });
    let left = (1, Some(moved), "Done".to_string());
    assert_eq!(about(&project, leg), [left], "it counts from 1 again");
}

#[test]
fn comments_written_after_a_move_stay_when_the_move_is_undone() {
    let mut project = Project::new();
    let reg = modules::registry();
    let (document, table) = change(&mut project, |view, cb| {
        let table = view.create_document::<AssemblyModule>(cb, "/Table".try_into().unwrap());
        (table.id, table.primary)
    });
    let leg = change(&mut project, |view, cb| {
        new_inline_part(view, cb, table, Placement::default()).unwrap()
    });
    post(&mut project, document, table, "Which bolts?");
    post(&mut project, document, leg, "Print it");
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let moved = move_to_own_document(&view, &mut cb, table, leg).unwrap();
    project.apply_changes_in(cb, table, &reg).unwrap();
    post(&mut project, moved, leg, "Done");
    let print = (2, Some(document), "Print it".to_string());
    let done = |document| (3, document, "Done".to_string());
    assert_eq!(about(&project, leg), [print.clone(), done(Some(moved))]);

    project.undo_in(table);
    let view = project.create_view(&reg).unwrap();
    assert!(view.open_document(moved).is_none());
    assert_eq!(about(&project, leg), [print.clone(), done(None)]);
    assert_eq!(open_counts(&view).get(&leg), Some(&2));
    project.redo_in(table);
    assert_eq!(about(&project, leg)[1].1, Some(moved));
    project.undo_in(table);

    let listed = threads_about(&view, leg)[1];
    let answer = AnnotationsChange::Answer {
        thread: listed.thread.id,
        comment: comment(&project, "In PETG"),
    };
    let planned = plan_change_in(&view, listed.saved_in, answer).unwrap();
    assert!(planned.ensure.is_none(), "its data is there");
    project
        .apply_changes_in(planned.changes, planned.data, &reg)
        .unwrap();
    let mut project = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    assert_eq!(threads_about(&view, leg)[1].thread.comments.len(), 2);

    // Moved again it has a document of its own once more, with comments of its own.
    let moved = change(&mut project, |view, cb| {
        move_to_own_document(view, cb, table, leg).unwrap()
    });
    assert_eq!(about(&project, leg), [print.clone(), done(None)]);
    post(&mut project, moved, leg, "Painted");
    let painted = (3, Some(moved), "Painted".to_string());
    let last = (4, None, "Done".to_string());
    assert_eq!(about(&project, leg), [print, painted, last]);
}

/// The registry of a build from before comments.
fn older() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<assembly_module::AssemblyModule>();
    render_setup::register(&mut reg);
    reg
}

#[test]
fn a_build_without_comments_refuses_a_project_holding_one_and_reads_every_other() {
    let reg = modules::registry();
    let (without, _) = bracket();
    let bytes = without.to_bytes(&reg).unwrap();
    assert_eq!(
        bytes,
        without.to_bytes(&older()).unwrap(),
        "a project without comments saves as before"
    );
    assert!(Project::from_bytes(&bytes, &older()).is_ok());

    let (project, ..) = commented();
    let refused = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &older()).unwrap_err();
    assert!(
        matches!(
            refused,
            project::FromBytesError::Version(project::VersionError::Unknown(module))
                if module == ANNOTATIONS_MODULE
        ),
        "{refused:?}"
    );
}

#[test]
fn writing_comments_builds_nothing_and_marks_nothing_on_the_timeline() {
    let (mut project, part) = bracket();
    let document = document_of(&project, part);
    let reg = modules::registry();
    let cache = ModelCache::new(modules::kinds());
    let model = |project: &Project| {
        let view = Arc::new(project.create_view(&reg).unwrap());
        cache.built(&view, part).unwrap()
    };
    let before = model(&project);
    let marks = project.history(&reg).unwrap().marks(part).len();
    let whole = Pin {
        data: part,
        on: Target::Whole,
    };
    let first = comment(&project, "Which screw is this for?");
    let answer = comment(&project, "M6");
    let changes = [
        AnnotationsChange::AddThread {
            thread: THREAD,
            pin: whole.clone(),
            comment: first.clone(),
        },
        AnnotationsChange::Answer {
            thread: THREAD,
            comment: answer.clone(),
        },
        AnnotationsChange::EditText {
            thread: THREAD,
            comment: answer.id,
            text: "M6, 20 mm long".into(),
        },
        AnnotationsChange::SetPin {
            thread: THREAD,
            pin: whole,
        },
        AnnotationsChange::Resolve {
            thread: THREAD,
            settles: BTreeSet::from([first.id, answer.id]),
        },
        AnnotationsChange::Reopen { thread: THREAD },
        AnnotationsChange::DeleteComment {
            thread: THREAD,
            comment: answer.id,
        },
    ];
    for change in changes {
        let what = format!("{change:?}");
        write(&mut project, document, change);
        assert!(Arc::ptr_eq(&model(&project), &before), "{what} built it");
        assert_eq!(
            project.history(&reg).unwrap().marks(part).len(),
            marks,
            "{what}"
        );
    }
}

#[test]
fn every_baseline_but_the_one_saved_with_comments_opens_without_any() {
    let reg = modules::registry();
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cadara/tests/data/baselines"
    );
    let mut opened = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "cadara") {
            continue;
        }
        let unpacked = storage::files::unarchive_project(&std::fs::read(&path).unwrap()).unwrap();
        let project = Project::from_bytes(&unpacked.project_file, &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let commented = view
            .data_ids()
            .filter(|id| view.module_of(*id) == Some(ANNOTATIONS_MODULE))
            .count();
        let with_comments = path.file_stem().is_some_and(|stem| stem == "comments");
        // A part, the assembly and the copy of the part.
        assert_eq!(commented, if with_comments { 3 } else { 0 }, "{path:?}");
        opened += 1;
    }
    assert!(opened > 0, "no baseline found");
}
