//! An Extrude whose picked face or end face an earlier step split into pieces.

use modeling_module::operation::extrude::{Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::hole::Hole;
use modeling_module::operation::sketch::{Plane, Point2D, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ExtentError, ProfileError, StepWarning};
use modeling_module::topo::name::{RefSelector, TopoRef};
use module::DataSection;
use occara::shape::{Shape, SurfaceType};

mod common;
use common::split::{
    assert_silent, assert_volumes, at, block, cut, cut_box, disc, extrude, id, only_warning, tops,
    volumes, widen, CUT, PICKING, SECOND_CUT,
};
use common::{add, assert_names_in_messages_follow, rect_sketch};

const ROD: u128 = 50;

/// Extrudes `faces` by 5 as the step with the pick.
fn extrude_faces(pd: &mut PersistentData, faces: Vec<TopoRef>) {
    let step = Extrude {
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        faces,
        ..Extrude::default()
    };
    add(pd, PICKING, ModelingOperation::Extrude(step));
}

/// The box with its whole top extruded by 5.
fn raised() -> PersistentData {
    let mut pd = block();
    let top = tops(&pd.build());
    extrude_faces(&mut pd, top);
    pd
}

fn accept(pd: &mut PersistentData, warning: StepWarning) {
    assert!(!warning.accept.is_empty(), "Looks right ends the warning");
    warning.accept.into_iter().for_each(|tx| pd.apply(tx));
}

/// The round side faces of the model.
fn sides(built: &BuiltModel) -> Vec<TopoRef> {
    built
        .shape
        .faces()
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Cylinder { .. })))
        .filter_map(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .collect()
}

/// A rod of 6 by 3 from x `from` on to the whole round side of the disc, with the notches or cuts of `split` made since.
fn rod(from: f64, split: impl Fn(&mut PersistentData)) -> PersistentData {
    rod_at(from, (-3.0, 3.0), split)
}

/// [`rod`] from y `low` to `high`.
fn rod_at(
    from: f64,
    (low, high): (f64, f64),
    split: impl Fn(&mut PersistentData),
) -> PersistentData {
    let mut pd = disc();
    let side = sides(&pd.build()).remove(0);
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::YZ)),
        distance: from,
    };
    let profile = rect_sketch(plane, 50_000, (low, 3.0), (high, 6.0));
    add(&mut pd, ROD, ModelingOperation::Sketch(profile));
    let extent = ExtrudeExtent::UpToFace(Box::new(side));
    add(&mut pd, PICKING, extrude(ROD, extent, ExtrudeMode::Add));
    split(&mut pd);
    pd
}

fn in_two(pd: &mut PersistentData) {
    cut(pd, CUT, (5.0, 10.0), None);
}

/// Notches at x `from` to `to` through the rim on both ends, which leave one body with its side in two pieces.
fn notched(from: f64, to: f64) -> impl Fn(&mut PersistentData) {
    move |pd| {
        cut_box(pd, CUT, (from, 12.0), (to, 40.0), None);
        cut_box(pd, SECOND_CUT, (from, -40.0), (to, -12.0), None);
    }
}

fn picking(pd: &PersistentData) -> &Extrude {
    let step = pd.steps().iter().find(|s| s.id == id(PICKING)).unwrap();
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("the step is an Extrude");
    };
    extrude
}

fn change(pd: &mut PersistentData, change: ExtrudeChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(PICKING),
        change: ModelingChange::Extrude(change),
    });
}

#[test]
fn a_cut_through_the_picked_face_warns_of_the_half_left_out() {
    let mut pd = raised();
    assert_volumes(&pd.build(), &[90000.0]);
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let built = pd.build();
    assert_volumes(&built, &[20000.0, 41250.0]);
    let warning = only_warning(&built, ProfileError::MissingFace);
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, and its piece on Part 2 is left out. Pick that piece to extrude it too."
    );
    assert_names_in_messages_follow(&pd);
    accept(&mut pd, warning);
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[20000.0, 41250.0]);
    widen(&mut pd, 60.0);
    assert_silent(&pd.build());
}

#[test]
fn picking_the_other_half_extrudes_it_and_ends_the_warning() {
    let mut pd = raised();
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let mut before = block();
    cut(&mut before, CUT, (5.0, 20.0), None);
    let mut faces = picking(&pd).faces.clone();
    faces.push(tops(&before.build()).remove(0));
    change(&mut pd, ExtrudeChange::SetFaces(faces));
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[20000.0, 55000.0]);
}

#[test]
fn a_slot_through_the_picked_face_extrudes_both_pieces() {
    let mut pd = raised();
    cut(&mut pd, CUT, (5.0, 20.0), Some(8.0));
    let built = pd.build();
    assert_volumes(&built, &[80250.0]);
    let warning = only_warning(&built, ProfileError::MissingFace);
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, so its 2 pieces are extruded. Check them."
    );
    accept(&mut pd, warning);
    assert_eq!(picking(&pd).faces.len(), 2);
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[80250.0]);
}

#[test]
fn a_piece_picked_after_the_split_does_not_warn() {
    for (depth, pick) in [(None, 0), (None, 1), (Some(8.0), 0), (Some(8.0), 1)] {
        let mut pd = block();
        cut(&mut pd, CUT, (5.0, 20.0), depth);
        let top = tops(&pd.build()).remove(pick);
        extrude_faces(&mut pd, vec![top]);
        assert_silent(&pd.build());
        widen(&mut pd, 60.0);
        assert_silent(&pd.build());
    }
}

#[test]
fn an_extrude_that_fails_does_not_say_what_it_left_out() {
    let mut pd = raised();
    cut(&mut pd, CUT, (5.0, 20.0), None);
    change(
        &mut pd,
        ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth: 0.0 }),
    );
    let built = pd.build();
    assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

/// A post of 10 by 10 from 40 above the ground down to the plane of the box's whole top.
fn post(ends_on_plane: bool) -> PersistentData {
    let mut pd = block();
    let top = tops(&pd.build()).remove(0);
    let profile = rect_sketch(at(40.0), 50_000, (-40.0, 0.0), (-30.0, 10.0));
    add(&mut pd, ROD, ModelingOperation::Sketch(profile));
    let step = Extrude {
        sketch_id: id(ROD),
        extent: ExtrudeExtent::UpToFace(Box::new(top)),
        picked_mode: Some(ExtrudeMode::Add),
        ends_on_plane,
        ..Extrude::default()
    };
    add(&mut pd, PICKING, ModelingOperation::Extrude(step));
    pd
}

#[test]
fn a_flat_end_face_in_pieces_still_gives_its_plane() {
    for ends_on_plane in [true, false] {
        for (depth, expected) in [(None, vec![15000.0, 43750.0]), (Some(8.0), vec![64000.0])] {
            let mut pd = post(ends_on_plane);
            assert_volumes(&pd.build(), &[70000.0]);
            cut(&mut pd, CUT, (5.0, 20.0), depth);
            let built = pd.build();
            assert_silent(&built);
            assert_volumes(&built, &expected);
        }
    }
}

/// The volume of the whole model, which only the length of the rod changes.
fn volume(built: &BuiltModel) -> f64 {
    volumes(built).iter().sum()
}

#[test]
fn a_rod_that_passes_the_near_half_of_a_round_end_face_warns() {
    let mut pd = rod(-60.0, in_two);
    let built = pd.build();
    let through = volume(&built);
    let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
    assert_eq!(
        warning.message,
        "An earlier step split the end face, and this passes its nearer piece and ends on the farther one. Pick the nearer piece to end there."
    );
    let mut nearer = pd.clone();
    accept(&mut pd, warning);
    let rod = pd.steps().iter().find(|step| step.id == id(PICKING));
    let Some(ModelingOperation::Extrude(rod)) = rod.map(|step| &step.operation) else {
        panic!("the step is an extrude");
    };
    let ExtrudeExtent::UpToFace(end) = &rod.extent else {
        panic!("it ends on a face, not {:?}", rod.extent);
    };
    assert!(matches!(end.selector, RefSelector::Near(_)));
    let built = pd.build();
    assert_silent(&built);
    assert!((volume(&built) - through).abs() < 1e-6);

    let mut disc = disc();
    in_two(&mut disc);
    let left = sides(&disc.build())
        .into_iter()
        .find(|side| side.fingerprint.centroid[0] < 0.0)
        .expect("the disc has a left half");
    let extent = ExtrudeExtent::UpToFace(Box::new(left));
    change(&mut nearer, ExtrudeChange::SetExtent(extent));
    let built = nearer.build();
    assert_silent(&built);
    assert!(volume(&built) < through - 1.0);
}

#[test]
fn a_rod_that_meets_its_piece_first_does_not_warn() {
    assert_silent(&rod(60.0, in_two).build());
}

#[test]
fn a_rod_that_misses_its_piece_ends_on_the_one_it_meets() {
    let mut pd = rod_at(-60.0, (12.0, 16.0), |pd| {
        cut(pd, CUT, (15.0, 17.0), None);
    });
    let built = pd.build();
    let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
    assert_eq!(
        warning.message,
        "An earlier step split the end face, so this ends on its piece on Part 2. Check it."
    );
    assert_names_in_messages_follow(&pd);
    accept(&mut pd, warning);
    let kept = pd.build();
    assert_silent(&kept);
    assert!((volume(&kept) - volume(&built)).abs() < 1e-6);
}

#[test]
fn a_notched_round_end_face_still_ends_the_rod() {
    let added_whole = volume(&rod(-60.0, |_| {}).build()) - volume(&disc().build());
    for from in [-60.0, 60.0] {
        for (low, high) in [(-2.0, 2.0), (10.0, 13.0), (-13.0, -10.0)] {
            let mut pd = rod(from, notched(low, high));
            let built = pd.build();
            let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
            assert_eq!(
                warning.message,
                "An earlier step split the end face, so this ends on one of its pieces. Check it."
            );
            let mut disc = disc();
            notched(low, high)(&mut disc);
            let added = volume(&built) - volume(&disc.build());
            assert!((added - added_whole).abs() < 1e-3, "{added} {added_whole}");
            accept(&mut pd, warning);
            let kept = pd.build();
            assert_silent(&kept);
            assert!((volume(&kept) - volume(&built)).abs() < 1e-6);
        }
    }
}

const BAR: u128 = 60;

/// A bar of 20 by the width `low` to `high` and 3 high at the height of the rod, from x `from` on.
fn bar(pd: &mut PersistentData, base: u128, from: f64, (low, high): (f64, f64)) {
    let profile = rect_sketch(at(3.0), base * 1000, (from, low), (from + 20.0, high));
    add(pd, base, ModelingOperation::Sketch(profile));
    let extent = ExtrudeExtent::Blind { depth: 3.0 };
    add(pd, base + 1, extrude(base, extent, ExtrudeMode::Add));
}

/// Extrudes the end faces of the bars at x 40 left or right of the disc up to its whole round side, with `split` made since.
fn bars_to_the_disc(
    bars: [(f64, (f64, f64)); 2],
    split: impl Fn(&mut PersistentData),
) -> PersistentData {
    let mut pd = disc();
    for (base, (from, width)) in (BAR..).step_by(2).zip(bars) {
        bar(&mut pd, base, from, width);
    }
    let built = pd.build();
    let ends: Vec<TopoRef> = built
        .shape
        .faces()
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .filter_map(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .filter(|r| (r.fingerprint.centroid[0].abs() - 40.0).abs() < 1e-9)
        .collect();
    assert_eq!(ends.len(), 2);
    let step = Extrude {
        extent: ExtrudeExtent::UpToFace(Box::new(sides(&built).remove(0))),
        picked_mode: Some(ExtrudeMode::NewBody),
        faces: ends,
        ..Extrude::default()
    };
    add(&mut pd, PICKING, ModelingOperation::Extrude(step));
    assert_silent(&pd.build());
    split(&mut pd);
    pd
}

#[test]
fn faces_that_end_on_different_pieces_get_one_warning_without_looks_right() {
    let two = |pd: &mut PersistentData| cut(pd, CUT, (15.0, 17.0), None);
    let left = [(-60.0, (-3.0, 3.0)), (-60.0, (12.0, 16.0))];
    let both_sides = [(-60.0, (-3.0, 3.0)), (40.0, (-3.0, 3.0))];
    for pd in [
        bars_to_the_disc(left, two),
        bars_to_the_disc(both_sides, notched(-2.0, 2.0)),
    ] {
        let warning = only_warning(
            &pd.build(),
            ProfileError::Extent(ExtentError::MissingEndFace),
        );
        assert_eq!(
            warning.message,
            "An earlier step split the end face, so this ends on 2 of its pieces. Check it."
        );
        assert_eq!(warning.accept, []);
    }
}

#[test]
fn faces_that_end_on_the_same_piece_keep_looks_right() {
    let both_sides = [(-60.0, (-3.0, 3.0)), (40.0, (-3.0, 3.0))];
    let mut pd = bars_to_the_disc(both_sides, |pd| cut(pd, CUT, (15.0, 17.0), None));
    let built = pd.build();
    let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
    assert_eq!(
        warning.message,
        "An earlier step split the end face, and part of this passes its nearer piece and ends on the farther one. Pick the nearer piece to end there."
    );
    accept(&mut pd, warning);
    let kept = pd.build();
    assert_silent(&kept);
    assert!((volume(&kept) - volume(&built)).abs() < 1e-6);
}

#[test]
fn a_part_that_holds_every_piece_is_not_named() {
    let both_sides = [(-60.0, (-3.0, 3.0)), (40.0, (-3.0, 3.0))];
    let mut pd = bars_to_the_disc(both_sides, notched(-2.0, 2.0));
    let one = match &pd.steps().last().expect("the extrude is last").operation {
        ModelingOperation::Extrude(e) => e.faces[..1].to_vec(),
        _ => unreachable!("the extrude is last"),
    };
    change(&mut pd, ExtrudeChange::SetFaces(one));
    let built = pd.build();
    let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
    assert_eq!(
        warning.message,
        "An earlier step split the end face, so this ends on one of its pieces. Check it."
    );
}

/// A channel cut from x `from` inside the disc to the whole round side, which a cut drawn from the right to the left splits since.
fn channel(from: f64) -> PersistentData {
    let mut pd = rod(from, |_| {});
    let subtract = ExtrudeChange::SetMode(Some(ExtrudeMode::Subtract));
    change(&mut pd, subtract);
    assert_silent(&pd.build());
    cut(&mut pd, CUT, (10.0, 5.0), None);
    pd
}

#[test]
fn a_channel_that_turns_round_says_so() {
    let mut whole = disc();
    cut(&mut whole, CUT, (10.0, 5.0), None);
    let whole = whole.build();
    let right = volumes(&whole)[0];
    let other = sides(&whole)
        .into_iter()
        .find(|side| side.fingerprint.centroid[0] > 0.0)
        .expect("the disc has a right half");
    for from in [0.0, -2.0] {
        let mut pd = channel(from);
        let built = pd.build();
        assert!((volumes(&built)[0] - right).abs() < 1e-3, "it runs left");
        let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
        assert_eq!(
            warning.message,
            "An earlier step split the end face, so this now runs the other way. Pick the other piece to turn it back."
        );
        let mut turned = pd.clone();
        let extent = ExtrudeExtent::UpToFace(Box::new(other.clone()));
        change(&mut turned, ExtrudeChange::SetExtent(extent));
        let back = turned.build();
        assert_silent(&back);
        assert!(volumes(&back)[0] < right - 1.0, "it runs right again");

        accept(&mut pd, warning);
        let kept = pd.build();
        assert_silent(&kept);
        assert!((volume(&kept) - volume(&built)).abs() < 1e-6);
    }
}

#[test]
fn a_piece_the_tool_only_touches_is_not_one_it_ends_on() {
    let mut pd = rod_at(-12.0, (-16.0, 0.0), notched(-2.0, 2.0));
    let subtract = ExtrudeChange::SetMode(Some(ExtrudeMode::Subtract));
    change(&mut pd, subtract);
    let built = pd.build();
    let warning = only_warning(&built, ProfileError::Extent(ExtentError::MissingEndFace));
    assert_eq!(
        warning.message,
        "An earlier step split the end face, so this ends on one of its pieces. Check it."
    );
    accept(&mut pd, warning);
    let kept = pd.build();
    assert_silent(&kept);
    assert!((volume(&kept) - volume(&built)).abs() < 1e-6);
}

#[test]
fn a_hole_saved_without_a_drill_ends_on_the_plane_of_a_face_in_pieces() {
    let mut pd = block();
    let hole = Hole {
        plane: SketchPlane::World(Plane::XY),
        centers: vec![Point2D::new(-30.0, 0.0)],
        extent: ExtrudeExtent::UpToFace(Box::new(tops(&pd.build()).remove(0))),
        ..Hole::new(4.0)
    };
    add(
        &mut pd,
        PICKING,
        ModelingOperation::Hole(Hole {
            drill: None,
            ..hole
        }),
    );
    let bore = std::f64::consts::PI * 4.0 * 15.0;
    assert_volumes(&pd.build(), &[67500.0 - bore]);
    cut(&mut pd, CUT, (5.0, 20.0), Some(8.0));
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[61500.0 - bore]);
}
