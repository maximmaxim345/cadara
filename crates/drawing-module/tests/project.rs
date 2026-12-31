//! A drawing in a project: merged, undone, saved and read by what it shows.

mod common;

use common::{data_id, finite, front, sheet, side};
use drawing_module::{
    Cut, DimensionChange, Direction, Drawing, DrawingModule, DrawingTransaction, GivenTolerance,
    Measures, Quantity, Ray, Shows, Side, Tolerance, View, ViewChange,
};
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use std::collections::BTreeSet;
use uuid::Uuid;

const FRONT: Uuid = Uuid::from_u128(10);

/// The data of a part, of which a drawing knows only the id.
#[derive(Clone, Default, Debug)]
struct Part;

impl module::Module for Part {
    type PersistentData = drawing_module::NoState;
    type PersistentUserData = drawing_module::NoState;
    type SessionData = drawing_module::NoState;
    type SharedData = drawing_module::NoState;

    fn name() -> String {
        "Part".into()
    }

    fn uuid() -> Uuid {
        uuid::uuid!("1c1a4a0c-7bd1-4a3c-8c1c-5a4f1b6a7f10")
    }

    fn version() -> u32 {
        1
    }
}

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    reg.register::<Part>();
    reg.register_references::<DrawingModule>();
    reg
}

fn drawing(project: &Project, id: DataId) -> Drawing {
    let view = project.create_view(&registry()).expect("the log replays");
    let data = view.open_data_by_id::<DrawingModule>(id);
    data.expect("the drawing exists").persistent.clone()
}

fn apply(project: &mut Project, id: DataId, changes: Vec<DrawingTransaction>) {
    let reg = registry();
    let view = project.create_view(&reg).expect("the log replays");
    let mut cb = ChangeBuilder::from(&view);
    let data = view
        .open_data_by_id::<DrawingModule>(id)
        .expect("the drawing exists");
    for change in changes {
        data.apply_persistent(change, &mut cb);
    }
    project
        .apply_changes_in(cb, id, &reg)
        .expect("the changes apply");
}

fn edit(change: ViewChange) -> Vec<DrawingTransaction> {
    vec![DrawingTransaction::EditView { id: FRONT, change }]
}

/// A project with a part and a drawing of it from the front and the right.
fn project() -> (Project, DataId, DataId) {
    let reg = registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<Part>(&mut cb, "/Bracket".try_into().expect("a valid path"))
        .primary;
    let drawing = view
        .create_document::<DrawingModule>(&mut cb, "/Sheet".try_into().expect("a valid path"))
        .primary;
    project
        .apply_changes(cb, &reg)
        .expect("the documents apply");
    let on = Uuid::from_u128(1);
    apply(
        &mut project,
        drawing,
        vec![
            DrawingTransaction::AddSheet(sheet(1)),
            DrawingTransaction::AddView {
                sheet: on,
                view: front(10, part),
            },
            DrawingTransaction::AddView {
                sheet: on,
                view: side(11, 10, Side::Right),
            },
        ],
    );
    (project, part, drawing)
}

/// Both copies after each took what the other wrote.
fn merged(mut a: Project, mut b: Project, id: DataId) -> Drawing {
    let reg = registry();
    a.merge_remote(&b, &reg).expect("the copies merge");
    b.merge_remote(&a, &reg).expect("the copies merge");
    let shown = drawing(&a, id);
    assert_eq!(shown, drawing(&b, id));
    shown
}

#[test]
fn two_people_editing_one_view_both_keep_their_change() {
    let (mut a, part, id) = project();
    let mut b = a.fork_replica(UserId::new());
    let place = [40.0, 60.0].map(finite);
    apply(&mut a, id, edit(ViewChange::SetPlace(place)));
    apply(&mut b, id, edit(ViewChange::SetDirection(Direction::Top)));
    apply(&mut b, id, edit(ViewChange::SetHidden(true)));

    let shown = merged(a, b, id);
    let (_, view) = shown.view(FRONT).expect("the view exists");
    assert!(view.hidden);
    assert_eq!(
        view.shows,
        Shows::Model {
            source: part,
            direction: Direction::Top,
            at: place,
            explosion: None,
            left_out: BTreeSet::new(),
        }
    );
}

#[test]
fn undoing_another_source_brings_its_exploded_view_back() {
    let (mut project, _, id) = project();
    let apart = Some(Uuid::from_u128(70));
    apply(&mut project, id, edit(ViewChange::SetExplosion(apart)));
    let before = drawing(&project, id);
    let other = edit(ViewChange::SetSource(data_id(8)));
    apply(&mut project, id, other);
    assert_eq!(drawing(&project, id).explosion(FRONT), None);
    project.undo_in(id);
    assert_eq!(drawing(&project, id), before);
}

/// The later change counts, so a view can be left with an exploded view its source doesn't have.
#[test]
fn another_source_and_an_exploded_view_picked_at_once_merge_alike() {
    let apart = Some(Uuid::from_u128(70));
    let source = edit(ViewChange::SetSource(data_id(8)));
    let explosion = edit(ViewChange::SetExplosion(apart));
    for (first, later, kept) in [(&source, &explosion, apart), (&explosion, &source, None)] {
        let (mut a, _, id) = project();
        let mut b = a.fork_replica(UserId::new());
        apply(&mut a, id, first.clone());
        apply(&mut b, id, edit(ViewChange::SetHidden(true)));
        apply(&mut b, id, later.clone());
        let shown = merged(a, b, id);
        let seen = shown.seen(FRONT).expect("the view exists");
        assert_eq!(seen.0, data_id(8));
        assert_eq!(shown.explosion(FRONT), kept);
    }
}

#[test]
fn a_view_deleted_by_one_person_takes_the_side_another_added() {
    let (mut a, _, id) = project();
    let mut b = a.fork_replica(UserId::new());
    apply(&mut a, id, vec![DrawingTransaction::RemoveView(FRONT)]);
    let added = DrawingTransaction::AddView {
        sheet: Uuid::from_u128(1),
        view: side(12, 11, Side::Above),
    };
    apply(&mut b, id, vec![added]);
    assert!(merged(a, b, id).sheets()[0].views().is_empty());
}

#[test]
fn undoing_a_deleted_view_brings_its_sides_back() {
    let (mut project, _, id) = project();
    let before = drawing(&project, id);
    apply(
        &mut project,
        id,
        vec![DrawingTransaction::RemoveView(FRONT)],
    );
    assert!(drawing(&project, id).sheets()[0].views().is_empty());
    project.undo_in(id);
    assert_eq!(drawing(&project, id), before);
}

#[test]
fn a_saved_drawing_opens_as_it_was() {
    let (project, _, id) = project();
    let reg = registry();
    let bytes = project.to_bytes(&reg).expect("the project saves");
    let opened = Project::from_bytes(&bytes, &reg).expect("the project opens");
    assert_eq!(drawing(&opened, id), drawing(&project, id));
}

#[test]
fn a_build_that_does_not_know_drawings_refuses_the_project() {
    let (project, ..) = project();
    let bytes = project.to_bytes(&registry()).expect("the project saves");
    let mut older = ModuleRegistry::new();
    older.register::<Part>();
    let error = Project::from_bytes(&bytes, &older).expect_err("the module is unknown");
    assert_eq!(
        error.to_string(),
        "This project was saved by a newer Hinagata. Update Hinagata to open it."
    );
}

#[test]
fn a_part_names_the_drawing_that_shows_it() {
    let (project, part, id) = project();
    let view = project.create_view(&registry()).expect("the log replays");
    assert_eq!(view.users(part).into_iter().collect::<Vec<_>>(), [id]);
}

/// Leaves `part` out of the front view.
fn without(part: Uuid) -> Vec<DrawingTransaction> {
    let shown = false;
    edit(ViewChange::SetPartShown { part, shown })
}

#[test]
fn two_people_leaving_out_a_part_each_leave_out_both() {
    let (mut a, _, id) = project();
    let mut b = a.fork_replica(UserId::new());
    let [one, two] = [70, 71].map(Uuid::from_u128);
    apply(&mut a, id, without(one));
    apply(&mut b, id, without(two));
    let shown = merged(a, b, id);
    assert_eq!(shown.left_out(FRONT), &[one, two].into());
}

#[test]
fn undoing_a_part_left_out_keeps_one_someone_else_left_out_since() {
    let reg = registry();
    let (mut a, _, id) = project();
    let mut b = a.fork_replica(UserId::new());
    let [one, two] = [70, 71].map(Uuid::from_u128);
    apply(&mut a, id, without(one));
    b.merge_remote(&a, &reg).expect("the changes merge");
    apply(&mut b, id, without(two));
    a.undo_in(id);
    let shown = merged(a, b, id);
    assert_eq!(shown.left_out(FRONT), &[two].into());
}

#[test]
fn two_people_keeping_a_part_whole_and_moving_the_line_keep_all_of_it() {
    let (mut a, _, id) = project();
    let section = Uuid::from_u128(20);
    let line = [[10.0, 0.0], [10.0, 50.0]].map(|end| end.map(finite));
    let shows = Shows::Section {
        of: FRONT,
        letter: "A".into(),
        cut: Cut::along(line),
        at: [150.0, 100.0].map(finite),
    };
    let view = View {
        id: section,
        ..View::new(shows)
    };
    let sheet = drawing(&a, id).sheets()[0].id;
    apply(
        &mut a,
        id,
        vec![DrawingTransaction::AddView { sheet, view }],
    );
    let mut b = a.fork_replica(UserId::new());
    let of_section = |change| DrawingTransaction::EditView {
        id: section,
        change,
    };
    let whole = |part| of_section(ViewChange::SetPartWhole { part, whole: true });
    let [one, two] = [70, 71].map(Uuid::from_u128);
    let moved = [[12.0, 0.0], [12.0, 50.0]].map(|end| end.map(finite));
    let line = of_section(ViewChange::SetCutLine(moved));
    apply(&mut a, id, vec![whole(one), line]);
    apply(&mut b, id, vec![whole(two)]);
    let shown = merged(a, b, id);
    let (_, view) = shown.view(section).expect("the section stays");
    let (_, cut) = view.section().expect("it is a section");
    assert_eq!((cut.line, &cut.whole), (moved, &[one, two].into()));
}

#[test]
fn a_tolerance_never_counts_for_what_someone_else_made_it_measure() {
    let (mut a, _, id) = project();
    let on = common::dimension(100, 10);
    let add = DrawingTransaction::AddDimension(Box::new(on.clone()));
    apply(&mut a, id, vec![add]);
    let base = a.fork_replica(UserId::new());
    let edit = |change| vec![DrawingTransaction::EditDimension { id: on.id, change }];
    let angle = Measures::Angle {
        from: common::edge(1),
        to: common::edge(2),
        rays: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|way| Ray::Toward(way.map(finite))),
    };
    for (measures, off) in [
        (angle, Tolerance::Symmetric(finite(0.1))),
        (
            Measures::Radius(common::edge(1)),
            Tolerance::Symmetric(finite(0.1)),
        ),
        (
            Measures::Radius(common::edge(1)),
            Tolerance::Fit("H7".into()),
        ),
    ] {
        let mut a = base.fork_replica(UserId::new());
        let mut b = base.fork_replica(UserId::new());
        let measures = DimensionChange::SetMeasures(Box::new(measures));
        apply(&mut a, id, edit(measures));
        let given = GivenTolerance {
            on: Quantity::Size,
            off,
        };
        apply(&mut b, id, edit(DimensionChange::SetTolerance(Some(given))));
        let shown = merged(a, b, id);
        let shown = shown.dimension(on.id).expect("both keep it");
        assert_eq!(shown.applied_tolerance(), None, "{:?}", shown.measures);
    }
}
