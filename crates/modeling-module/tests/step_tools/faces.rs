//! The steps on picked faces: Offset face, Move face, Delete face, Thicken, Draft, Lid, Thread and
//! Gear.

use super::common::dialog::Dialog;
use super::common::fillets::{cube, rounded_cube};
use super::common::threads::{rod, walls};
use super::{face_at, started};
use modeling_module::operation::delete_face::DeleteFace;
use modeling_module::operation::draft::DraftFaces;
use modeling_module::operation::gear::{Gear, GearCenter};
use modeling_module::operation::lid::Lid;
use modeling_module::operation::move_face::{MoveFace, MoveFaceKind};
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::thicken::Thicken;
use modeling_module::operation::thread_step::{ByHand, ThreadKind, ThreadLength, ThreadStep};
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::faces::{bring_faces, faces_of};
use modeling_module::tool::inputs::StepInput;
use modeling_module::tool::kind::Only;
use modeling_module::tool::{draft, gear, lid, move_face, offset_face, thicken, thread};

const TOP: [f64; 3] = [5.0, 5.0, 10.0];

#[test]
fn a_new_distance_stays_within_the_bends_it_would_close() {
    let model = rod(4.0, 30.0).build();
    let [wall] = walls(&model, true).try_into().expect("a rod has one wall");
    let mut offset = started(None, Some(200.0), |from| {
        let mut new = OffsetFace::default();
        offset_face::start(&mut new, from);
        new
    });
    assert_eq!(offset.offset, 10.0);
    offset.offset = -10.0;
    offset.faces = vec![wall.clone()];
    offset_face::size_to_faces(&mut offset, &model);
    assert!((offset.offset + 2.0).abs() < 1e-9);

    let accepted = Thicken {
        thickness: 6.0,
        ..Thicken::default()
    };
    let new = |accepted| {
        started(accepted, Some(200.0), |from| {
            let mut new = Thicken::default();
            thicken::start(&mut new, from);
            thicken::set_inside(&mut new, true);
            new.faces = vec![wall.clone()];
            thicken::size_to_faces(&mut new, &model, from.last);
            new.thickness
        })
    };
    assert!((new(None) + 2.0).abs() < 1e-9);
    assert_eq!(new(Some(ModelingOperation::Thicken(accepted))), -6.0);
}

#[test]
fn a_new_lid_is_like_the_last_one_without_its_rim() {
    let accepted = Lid {
        rim: Some(face_at(&cube(), TOP)),
        thickness: 7.0,
        ..Lid::default()
    };
    let new = started(
        Some(ModelingOperation::Lid(accepted.clone())),
        None,
        |from| {
            let mut new = Lid::default();
            lid::start(&mut new, from);
            new
        },
    );
    assert_eq!(
        new,
        Lid {
            rim: None,
            ..accepted
        }
    );
}

#[test]
fn moved_faces_start_along_the_first_one_until_the_user_picks_an_axis() {
    let part = cube();
    let model = part.build();
    let [top, side] = [TOP, [5.0, 0.0, 5.0]].map(|at| face_at(&part, at));
    let mut dialog = Dialog::open(&part, ModelingOperation::MoveFace(MoveFace::default()));
    let mut moved = MoveFace {
        faces: vec![top.clone()],
        ..MoveFace::default()
    };
    move_face::start_direction(&mut moved, &model, None, &[]);
    let up = moved.axis.clone();
    assert_eq!(up, Some(model.start_direction(&top)));
    moved.faces = vec![side.clone()];
    move_face::start_direction(&mut moved, &model, None, std::slice::from_ref(&top));
    assert_eq!(moved.axis, Some(model.start_direction(&side)));

    move_face::set_kind(&mut moved, MoveFaceKind::Turn, &model, None);
    assert_eq!(moved.axis, None, "it is no axis to turn around");
    dialog.edit(|operation| *operation = ModelingOperation::MoveFace(moved.clone()));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick the edge or axis to turn the faces around.")
    );

    let chosen = Axis::world(WorldAxis::X);
    moved.axis = Some(chosen.clone());
    move_face::set_kind(&mut moved, MoveFaceKind::Along, &model, Some(&chosen));
    move_face::start_direction(&mut moved, &model, Some(&chosen), &[side]);
    assert_eq!(moved.axis, Some(chosen));
    dialog.edit(|operation| *operation = ModelingOperation::MoveFace(moved));
    assert_eq!(dialog.refusal(), None);
}

#[test]
fn an_offset_brings_the_faces_that_run_smoothly_into_a_picked_one() {
    let part = rounded_cube();
    let model = part.build();
    let side = face_at(&part, [3.0, 10.0, 5.0]);
    let picked = |operation: &mut ModelingOperation, single| {
        StepInput::of(operation, false)[0].take(operation, vec![side.clone()]);
        bring_faces(&model, single, None, operation)
    };
    let mut offset = ModelingOperation::OffsetFace(OffsetFace::default());
    assert!(picked(&mut offset, true));
    assert_eq!(faces_of(&offset).len(), 3, "both sides and the round one");
    let before = offset.clone();
    StepInput::OffsetFace(Only).take(&mut offset, faces_of(&before)[1..].to_vec());
    assert!(bring_faces(&model, true, Some(&before), &mut offset));
    assert_eq!(faces_of(&offset), []);

    let mut deleted = ModelingOperation::DeleteFace(DeleteFace::default());
    assert!(!picked(&mut deleted, true));
    assert_eq!(faces_of(&deleted), [side]);
}

#[test]
fn another_neutral_plane_starts_without_flip() {
    let mut tilted = DraftFaces::default();
    draft::take_neutral(&mut tilted, SketchPlane::World(Plane::XY));
    tilted.flipped = true;
    draft::take_neutral(&mut tilted, SketchPlane::World(Plane::XY));
    assert!(tilted.flipped);
    draft::take_neutral(&mut tilted, SketchPlane::World(Plane::XZ));
    assert!(!tilted.flipped);
}

#[test]
fn a_thread_fits_the_wall_it_is_cut_into_but_for_what_was_chosen() {
    let model = rod(5.0, 30.0).build();
    let mut cut = ThreadStep {
        faces: walls(&model, true),
        ..ThreadStep::default()
    };
    started(None, None, |from| {
        thread::fit(&mut cut, &model, ByHand::default(), from.last);
        assert_eq!((cut.kind, cut.diameter), (ThreadKind::Screw, 10.0));

        let wall = model.round_wall(&cut.faces[0]);
        let mut by_hand = ByHand::default();
        let lid = ThreadKind::JarLid;
        let fitted = thread::set_kind(&mut cut, lid, wall, &mut by_hand, from.last);
        assert_eq!((cut.kind, cut.play), (lid, lid.usual_play()));
        assert_eq!(fitted.len(), 4);
        assert!(by_hand.kind && !by_hand.size);
        thread::fit(&mut cut, &model, by_hand, from.last);
        assert_eq!(cut.kind, lid, "the kind chosen by hand stays");
    });

    let typed = ThreadLength::Distance { length: 4.0 };
    thread::set_whole_face(&mut cut, true, Some(typed));
    assert_eq!(cut.length, ThreadLength::WholeFace);
    thread::set_whole_face(&mut cut, false, Some(typed));
    thread::set_whole_face(&mut cut, false, None);
    assert_eq!(cut.length, typed);
}

#[test]
fn a_gear_stays_on_a_center_picked_again() {
    let part = cube();
    let top = GearCenter::Face(face_at(&part, TOP));
    let mut placed = Gear::default();
    gear::take_center(&mut placed, top.clone());
    let on_top = placed.clone();
    gear::take_center(&mut placed, top.clone());
    assert_eq!(placed, on_top);
    let below = GearCenter::Face(face_at(&part, [5.0, 5.0, 0.0]));
    assert!(gear::same_center(&top, &top) && !gear::same_center(&top, &below));
    assert!(!gear::same_center(&top, &GearCenter::Origin));
    let mut operation = ModelingOperation::Gear(placed);
    StepInput::Gear(Only).clear(&mut operation);
    assert_eq!(operation, ModelingOperation::Gear(Gear::default()));
}
