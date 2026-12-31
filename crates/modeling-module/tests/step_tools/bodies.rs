//! The steps on whole bodies: Pattern, Combine, Move, Scale and Split.

use super::common::dialog::Dialog;
use super::common::{self, fillets};
use super::face_at;
use modeling_module::body::BodyId;
use modeling_module::operation::combine::Combine;
use modeling_module::operation::move_body::{AlignPick, AlignTo, MoveBody};
use modeling_module::operation::pattern::{AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::snap::SnapGeometry;
use modeling_module::tool::pattern::{self, PatternInput, PatternKind, PatternObjects};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::{combine, move_body, scale, split};
use uuid::Uuid;

/// Two cubes 1 wide, 3 mm apart.
fn two_cubes() -> (PersistentData, [BodyId; 2]) {
    let mut part = PersistentData::default();
    common::cube(&mut part, 0.0, 1);
    common::cube(&mut part, 3.0, 3);
    let bodies = part.build().bodies;
    let [first, second] = bodies.as_slice() else {
        panic!("two bodies");
    };
    let ids = [first.id.clone(), second.id.clone()];
    (part, ids)
}

#[test]
fn a_body_kept_by_a_combine_is_none_of_the_others() {
    let (part, [first, second]) = two_cubes();
    let mut held = Combine {
        tools: vec![first.clone(), second.clone()],
        ..Combine::default()
    };
    combine::take_target(&mut held, second.clone(), &part.build());
    assert_eq!((held.target, held.tools), (Some(second), vec![first]));
}

#[test]
fn a_step_on_bodies_starts_with_the_only_one() {
    let alone = fillets::cube().build();
    let body = alone.bodies[0].id.clone();
    let mut new = (MoveBody::default(), Scale::default(), Split::default());
    let start = |new: &mut (MoveBody, Scale, Split), model| {
        move_body::start(&mut new.0, model);
        scale::start(&mut new.1, model);
        split::start(&mut new.2, model);
    };
    start(&mut new, Some(&alone));
    assert_eq!(new.0.body.as_ref(), Some(&body));
    assert!((0..3).all(|i| (new.0.pivot[i] - 5.0).abs() < 1e-6));
    assert_eq!(
        (new.1.bodies, new.2.bodies),
        (vec![body.clone()], vec![body])
    );

    let (part, _) = two_cubes();
    let two = part.build();
    for model in [None, Some(&two)] {
        let mut new = (MoveBody::default(), Scale::default(), Split::default());
        start(&mut new, model);
        assert_eq!(
            new,
            (MoveBody::default(), Scale::default(), Split::default())
        );
    }
}

#[test]
fn an_align_moves_the_body_its_from_lies_on() {
    let part = fillets::cube();
    let model = part.build();
    let mut moved = MoveBody::default();
    assert!(move_body::set_aligned(&mut moved, true));
    assert!(!move_body::set_aligned(&mut moved, true));
    let bottom = SnapGeometry::FaceCenter(face_at(&part, [5.0, 5.0, 0.0]));
    let from = AlignPick::new(bottom, None, &model.names, &model.shape);
    move_body::take_from(&mut moved, from, &model);
    assert_eq!(moved.body.as_ref(), Some(&model.bodies[0].id));
    let mut dialog = Dialog::open(&part, ModelingOperation::Move(moved));
    assert_eq!(
        dialog.refusal().as_deref(),
        Some("Pick where it goes: a face, a round edge or a plane.")
    );
    dialog.edit(|operation| {
        if let ModelingOperation::Move(moved) = operation {
            let to = AlignTo::Plane(SketchPlane::World(Plane::XY));
            move_body::take_to(moved, to, &model);
        }
    });
    assert_eq!(dialog.refusal(), None);
}

#[test]
fn a_scale_keeps_its_vertex_and_a_split_forgets_an_offset() {
    let part = fillets::cube();
    let corner = face_at(&part, [5.0, 5.0, 10.0]);
    let mut scaled = Scale::default();
    scale::take_vertex(&mut scaled, corner);
    let held = scaled.clone();
    scale::set_center(&mut scaled, &ScaleCenter::Vertex(None));
    assert_eq!(scaled, held);
    scale::set_center(&mut scaled, &ScaleCenter::Origin);
    assert_eq!(scaled.center, ScaleCenter::Origin);

    let mut cut = Split::default();
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XZ)),
        distance: 4.0,
    };
    split::take_plane(&mut cut, plane);
    assert_eq!(cut.tool, Some(SplitTool::World(Plane::XZ)));
}

#[test]
fn a_pattern_keeps_what_it_copies_as_its_type_changes() {
    let part = fillets::cube();
    let model = part.build();
    let steps = [1, 2, 7].map(Uuid::from_u128);
    let mut copies = pattern::circular(PatternSource::Features(vec![steps[1]]));
    pattern::take_features(&mut copies, steps.to_vec());
    assert_eq!(copies.source_steps(), [steps[1], steps[0], steps[2]]);

    let source = copies.source().clone();
    let linear = pattern::linear(
        PatternSource::default(),
        part.steps(),
        &common::Stopped(web_time::Instant::now()),
        Rounding::Millimeters,
    );
    pattern::set_kind(&mut copies, PatternKind::Linear, linear.clone());
    assert_eq!(copies.source(), &source);
    let Pattern::Linear { count, spacing, .. } = &copies else {
        panic!("it is linear now");
    };
    assert_eq!((*count, *spacing > 10.0), (3, true));

    let direction = AxisRef::World(WorldAxis::Y);
    pattern::take_axis(&mut copies, PatternInput::Direction, direction, &model);
    let held = copies.clone();
    pattern::take_axis(
        &mut copies,
        PatternInput::Axis,
        AxisRef::World(WorldAxis::Z),
        &model,
    );
    assert_eq!(copies, held, "a linear pattern has no axis");
    pattern::set_kind(&mut copies, PatternKind::Linear, linear);
    assert_eq!(copies, held, "the same type keeps its direction");

    assert!(pattern::set_objects(&mut copies, PatternObjects::Bodies));
    assert_eq!(pattern::missing(&copies), Some(PatternInput::Bodies));
    assert!(!pattern::set_objects(&mut copies, PatternObjects::Bodies));
}
