mod common;
use common::{add, drum, plates, rect_sketch};
use modeling_module::body::{BodyId, PartId};
use modeling_module::inputs::{NoProject, ProjectInputs};
use modeling_module::operation::coil::{Coil, CoilSection, CoilSize};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::move_body::MoveBody;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData, Reorder};
use modeling_module::placement::Placement;
use modeling_module::session_data::Rollback;
use modeling_module::step_error::{CombineError, MoveError, WalkError};
use modeling_module::topo::name::{NameTag, TopoName};
use module::DataSection;
use occara::geom::{Direction, Point, Transformation};
use occara::shape::{Edge, Shape, Wire};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

const COMBINE: u128 = 20;

/// A box from `min` to `max` on XY extruded `depth` up as a new body, built from steps `base` and `base + 1`.
fn block(pd: &mut PersistentData, base: u128, min: (f64, f64), max: (f64, f64), depth: f64) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(rect_sketch(
            SketchPlane::World(Plane::XY),
            base * 100,
            min,
            max,
        )),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth },
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// The id of the body of `built` whose lowest corner lies at `x`, `y`.
fn body_at(built: &BuiltModel, x: f64, y: f64) -> BodyId {
    built
        .bodies
        .iter()
        .find(|b| {
            b.shape
                .bounding_box()
                .is_some_and(|(min, _)| (min[0] - x).abs() < 1e-3 && (min[1] - y).abs() < 1e-3)
        })
        .expect("a body starts there")
        .id
        .clone()
}

/// A 2 mm cube at the origin as steps 1 and 2 and a block from (1, 1) to (3, 3), 3 mm tall, as steps 3 and 4.
fn two_blocks() -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (2.0, 2.0), 2.0);
    block(&mut pd, 3, (1.0, 1.0), (3.0, 3.0), 3.0);
    pd
}

/// Adds the Combine of the body at the origin with the one at (1, 1).
fn combine(pd: &mut PersistentData, mode: CombineMode, keep_tools: bool) -> (BodyId, BodyId) {
    let built = pd.build();
    let (target, tool) = (body_at(&built, 0.0, 0.0), body_at(&built, 1.0, 1.0));
    add(
        pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(target.clone()),
            tools: vec![tool.clone()],
            mode,
            keep_tools,
            gap: 0.0,
        }),
    );
    (target, tool)
}

fn volume(built: &BuiltModel) -> f64 {
    built.bodies.iter().map(|b| b.shape.volume()).sum()
}

fn set_depth(pd: &mut PersistentData, step: u128, depth: f64) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
    });
}

/// The name of every face and edge of `built` with where it lies, sorted.
fn names(built: &BuiltModel) -> Vec<(TopoName, [i64; 6])> {
    let mut names: Vec<(TopoName, [i64; 6])> = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(built.shape.edges().map(|e| Shape::from_edge(&e)))
        .map(|sub| {
            let name = built
                .names
                .name_of(&sub)
                .expect("every subshape is named")
                .clone();
            let (min, max) = sub.bounding_box().expect("every subshape has bounds");
            let at =
                [min[0], min[1], min[2], max[0], max[1], max[2]].map(|v| (v * 1e4).round() as i64);
            (name, at)
        })
        .collect();
    names.sort();
    names
}

/// A 4 by 4 by 1 target at the origin and two taller blocks over it that share x from 1 to 2.
fn overlapping_tools() -> PersistentData {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (4.0, 4.0), 1.0);
    block(&mut pd, 3, (-1.0, -1.0), (2.0, 5.0), 2.0);
    block(&mut pd, 5, (1.0, -2.0), (5.0, 6.0), 3.0);
    pd
}

/// Adds the Combine of the target of [`overlapping_tools`] with its blocks in `order`.
fn combine_overlapping(
    pd: &mut PersistentData,
    mode: CombineMode,
    keep_tools: bool,
    order: [usize; 2],
) {
    let built = pd.build();
    let tools = [body_at(&built, -1.0, -1.0), body_at(&built, 1.0, -2.0)];
    add(
        pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(body_at(&built, 0.0, 0.0)),
            tools: order.iter().map(|&i| tools[i].clone()).collect(),
            mode,
            keep_tools,
            gap: 0.0,
        }),
    );
}

#[test]
fn modes_join_cut_and_intersect_the_target() {
    let built = |mode| {
        let mut pd = two_blocks();
        combine(&mut pd, mode, false);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert_eq!(built.bodies.len(), 1);
        volume(&built)
    };
    let (join, cut, intersect) = (
        built(CombineMode::Join),
        built(CombineMode::Cut),
        built(CombineMode::Intersect),
    );
    // The cube holds 8, the block 12, and they share a 1 by 1 by 2 corner.
    assert!((join - 18.0).abs() < 1e-6, "{join}");
    assert!((cut - 6.0).abs() < 1e-6, "{cut}");
    assert!((intersect - 2.0).abs() < 1e-6, "{intersect}");
}

#[test]
fn the_result_keeps_the_target_identity_also_when_the_tool_is_older() {
    let mut pd = PersistentData::default();
    block(&mut pd, 3, (1.0, 1.0), (3.0, 3.0), 3.0);
    block(&mut pd, 1, (0.0, 0.0), (2.0, 2.0), 2.0);
    let before = pd.build();
    let number = |built: &BuiltModel, id: &BodyId| {
        built.bodies.iter().find(|b| b.id == *id).map(|b| b.number)
    };
    let (target, _) = combine(&mut pd, CombineMode::Join, false);
    let after = pd.build();
    assert_eq!(after.bodies.len(), 1);
    assert_eq!(after.bodies[0].id, target);
    assert_eq!(number(&after, &target), number(&before, &target));
    let hidden = BTreeSet::from([PartId::Body(target)]);
    let shown = pd.build_hiding(Rollback::End, &NoProject, &hidden);
    assert!(shown.shape.faces().next().is_none());
}

#[test]
fn keep_tools_leaves_the_tool_as_it_was() {
    let mut pd = two_blocks();
    let before = pd.build();
    let tool_names = |built: &BuiltModel, id: &BodyId| {
        let tool = built
            .bodies
            .iter()
            .find(|b| b.id == *id)
            .expect("the tool is kept");
        let mut names: Vec<TopoName> = tool
            .shape
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
            .collect();
        names.sort();
        (names, tool.shape.volume())
    };
    let (target, tool) = combine(&mut pd, CombineMode::Join, true);
    let after = pd.build();
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert_eq!(after.bodies.len(), 2);
    assert!(after.bodies.iter().any(|b| b.id == target));
    assert_eq!(tool_names(&after, &tool), tool_names(&before, &tool));
    let result = after
        .bodies
        .iter()
        .find(|b| b.id == target)
        .expect("the target stays");
    assert!(result.shape.faces().any(|f| after
        .names
        .name_of(&Shape::from_face(&f))
        .is_some_and(|name| name.tag == NameTag::CombineTool)));
}

#[test]
fn a_fillet_on_an_edge_the_combine_made_survives_a_size_change() {
    let mut pd = two_blocks();
    combine(&mut pd, CombineMode::Join, false);
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            built.names.name_of(e).is_some_and(|name| {
                name.step == Uuid::from_u128(COMBINE)
                    && matches!(name.tag, NameTag::EdgeBetween { .. })
            })
        })
        .expect("the join makes edges where the bodies meet");
    let reference = built
        .names
        .reference(&edge, &built.shape)
        .expect("the edge is named");
    add(
        &mut pd,
        30,
        ModelingOperation::Fillet(Fillet::new(0.2, FilletTarget::Edges(vec![reference]))),
    );
    set_depth(&mut pd, 4, 3.5);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert!(built.shape.faces().any(|f| built
        .names
        .name_of(&Shape::from_face(&f))
        .is_some_and(|name| name.tag == NameTag::FilletFace)));
}

#[test]
fn the_order_of_the_tools_never_changes_the_names() {
    for mode in [CombineMode::Join, CombineMode::Intersect] {
        for keep_tools in [false, true] {
            let names_with = |order| {
                let mut pd = overlapping_tools();
                combine_overlapping(&mut pd, mode, keep_tools, order);
                let built = pd.build();
                assert!(built.errors.is_empty(), "{:?}", built.errors);
                names(&built)
            };
            assert_eq!(
                names_with([0, 1]),
                names_with([1, 0]),
                "{mode:?} {keep_tools}"
            );
        }
    }
}

#[test]
fn an_intersect_keeps_what_the_target_shares_with_every_tool() {
    let mut pd = overlapping_tools();
    combine_overlapping(&mut pd, CombineMode::Intersect, false, [0, 1]);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert!((volume(&built) - 4.0).abs() < 1e-6, "{}", volume(&built));
}

#[test]
fn an_intersect_inside_the_target_keeps_the_target_identity() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (4.0, 4.0), 4.0);
    block(&mut pd, 3, (1.0, 1.0), (2.0, 2.0), 1.0);
    let built = pd.build();
    let (target, tool) = (body_at(&built, 0.0, 0.0), body_at(&built, 1.0, 1.0));
    add(
        &mut pd,
        10,
        ModelingOperation::Move(MoveBody {
            body: Some(tool.clone()),
            pivot: [0.0; 3],
            placement: Placement {
                translation: [0.0, 0.0, 1.0],
                rotation_deg: [0.0; 3],
            },
            align: None,
        }),
    );
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(target.clone()),
            tools: vec![tool],
            mode: CombineMode::Intersect,
            keep_tools: false,
            gap: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    assert_eq!(built.bodies[0].id, target);
    assert!((volume(&built) - 1.0).abs() < 1e-6, "{}", volume(&built));
}

#[test]
fn steps_after_the_combine_find_the_target_and_lose_the_tool() {
    let shifted = |pick_target: bool| {
        let mut pd = two_blocks();
        let (target, tool) = combine(&mut pd, CombineMode::Join, false);
        add(
            &mut pd,
            30,
            ModelingOperation::Move(MoveBody {
                body: Some(if pick_target { target } else { tool }),
                pivot: [0.0; 3],
                placement: Placement {
                    translation: [0.0, 0.0, 10.0],
                    rotation_deg: [0.0; 3],
                },
                align: None,
            }),
        );
        pd.build()
    };
    let moved = shifted(true);
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    assert!(moved.bodies[0]
        .shape
        .bounding_box()
        .is_some_and(|(min, _)| min[2] > 9.0));
    let lost = shifted(false);
    assert!(lost.errors.iter().any(
        |e| e.step == Uuid::from_u128(30) && e.error == WalkError::Move(MoveError::MissingBody)
    ));
}

#[test]
fn the_combine_reorders_only_below_the_steps_making_its_bodies() {
    let mut pd = two_blocks();
    block(&mut pd, 5, (5.0, 0.0), (6.0, 1.0), 1.0);
    combine(&mut pd, CombineMode::Cut, false);
    let index = |pd: &PersistentData, id: u128| {
        pd.steps()
            .iter()
            .position(|s| s.id == Uuid::from_u128(id))
            .expect("the step is in the timeline")
    };
    let combine_at = index(&pd, COMBINE);
    assert!(pd
        .order_blocker(combine_at..combine_at + 1, index(&pd, 4))
        .is_some());
    assert!(pd
        .order_blocker(combine_at..combine_at + 1, index(&pd, 5))
        .is_none());
    pd.apply(ModelingTransaction::Reorder(Reorder {
        id: Uuid::from_u128(COMBINE),
        before: Some(Uuid::from_u128(5)),
        folder: None,
    }));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 2);
    assert!((volume(&built) - 7.0).abs() < 1e-6, "{}", volume(&built));
}

#[test]
fn a_cut_that_removes_nothing_warns_and_an_empty_intersect_fails() {
    let apart = |mode| {
        let mut pd = PersistentData::default();
        block(&mut pd, 1, (0.0, 0.0), (2.0, 2.0), 2.0);
        block(&mut pd, 3, (5.0, 5.0), (6.0, 6.0), 1.0);
        let built = pd.build();
        add(
            &mut pd,
            COMBINE,
            ModelingOperation::Combine(Combine {
                target: Some(body_at(&built, 0.0, 0.0)),
                tools: vec![body_at(&built, 5.0, 5.0)],
                mode,
                keep_tools: false,
                gap: 0.0,
            }),
        );
        pd.build()
    };
    let cut = apart(CombineMode::Cut);
    assert!(cut.errors.is_empty(), "{:?}", cut.errors);
    assert_eq!(
        cut.warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect::<Vec<_>>(),
        ["This cut removes nothing."]
    );
    let intersect = apart(CombineMode::Intersect);
    assert!(intersect
        .errors
        .iter()
        .any(|e| e.error == WalkError::Combine(CombineError::NothingLeft)));
    assert_eq!(intersect.bodies.len(), 2);
    assert!((volume(&intersect) - 9.0).abs() < 1e-6);
}

/// Builds a block from `target` and one from `tool`, each `(min, max, depth)`, and the Combine of the two in `mode`.
fn combined(
    target: ((f64, f64), (f64, f64), f64),
    tool: ((f64, f64), (f64, f64), f64),
    mode: CombineMode,
) -> (BuiltModel, BodyId, BodyId) {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, target.0, target.1, target.2);
    block(&mut pd, 3, tool.0, tool.1, tool.2);
    let built = pd.build();
    let ids = (
        body_at(&built, target.0 .0, target.0 .1),
        body_at(&built, tool.0 .0, tool.0 .1),
    );
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(ids.0.clone()),
            tools: vec![ids.1.clone()],
            mode,
            keep_tools: false,
            gap: 0.0,
        }),
    );
    (pd.build(), ids.0, ids.1)
}

#[test]
fn a_cut_splitting_the_target_keeps_its_id_on_the_same_piece_when_sizes_swap() {
    let kept_at = |gap: f64| {
        let mut pd = PersistentData::default();
        block(&mut pd, 1, (0.0, 0.0), (6.0, 2.0), 1.0);
        block(&mut pd, 3, (1.0, -1.0), (2.0, 3.0), 2.0);
        let built = pd.build();
        let (target, tool) = (body_at(&built, 0.0, 0.0), body_at(&built, 1.0, -1.0));
        add(
            &mut pd,
            10,
            ModelingOperation::Move(MoveBody {
                body: Some(tool.clone()),
                pivot: [0.0; 3],
                placement: Placement {
                    translation: [gap, 0.0, 0.0],
                    rotation_deg: [0.0; 3],
                },
                align: None,
            }),
        );
        add(
            &mut pd,
            COMBINE,
            ModelingOperation::Combine(Combine {
                target: Some(target.clone()),
                tools: vec![tool],
                mode: CombineMode::Cut,
                keep_tools: false,
                gap: 0.0,
            }),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_eq!(built.bodies.len(), 2);
        let kept = built
            .bodies
            .iter()
            .find(|b| b.id == target)
            .expect("a piece keeps the target");
        kept.shape.bounding_box().expect("the piece has bounds").1[0]
    };
    // The left piece is the smaller one first and the larger one after the tool moves right.
    assert!(
        (kept_at(0.0) - kept_at(3.0)).abs() < 1e-6,
        "{} {}",
        kept_at(0.0),
        kept_at(3.0)
    );
}

#[test]
fn a_cut_removing_the_whole_target_fails_and_keeps_it() {
    let (built, target, _) = combined(
        ((1.0, 1.0), (2.0, 2.0), 1.0),
        ((0.0, 0.0), (3.0, 3.0), 2.0),
        CombineMode::Cut,
    );
    assert!(built
        .errors
        .iter()
        .any(|e| e.error == WalkError::Combine(CombineError::RemovesTarget)));
    assert!(built.bodies.iter().any(|b| b.id == target));
    assert!((volume(&built) - 19.0).abs() < 1e-6, "{}", volume(&built));
}

#[test]
fn a_join_with_a_tool_apart_warns_and_keeps_the_tool_as_its_part() {
    let (built, _, tool) = combined(
        ((0.0, 0.0), (1.0, 1.0), 1.0),
        ((5.0, 5.0), (6.0, 6.0), 1.0),
        CombineMode::Join,
    );
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(
        built
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect::<Vec<_>>(),
        ["One of the other bodies doesn't touch the body to keep, so it stays a separate part."]
    );
    assert!(built.bodies.iter().any(|b| b.id == tool));
}

#[test]
fn a_join_of_a_tool_inside_the_target_adds_nothing() {
    let (built, target, _) = combined(
        ((0.0, 0.0), (4.0, 4.0), 4.0),
        ((1.0, 1.0), (2.0, 2.0), 1.0),
        CombineMode::Join,
    );
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(
        built
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .collect::<Vec<_>>(),
        ["This adds nothing."]
    );
    assert_eq!(built.bodies.len(), 1);
    assert_eq!(built.bodies[0].id, target);
}

/// The model after joining the block from `min` to `max`, 0.3 mm tall, to a spring of 2 mm wire around a circle of 20 mm,
/// cut flat 2.5 mm above its start, and the volume the join adds.
fn joined_to_a_cut_spring(pitch: f64, min: (f64, f64), max: (f64, f64)) -> (BuiltModel, f64) {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Coil(Coil {
            axis: Some(Axis::world(WorldAxis::Z)),
            diameter: 20.0,
            revolutions: 3.0,
            size: CoilSize::Pitch { pitch },
            section: CoilSection::Circle,
            section_size: 2.0,
            mode: ExtrudeMode::NewBody,
            profile: None,
        }),
    );
    block(&mut pd, 2, (-20.0, -20.0), (20.0, 20.0), 2.5);
    let volume = |built: &BuiltModel| built.shape.measures().unwrap().volume;
    let combine = |pd: &mut PersistentData, step, mode| {
        let bodies = pd.build().bodies;
        assert_eq!(bodies.len(), 2);
        add(
            pd,
            step,
            ModelingOperation::Combine(Combine {
                target: Some(bodies[0].id.clone()),
                tools: vec![bodies[1].id.clone()],
                mode,
                keep_tools: false,
                gap: 0.0,
            }),
        );
    };
    combine(&mut pd, 10, CombineMode::Intersect);
    let spring = volume(&pd.build());
    block(&mut pd, 5, min, max, 0.3);
    combine(&mut pd, COMBINE, CombineMode::Join);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), 1);
    let added = volume(&built) - spring;
    (built, added)
}

#[test]
fn a_join_of_a_tool_inside_a_cut_spring_adds_nothing() {
    let (built, added) = joined_to_a_cut_spring(4.0, (9.9, 0.1), (10.1, 0.3));
    assert!(added.abs() < 1e-6, "{added}");
    let messages: Vec<_> = built.warnings.iter().map(|w| w.message.as_str()).collect();
    assert_eq!(messages, ["This adds nothing."]);
}

#[test]
fn a_join_of_a_tool_sticking_out_of_a_cut_spring_says_nothing() {
    let (built, added) = joined_to_a_cut_spring(5.0, (10.8, 0.3), (11.1, 0.6));
    // The tool has 0.027 mm³, more than half of it inside the wire.
    assert!((0.01..0.0135).contains(&added), "{added}");
    assert_eq!(built.warnings, []);
}

#[test]
fn an_intersect_of_tools_apart_inside_the_target_says_so() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 0.0), (4.0, 1.0), 1.0);
    block(&mut pd, 3, (0.0, -1.0), (1.0, 2.0), 2.0);
    block(&mut pd, 5, (3.0, -1.0), (4.0, 2.0), 2.0);
    let built = pd.build();
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(body_at(&built, 0.0, 0.0)),
            tools: vec![body_at(&built, 0.0, -1.0), body_at(&built, 3.0, -1.0)],
            mode: CombineMode::Intersect,
            keep_tools: false,
            gap: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built
        .errors
        .iter()
        .any(|e| e.error == WalkError::Combine(CombineError::NoCommonPart)));
}

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

#[test]
fn imported_bodies_combine_as_target_and_as_tool() {
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment =
        cb.add_attachment(include_bytes!("../../occara/tests/data/bracket.step").to_vec());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let files = Files(Arc::clone(view.attachment(attachment).unwrap()));
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        1,
        ModelingOperation::Import(Import {
            attachment,
            file_name: "bracket.step".into(),
            placed_as_written: true,
            part: None,
            names: None,
            format: FileFormat::Step,
        }),
    );
    let imported = pd.build_with(&files);
    let by_label = |built: &BuiltModel, label: &str| {
        built
            .bodies
            .iter()
            .find(|b| b.label.as_deref() == Some(label))
            .expect("the bracket holds the part")
            .clone()
    };
    let plate = by_label(&imported, "Plate");
    let (min, max) = plate.shape.bounding_box().expect("the plate has bounds");
    let corner = (min[0] + 2.0, f64::midpoint(min[1], max[1]));
    block(
        &mut pd,
        3,
        corner,
        (max[0] + 5.0, max[1] + 5.0),
        max[2] + 5.0,
    );
    let native = body_at(&pd.build_with(&files), corner.0, corner.1);
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(plate.id.clone()),
            tools: vec![native.clone()],
            mode: CombineMode::Cut,
            keep_tools: true,
            gap: 0.0,
        }),
    );
    let pins: Vec<BodyId> = imported
        .bodies
        .iter()
        .filter(|b| b.label.as_deref() == Some("Pin"))
        .map(|b| b.id.clone())
        .collect();
    add(
        &mut pd,
        COMBINE + 1,
        ModelingOperation::Combine(Combine {
            target: Some(native.clone()),
            tools: pins.clone(),
            mode: CombineMode::Join,
            keep_tools: false,
            gap: 0.0,
        }),
    );
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let cut = by_label(&built, "Plate");
    assert_eq!(cut.id, plate.id);
    assert!(cut.shape.volume() < plate.shape.volume() - 1e-3);
    assert!(built.bodies.iter().any(|b| b.id == native));
    assert!(built.bodies.iter().all(|b| !pins.contains(&b.id)));
}

#[test]
fn every_piece_a_combine_cut_makes_came_from_the_target() {
    let mut pd = PersistentData::default();
    block(&mut pd, 1, (0.0, 9.0), (1.0, 10.0), 1.0);
    block(&mut pd, 3, (0.0, 0.0), (5.0, 1.0), 1.0);
    block(&mut pd, 5, (1.0, -1.0), (1.2, 2.0), 1.0);
    block(&mut pd, 7, (3.0, -1.0), (3.2, 2.0), 1.0);
    let whole = pd.build();
    let target = body_at(&whole, 0.0, 0.0);
    add(
        &mut pd,
        COMBINE,
        ModelingOperation::Combine(Combine {
            target: Some(target.clone()),
            tools: vec![body_at(&whole, 1.0, -1.0), body_at(&whole, 3.0, -1.0)],
            mode: CombineMode::Cut,
            keep_tools: true,
            gap: 0.0,
        }),
    );
    let built = pd.build();
    let pieces: Vec<&BodyId> = built
        .bodies
        .iter()
        .map(|b| &b.id)
        .filter(|id| id.step == Uuid::from_u128(COMBINE))
        .collect();
    assert_eq!(pieces.len(), 2);
    for piece in pieces {
        assert_eq!(built.came_from(piece), Some(&target));
    }
}

/// A ring with a tube of 3 mm, tilted so that the kernel's box around it is too small at its top.
fn tilted_ring() -> Shape {
    let across = Direction::new(0.0, 1.0, 0.0).unwrap();
    let up = Direction::new(0.0, 0.0, 1.0).unwrap();
    let circle = Edge::circle(&Point::new(10.0, 0.0, 0.0), &across, 3.0).unwrap();
    let ring = Wire::new(&[&circle])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&Point::origin().axis_with(&up), std::f64::consts::TAU)
        .shape()
        .unwrap();
    let about = Direction::new(0.955_336, 0.295_520, 0.0).unwrap();
    let tilt = Transformation::rotation(&Point::origin().axis_with(&about), 0.36);
    ring.transform_op(&tilt).shape().unwrap()
}

/// A rod of 24 mm whose end is rounded by 8.5 mm, turned to lean, which the kernel's box misses even more of.
fn leaning_rounded_rod() -> PersistentData {
    let mut pd = drum::drum(12.0, 0.0);
    let end = drum::rim(&pd.build(), drum::HIGH, 12.0);
    drum::fillet(&mut pd, end, 8.5);
    let lean = ModelingOperation::Move(MoveBody {
        body: Some(pd.build().bodies[0].id.clone()),
        pivot: [0.0; 3],
        placement: Placement {
            translation: [0.0; 3],
            rotation_deg: [0.0, 36.0, 0.0],
        },
        align: None,
    });
    add(&mut pd, 6, lean);
    pd
}

#[test]
fn a_kept_pin_that_dips_into_a_tilted_ring_leaves_its_copy_on_the_ring() {
    let (files, ring) = plates::imported(&tilted_ring());
    assert_keeps_the_copy_of_a_pin(&files, &ring, [0.002, 0.03]);
}

#[test]
fn a_kept_pin_that_dips_into_a_leaning_rounded_rod_leaves_its_copy_on_the_rod() {
    assert_keeps_the_copy_of_a_pin(&NoProject, &leaning_rounded_rod(), [0.03, 0.1]);
}

fn assert_keeps_the_copy_of_a_pin(
    files: &impl ProjectInputs,
    of: &PersistentData,
    depths: [f64; 2],
) {
    let body = of.build_with(files).bodies.remove(0).shape;
    let ceiling = plates::block([-60.0, -60.0, 90.0], [60.0, 60.0, 91.0]);
    let [x, y, top] = body.distance(&ceiling).unwrap().on_self;
    let boxed = body.enclosing_box().unwrap().1[2];
    assert!(top - boxed > 0.03, "the box reaches {boxed} of {top}");
    for deep in depths {
        let mut pd = of.clone();
        let plane = SketchPlane::Offset {
            base: Box::new(SketchPlane::World(Plane::XY)),
            distance: top - deep,
        };
        let outline = rect_sketch(plane, 300, (x - 0.1, y - 0.1), (x + 0.1, y + 0.1));
        add(&mut pd, 3, ModelingOperation::Sketch(outline));
        add(
            &mut pd,
            4,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(3),
                extent: ExtrudeExtent::Blind { depth: 4.0 },
                picked_mode: Some(ExtrudeMode::NewBody),
                ..Extrude::default()
            }),
        );
        let apart = pd.build_with(files);
        assert_eq!(apart.bodies.len(), 2, "{:?}", apart.errors);
        add(
            &mut pd,
            COMBINE,
            ModelingOperation::Combine(Combine {
                target: Some(apart.bodies[0].id.clone()),
                tools: vec![apart.bodies[1].id.clone()],
                mode: CombineMode::Join,
                keep_tools: true,
                gap: 0.0,
            }),
        );
        let built = pd.build_with(files);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        // The kernel's boolean misses that they overlap, so the copy of the pin stays a body of its own.
        assert_eq!(built.bodies.len(), 3, "{deep} mm deep");
    }
}
