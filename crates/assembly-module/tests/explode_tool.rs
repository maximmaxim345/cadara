//! The Explode dialog without UI: its default direction, the edits it makes and its Accept.

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::{Along, ExplodeStep, ExplosionChange};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::session::{AssemblySession, DraftItem, SessionChange};
use assembly_module::tool::explode::{part_direction, ExplodeBlocker, StepMove, UP};
use assembly_module::tool::ItemTool;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::HoleKind;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::{frame_at, FaceNormal, SnapGeometry};
use module::tool::{Batches, Write};
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::exploded::{apart, id, row, shown, stacked, step, VIEW, X, Y};
use common::{
    assembly_of, assert_near, data_id, drill, edge_at, face_at, instance, post, source_bolt,
    source_cube, source_cylinder, Fixed,
};

/// The dialog on a new exploded view of `parts`, its writes applied to a session.
struct Dialog {
    assembly: Assembly,
    sources: Fixed,
    session: AssemblySession,
}

impl Dialog {
    fn open((assembly, sources): (Assembly, Fixed), parts: &[u128]) -> Self {
        let mut dialog = Self {
            assembly,
            sources,
            session: AssemblySession::default(),
        };
        let parts: Vec<Uuid> = parts.iter().map(|p| id(*p)).collect();
        let built = dialog.built();
        let new = dialog.tool().new_explosion(&parts, Some(&built));
        let step = new.steps[0].id;
        dialog.write(ItemTool::open(DraftItem::Explosion(new), true, false));
        let show = dialog.tool().show_step(step);
        dialog.write(show);
        dialog
    }

    fn tool(&self) -> ItemTool<'_> {
        ItemTool::new(&self.assembly, &self.session)
    }

    fn built(&self) -> BuiltAssembly {
        self.assembly.build(Some(&self.session), &self.sources)
    }

    fn write(&mut self, writes: assembly_module::tool::Writes) {
        for write in writes {
            match write {
                Write::Persistent(tx) => self.assembly.apply(tx),
                Write::Session(change) => self.session.apply(change),
            }
        }
    }

    fn edit(&mut self, edits: Vec<AssemblyTransaction>) {
        let writes = self
            .tool()
            .edit(&mut Batches::<()>::default(), None, edits, None);
        self.write(writes);
    }

    fn pull(&mut self, along: Along, distance: f64) {
        let (edits, step) = self.tool().pull(along, &self.built());
        self.edit(edits);
        let show = self.tool().show_step(step);
        self.write(show);
        let edits = self.tool().edit_step(|s| s.distance = distance);
        self.edit(edits);
    }

    fn distances(&self) -> Vec<f64> {
        let steps = &self.tool().explosion().unwrap().steps;
        steps.iter().map(|s| s.distance).collect()
    }
}

#[test]
fn a_new_view_starts_along_the_joint_of_its_first_part() {
    let dialog = Dialog::open(stacked(JointKind::Rigid, 0.0), &[2]);
    let built = dialog.built();
    let along = |dialog: &Dialog| {
        let step = dialog.tool().open_step().unwrap();
        <[f64; 3]>::from(step.along.direction(&built.places()).unwrap())
    };
    // The upper cube leaves upward, whichever way the joint's axis runs.
    assert_near(along(&dialog), [0.0, 0.0, 1.0]);
    assert_eq!(dialog.tool().open_step().unwrap().along.of, Some(id(2)));
    assert_eq!(dialog.tool().explosion().unwrap().name, "Exploded 1");

    // The lower one leaves the other way.
    let lower = Dialog::open(stacked(JointKind::Rigid, 0.0), &[1]);
    assert_near(along(&lower), [0.0, 0.0, -1.0]);

    // Without a joint it leaves along Z.
    let free = Dialog::open(row(Vec::new()), &[2]);
    assert_eq!(free.tool().open_step().unwrap().along, UP);
}

#[test]
fn picking_the_first_part_brings_its_direction_unless_one_was_chosen() {
    let mut dialog = Dialog::open(stacked(JointKind::Rigid, 0.0), &[]);
    let built = dialog.built();
    let chosen = dialog
        .tool()
        .toggle_step_parts(&[id(2)], Some(&built), true);
    let picked = dialog
        .tool()
        .toggle_step_parts(&[id(2)], Some(&built), false);
    dialog.edit(picked);
    assert_eq!(dialog.tool().open_step().unwrap().along.of, Some(id(2)));
    dialog.edit(chosen);
    assert_eq!(dialog.tool().open_step().unwrap().along, UP);

    let out = dialog
        .tool()
        .toggle_step_parts(&[id(2)], Some(&built), false);
    dialog.edit(out);
    assert!(dialog.tool().open_step().unwrap().instances.is_empty());
}

#[test]
fn pulling_another_arrow_of_a_step_with_a_distance_starts_a_step() {
    let mut dialog = Dialog::open(row(Vec::new()), &[2]);
    assert_eq!(
        dialog.tool().explode_blocker(),
        Some(ExplodeBlocker::Distance)
    );
    // Without a distance the arrow only turns the step.
    dialog.pull(Y, 10.0);
    assert_eq!(dialog.distances(), [10.0]);
    dialog.pull(Y, 20.0);
    assert_eq!(dialog.distances(), [20.0]);
    dialog.pull(X, 5.0);
    assert_eq!(dialog.distances(), [20.0, 5.0]);
    assert_eq!(shown(&dialog.built())[1].1, [7.0, 20.0, 0.0]);
    assert_eq!(dialog.tool().explode_blocker(), None);

    let accept = dialog.tool().accept(None);
    dialog.write(accept);
    assert_eq!(dialog.assembly.explosions().len(), 2);
    assert_eq!(dialog.assembly.explosions()[1].name, "Exploded 2");
}

#[test]
fn steps_without_parts_or_distance_go_on_accept_and_the_last_one_empties() {
    let mut dialog = Dialog::open(row(Vec::new()), &[2]);
    dialog.pull(Y, 10.0);
    for (parts, distance) in [(&[][..], 5.0), (&[3][..], 0.0)] {
        let step = step(50, parts, X, distance);
        let edits = dialog.tool().add_step(ExplodeStep {
            id: Uuid::new_v4(),
            ..step
        });
        dialog.edit(edits);
    }
    let first = dialog.tool().explosion().unwrap().steps[0].id;
    let edits = dialog.tool().without_empty_steps();
    dialog.edit(edits);
    assert_eq!(dialog.distances(), [10.0]);

    let edits = dialog.tool().delete_step(first);
    dialog.edit(edits);
    assert_eq!(dialog.distances(), [0.0]);
    assert_eq!(dialog.tool().explode_blocker(), Some(ExplodeBlocker::Parts));
}

#[test]
fn steps_move_in_the_list() {
    let mut dialog = Dialog::open(row(Vec::new()), &[2]);
    dialog.pull(X, 1.0);
    dialog.pull(Y, 2.0);
    dialog.pull(UP, 3.0);
    let ids: Vec<Uuid> = dialog
        .tool()
        .explosion()
        .unwrap()
        .steps
        .iter()
        .map(|s| s.id)
        .collect();
    let after = |dialog: &Dialog, step: usize, to| {
        let mut dialog = Dialog {
            assembly: dialog.assembly.clone(),
            sources: dialog.sources.clone(),
            session: dialog.session.clone(),
        };
        let edits = dialog.tool().move_step(ids[step], to);
        dialog.edit(edits);
        dialog.distances()
    };
    assert_eq!(after(&dialog, 0, StepMove::Up), [1.0, 2.0, 3.0]);
    assert_eq!(after(&dialog, 0, StepMove::Down), [2.0, 1.0, 3.0]);
    assert_eq!(after(&dialog, 2, StepMove::Up), [1.0, 3.0, 2.0]);
    assert_eq!(after(&dialog, 2, StepMove::Down), [1.0, 2.0, 3.0]);
    assert_eq!(after(&dialog, 2, StepMove::Before(ids[0])), [3.0, 1.0, 2.0]);
    assert_eq!(after(&dialog, 1, StepMove::Before(ids[1])), [1.0, 2.0, 3.0]);
    assert_eq!(after(&dialog, 0, StepMove::Last), [2.0, 3.0, 1.0]);
}

#[test]
fn an_edited_view_accepts_as_the_edits_it_made() {
    let (assembly, sources) = row(vec![step(1, &[2], Y, 10.0)]);
    let mut dialog = Dialog {
        session: apart(Some(id(201))),
        assembly,
        sources,
    };
    let view = dialog.assembly.explosion(VIEW).unwrap().clone();
    dialog.write(ItemTool::open(DraftItem::Explosion(view), false, false));
    for distance in [12.0, 15.0] {
        let edits = dialog.tool().edit_step(|s| s.distance = distance);
        dialog.edit(edits);
    }
    // Meanwhile someone else renames it, which stays beside the new steps.
    dialog.assembly.apply(AssemblyTransaction::EditExplosion {
        id: VIEW,
        change: ExplosionChange::Rename("Lid off".into()),
    });
    let draft = dialog.session.draft.take().unwrap();
    let (draft, fits) = draft.rebased(&dialog.assembly, None);
    assert!(fits);
    assert_eq!(draft.draft.item.explosion().unwrap().name, "Lid off");
    dialog.session.apply(SessionChange::OpenDraft(draft));
    let accept = dialog.tool().accept(None);
    dialog.write(accept);
    let view = dialog.assembly.explosion(VIEW).unwrap();
    assert_eq!(
        (view.name.as_str(), view.steps[0].distance),
        ("Lid off", 15.0)
    );
}

#[test]
fn an_edge_or_face_gives_a_direction() {
    let cube = source_cube();
    let along = |center, face| {
        let reference = if face {
            face_at(&cube, center)
        } else {
            edge_at(&cube, center)
        };
        <[f64; 3]>::from(part_direction(&cube, reference, face).unwrap())
    };
    // A flat face points out of the part, also on the side its plane faces into.
    assert_near(along([0.5, 0.5, 1.0], true), [0.0, 0.0, 1.0]);
    assert_near(along([0.5, 0.5, 0.0], true), [0.0, 0.0, -1.0]);
    assert_near(along([0.0, 0.0, 0.5], false), [0.0, 0.0, 1.0]);

    let cylinder = source_cylinder();
    let round = cylinder
        .shape
        .faces()
        .find(|f| f.revolution_axis().is_some() && f.surface().as_plane().is_none())
        .map(|f| common::reference(&cylinder, &occara::shape::Shape::from_face(&f)))
        .unwrap();
    let axis = part_direction(&cylinder, round, true).unwrap();
    assert_near(axis.into(), [0.0, 0.0, 1.0]);
}

#[test]
fn a_part_joined_by_its_origins_leaves_away_from_the_other() {
    let origin = |part| {
        Some(Box::new(Snap::new(
            id(part),
            SnapGeometry::Origin { axis: WorldAxis::X },
            None,
        )))
    };
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 5.0, false)]);
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(10),
        first: origin(2),
        second: origin(1),
        offset: [0.0, 0.0, 3.0],
        ..Joint::default()
    }));
    let built = assembly.build(None, &Fixed::of(&[(cube, source_cube())]));
    let session = AssemblySession::default();
    let tool = ItemTool::new(&assembly, &session);
    let toward = built.middle(id(2)).unwrap() - built.middle(id(1)).unwrap();
    let way = tool
        .way_out(&built, id(2))
        .unwrap()
        .direction(&built.places());
    assert!(way.unwrap().dot(&toward) > 0.0);
    assert_eq!(tool.way_out(&built, id(7)), None);
}

#[test]
fn a_part_standing_on_the_origin_of_a_base_leaves_away_from_the_base() {
    let origin = |part| {
        Some(Box::new(Snap::new(
            id(part),
            SnapGeometry::Origin { axis: WorldAxis::Z },
            None,
        )))
    };
    // The origins of both cubes lie at the bottom of the lower one.
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 0.0, false)]);
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(10),
        first: origin(2),
        second: origin(1),
        flip: true,
        offset: [0.0, 0.0, 0.5],
        ..Joint::default()
    }));
    let built = assembly.build(None, &Fixed::of(&[(cube, source_cube())]));
    let session = AssemblySession::default();
    let way = ItemTool::new(&assembly, &session)
        .way_out(&built, id(2))
        .unwrap();
    assert_near(
        way.direction(&built.places()).unwrap().into(),
        [0.0, 0.0, 1.0],
    );
}

/// A cylinder of `radius` at (0.5, 0.5) from z 0 to 8 with a bore of `bore` from below up to a
/// flat floor at z 7 and a hole of radius 0.4 on through it.
fn bored(radius: f64, bore: f64) -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    post(&mut source, 1, radius, 8.0);
    let kind = HoleKind::Counterbore {
        diameter: 0.8,
        bore_diameter: 2.0 * bore,
        bore_depth: 7.0,
    };
    drill(&mut source, 3, kind, ExtrudeExtent::ThroughAll);
    Arc::new(source.build())
}

/// The way `source` leaves the grounded `base`, `turned` about X, when a joint holds its `at`
/// on the base's `on`.
fn way_off(
    base: &Arc<BuiltModel>,
    on: SnapGeometry,
    source: &Arc<BuiltModel>,
    at: SnapGeometry,
    turned: f64,
) -> [f64; 3] {
    let (base_data, data) = (data_id(), data_id());
    let mut assembly = Assembly::default();
    let mut placed = instance(1, base_data, 0.0, true);
    placed.placement.rotation_deg = [turned, 0.0, 0.0];
    for instance in [placed, instance(2, data, 30.0, false)] {
        assembly.apply(AssemblyTransaction::AddInstance(instance));
    }
    let snap = |part, at| Some(Box::new(Snap::new(id(part), at, None)));
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(10),
        first: snap(2, at),
        second: snap(1, on),
        ..Joint::default()
    }));
    let sources = Fixed::of(&[(base_data, Arc::clone(base)), (data, Arc::clone(source))]);
    let built = assembly.build(None, &sources);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    let way = ItemTool::new(&assembly, &AssemblySession::default())
        .way_out(&built, id(2))
        .unwrap();
    way.direction(&built.places()).unwrap().into()
}

#[test]
fn a_bolt_in_a_counterbore_leaves_through_its_mouth() {
    let plate = bored(5.0, 1.0);
    let floor = [0.5, 0.5, 7.0];
    let rim = edge_at(&plate, floor);
    let mut seats = vec![
        SnapGeometry::FaceCenter(face_at(&plate, floor)),
        SnapGeometry::CircleCenter(rim.clone()),
    ];
    let ends = plate
        .shape
        .faces()
        .filter(|f| f.revolution_axis().is_some())
        .map(|f| common::reference(&plate, &occara::shape::Shape::from_face(&f)))
        .map(|face| SnapGeometry::CylinderEnd {
            face: Box::new(face),
            rim: rim.clone(),
        });
    let touches = |at: &SnapGeometry| {
        frame_at(&plate.names, &plate.shape, at, None, FaceNormal::Outward).is_ok()
    };
    seats.extend(ends.filter(touches));
    assert_eq!(seats.len(), 3, "one cylinder ends at the rim");

    let bolt = source_bolt();
    let under_head = SnapGeometry::FaceCenter(face_at(&bolt, [0.5, 0.5, 0.0]));
    for seat in seats {
        // The floor lies above the middle of the plate, the mouth of the bore below it.
        let way = way_off(&plate, seat.clone(), &bolt, under_head.clone(), 0.0);
        assert_near(way, [0.0, 0.0, -1.0]);
        let way = way_off(&plate, seat, &bolt, under_head.clone(), 180.0);
        assert_near(way, [0.0, 0.0, 1.0]);
    }
}

#[test]
fn a_board_on_the_floor_of_a_tray_leaves_through_its_opening() {
    let tray = bored(10.0, 9.0);
    let board = source_cube();
    let way = way_off(
        &tray,
        SnapGeometry::FaceCenter(face_at(&tray, [0.5, 0.5, 7.0])),
        &board,
        SnapGeometry::FaceCenter(face_at(&board, [0.5, 0.5, 0.0])),
        180.0,
    );
    assert_near(way, [0.0, 0.0, 1.0]);
}

#[test]
fn a_view_deleted_while_its_dialog_is_open_is_added_again_on_accept() {
    for edited in [false, true] {
        let (assembly, sources) = row(vec![step(1, &[2], Y, 10.0)]);
        let mut dialog = Dialog {
            session: apart(Some(id(201))),
            assembly,
            sources,
        };
        let view = dialog.assembly.explosion(VIEW).unwrap().clone();
        dialog.write(ItemTool::open(DraftItem::Explosion(view), false, false));
        if edited {
            let edits = dialog.tool().edit_step(|s| s.distance = 12.0);
            dialog.edit(edits);
        }
        let expected = dialog.tool().explosion().unwrap().clone();
        dialog
            .assembly
            .apply(AssemblyTransaction::RemoveExplosion(VIEW));

        let accept = dialog.tool().accept(None);
        dialog.write(accept);

        assert_eq!(dialog.assembly.explosions(), [expected]);
    }
}
