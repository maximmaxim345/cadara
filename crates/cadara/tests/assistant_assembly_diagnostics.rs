#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::{
    assembly::{AssemblyTransaction as Tx, InstanceChange},
    build::{BuiltAssembly, JointError},
    flexible::Flexible,
    joint::{Joint, JointKind, Snap},
    motion_link::{LinkedMotion, LinkedValue, MotionLink},
    number::Number,
    AssemblyModule,
};
use common::{instance, Fixture};
use desktop_mcp::policy::{
    part_edit::Edit, sketch_edit::Target, Call, Error, Operation, Section, Tool,
};
use model_cache::ModelCache;
use modeling_module::{
    operation::pattern::WorldAxis,
    persistent_data::{Delete, ModelingTransaction},
    snap::SnapGeometry,
};
use occara::shape::Shape;
use project::DocumentId;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;
use workspace_kit::wrongs::{wrong_inside, wrong_with, Failure, Hidden, Wrong};

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn origin(n: u128) -> Option<Box<Snap>> {
    let at = SnapGeometry::Origin { axis: WorldAxis::Z };
    Some(Box::new(Snap::new(id(n), at, None)))
}

fn inspect(f: &Fixture, doc: DocumentId, section: Section) -> Result<Value, Error> {
    let tool = Tool::Inspect {
        document: doc.uuid(),
        inline_part: None,
        section,
        offset: 0,
    };
    design::execute(
        &mut f.project().fork_replica(f.project().user()),
        &tool,
        &ModelCache::new(modules::kinds()),
        Default::default(),
    )
}

#[test]
fn removing_a_snapped_face_cannot_replace_a_grounding_error() {
    let mut f = Fixture::new();
    let (doc, part) = f.part(0.);
    f.cube(part, 8., 3);
    let (owner, assembly) = f.document::<AssemblyModule>();
    for n in [10, 11] {
        let mut placed = instance(n, part, 0.);
        placed.grounded = true;
        f.change(assembly, Tx::AddInstance(placed));
    }
    let cache = ModelCache::new(modules::kinds());
    let model = cache.built(&f.view(), part).unwrap();
    let face = model
        .shape
        .faces()
        .find(|face| face.centroid().unwrap().x() > 7.)
        .unwrap();
    let pick = model
        .names
        .reference(&Shape::from_face(&face), &model.shape)
        .unwrap();
    let joint = Joint {
        id: id(12),
        first: Some(Box::new(Snap::new(
            id(10),
            SnapGeometry::FaceCenter(pick),
            None,
        ))),
        second: origin(11),
        ..Joint::default()
    };
    f.change(assembly, Tx::AddJoint(joint));
    let built = |f: &Fixture| {
        cache
            .shown(&f.view(), assembly)
            .unwrap()
            .output::<BuiltAssembly>()
            .unwrap()
    };
    assert_eq!(built(&f).joint_errors, [(id(12), JointError::BothGrounded)]);
    let public = json!({"severity":"error","kind":"joint","id":id(12)});
    assert_eq!(
        inspect(&f, owner, Section::Issues).unwrap()["items"],
        json!([public])
    );
    let remove = Operation::PartEdit {
        document: doc.uuid(),
        inline_part: None,
        edit: Edit::Remove {
            step: Target::Id(id(4)),
        },
        output: None,
    };
    let plan = design::batch::plan_checked(
        f.project(),
        f.registry(),
        &cache,
        &[remove],
        false,
        &std::collections::BTreeMap::new(),
        |_, _, _, _| Ok(()),
    );
    f.modeling(
        part,
        ModelingTransaction::Delete(Delete {
            id: id(4),
            name: "Step 4".into(),
        }),
    );
    assert!(matches!(
        built(&f).joint_errors.as_slice(),
        [(_, JointError::Snap(_))]
    ));
    assert!(matches!(plan, Err(Error::Design(_))), "{plan:?}");
}

#[test]
fn losing_the_other_snapped_face_is_a_new_failure_even_with_the_same_error() {
    use modeling_module::snap::SnapError;
    let mut f = Fixture::new();
    let (_, first) = f.part(0.);
    let (doc, second) = f.part(0.);
    let (owner, assembly) = f.document::<AssemblyModule>();
    let cache = ModelCache::new(modules::kinds());
    let mut snap = |n, part| {
        f.cube(part, 8., 3);
        f.place(assembly, n, part, 0.);
        let model = cache.built(&f.view(), part).unwrap();
        let face = model
            .shape
            .faces()
            .find(|face| face.centroid().unwrap().x() > 7.)
            .unwrap();
        let pick = model
            .names
            .reference(&Shape::from_face(&face), &model.shape)
            .unwrap();
        Some(Box::new(Snap::new(
            id(n),
            SnapGeometry::FaceCenter(pick),
            None,
        )))
    };
    let joint = Joint {
        id: id(12),
        first: snap(10, first),
        second: snap(11, second),
        ..Joint::default()
    };
    f.change(assembly, Tx::AddJoint(joint));
    let delete = || {
        ModelingTransaction::Delete(Delete {
            id: id(4),
            name: "Step 4".into(),
        })
    };
    let built = |f: &Fixture| {
        cache
            .shown(&f.view(), assembly)
            .unwrap()
            .output::<BuiltAssembly>()
            .unwrap()
    };
    assert!(built(&f).joint_errors.is_empty());
    let original = f.view();
    let step = &original
        .open_data_by_id::<modeling_module::ModelingModule>(first)
        .unwrap()
        .persistent
        .steps()[3];
    f.modeling(first, delete());
    let one = f.view();
    let lost = [(id(12), JointError::Snap(SnapError::FaceGone))];
    assert_eq!(built(&f).joint_errors, lost);
    let remove = Operation::PartEdit {
        document: doc.uuid(),
        inline_part: None,
        edit: Edit::Remove {
            step: Target::Id(id(4)),
        },
        output: None,
    };
    let plan = design::batch::plan_checked(
        f.project(),
        f.registry(),
        &cache,
        &[remove],
        false,
        &std::collections::BTreeMap::new(),
        |_, _, _, _| Ok(()),
    );
    f.modeling(second, delete());
    let both = f.view();
    assert_eq!(built(&f).joint_errors, lost);
    let issue = json!({"severity":"error","kind":"joint","id":id(12)});
    assert_eq!(
        inspect(&f, owner, Section::Issues).unwrap()["items"],
        json!([issue])
    );
    f.step(first, 4, step.operation.clone());
    let other = f.view();
    assert_eq!(built(&f).joint_errors, lost);
    assert!(design::batch::dependents(&cache, &one, &other).is_err());
    for repaired in [&one, &other] {
        let (_, mut remaining) = design::batch::dependents(&cache, &both, repaired).unwrap();
        // The step that comes back has a note of its own.
        remaining.retain(|row| row["severity"] != "note");
        assert_eq!(
            remaining,
            [json!({"document":owner,"severity":"error","kind":"joint","id":id(12)})]
        );
    }
    assert!(matches!(plan, Err(Error::Design(_))), "{plan:?}");
}

// A 1:1 motion link holds in its own document, but the two angles stored
// on the flexible placement disagree. The rigid copy remains valid.
fn linked_pair() -> (Fixture, DocumentId) {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let inner = f.assembly();
    let mut base = instance(10, part, 0.);
    base.grounded = true;
    f.change(inner, Tx::AddInstance(base));
    for n in [11, 12] {
        f.place(inner, n, part, 0.);
        f.change(
            inner,
            Tx::AddJoint(Joint {
                id: id(n + 10),
                kind: JointKind::Revolute,
                first: origin(n),
                second: origin(10),
                flip: true,
                together: true,
                ..Joint::default()
            }),
        );
    }
    let sides = [21, 22].map(|n| {
        Some(LinkedValue {
            joint: id(n),
            number: Number::Angle,
            per: 1.,
            at: 0.,
        })
    });
    f.change(
        inner,
        Tx::AddMotionLink(MotionLink {
            id: id(23),
            motion: LinkedMotion {
                sides,
                ..LinkedMotion::default()
            },
            ..MotionLink::default()
        }),
    );
    let (doc, outer) = f.document::<AssemblyModule>();
    f.place(outer, 30, inner, 0.);
    let mut placed = instance(31, inner, 4.);
    let mut flexible = Flexible::default();
    flexible.set(&[], id(21), Number::Angle, Some(90.));
    flexible.set(&[], id(22), Number::Angle, Some(10.));
    placed.flexible = Some(flexible);
    f.change(outer, Tx::AddInstance(placed));
    let cache = ModelCache::new(modules::kinds());
    let built = cache
        .shown(&f.view(), outer)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert_eq!(built.position_failures, [(vec![id(31)], id(23))]);
    (f, doc)
}

/// What exports and drawings say is wrong with `assembly`.
fn wrongs(f: &Fixture, assembly: project::DataId) -> Vec<Wrong> {
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(&f.view(), assembly).unwrap();
    wrong_with(&f.view(), assembly, shown.model(), Hidden::LeftOut, |_| {
        true
    })
}

/// What the rows of `assembly` in Parts say is wrong inside what each places.
fn rows(f: &Fixture, assembly: project::DataId) -> HashMap<Uuid, Vec<Wrong>> {
    let cache = ModelCache::new(modules::kinds());
    wrong_inside(&f.view(), cache.shown(&f.view(), assembly).unwrap().model())
}

fn at_its_positions(assembly: project::DataId, instance: u128) -> Wrong {
    Wrong::Failure(Failure::Positions {
        assembly,
        instance: id(instance),
    })
}

#[test]
fn a_failed_position_marks_only_the_flexible_placement() {
    let (mut f, doc) = linked_pair();
    let outer = f.view().open_document(doc).unwrap().primary();
    // The link inside fails only there, so it is not named as well.
    assert_eq!(wrongs(&f, outer), [at_its_positions(outer, 31)]);
    assert_eq!(rows(&f, outer), HashMap::new());
    let issue = json!({"severity":"error","kind":"position","id":id(31)});
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([issue])
    );
    assert_eq!(
        inspect(&f, doc, Section::Geometry).unwrap()["items"][0]["issue_count"],
        1
    );
    let report = inspect(&f, doc, Section::Assembly).unwrap();
    assert_eq!(report["items"][0]["failed"], false);
    assert_eq!(report["items"][1]["failed"], true);

    let cache = ModelCache::new(modules::kinds());
    let before = f.view();
    let outer = before.open_document(doc).unwrap().primary();
    f.change(
        outer,
        Tx::EditInstance {
            id: id(31),
            change: InstanceChange::SetFlexible(false),
        },
    );
    let after = f.view();
    assert!(design::batch::dependents(&cache, &after, &before).is_err());
    let (_, remaining) = design::batch::dependents(&cache, &before, &after).unwrap();
    assert!(remaining.is_empty());
    assert!(inspect(&f, doc, Section::Image).is_ok());
}

fn rigid_parent() -> (Fixture, DocumentId) {
    let (mut f, doc) = linked_pair();
    let view = f.view();
    let outer = view.open_document(doc).unwrap().primary();
    let inner = view
        .open_data_by_id::<AssemblyModule>(outer)
        .unwrap()
        .persistent
        .instance(id(30))
        .unwrap()
        .source;
    let (parent, data) = f.document::<AssemblyModule>();
    f.place(data, 30, inner, 0.);
    f.place(data, 31, outer, 4.);
    (f, parent)
}

#[test]
fn a_rigid_parent_reports_the_failed_position_only_on_its_own_placement() {
    let (mut f, doc) = rigid_parent();
    let report = inspect(&f, doc, Section::Assembly).unwrap();
    assert_eq!(report["items"][0]["failed"], false);
    assert_eq!(report["items"][1]["failed"], true);
    let issue = json!({"severity":"error","kind":"position","id":id(31)});
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([issue])
    );
    assert_eq!(
        inspect(&f, doc, Section::Geometry).unwrap()["items"][0]["issue_count"],
        1
    );

    let data = f.view().open_document(doc).unwrap().primary();
    let view = f.view();
    let placed = view.open_data_by_id::<AssemblyModule>(data);
    let placed = placed.unwrap().persistent.instance(id(31)).unwrap().source;
    let inside = HashMap::from([(id(31), vec![at_its_positions(placed, 31)])]);
    assert_eq!(rows(&f, data), inside);

    let (top, root) = f.document::<AssemblyModule>();
    let cache = ModelCache::new(modules::kinds());
    let insert = desktop_mcp::policy::assembly_edit::Edit::Insert {
        source_document: desktop_mcp::policy::assembly_edit::Target::Id(doc.uuid()),
        translation_mm: [0.; 3],
        rotation_deg: [0.; 3],
    };
    assert!(matches!(
        design::assembly_edit::plan(f.project(), f.registry(), &cache, top.uuid(), &insert, id(51)),
        Err(design_tools::PlanError::Design(message)) if message.contains("position or link")
    ));
    f.place(root, 51, data, 0.);
    let before = f.view();
    f.place(root, 52, data, 4.);
    let after = f.view();
    assert!(design::batch::dependents(&cache, &before, &after).is_err());
    let (_, remaining) = design::batch::dependents(&cache, &after, &before).unwrap();
    assert_eq!(
        remaining,
        [json!({"document":top,"severity":"error","kind":"position","id":id(51)})]
    );
}

#[test]
fn a_flexible_parent_uses_the_nested_position_it_actually_places() {
    use assembly_module::flexible::Position;
    let (mut f, doc) = linked_pair();
    let source = f.view().open_document(doc).unwrap().primary();
    let (parent, data) = f.document::<AssemblyModule>();
    let mut placed = instance(51, source, 0.);
    placed.flexible = Some(Flexible::default());
    f.change(data, Tx::AddInstance(placed));
    let issue = json!({"severity":"error","kind":"position","id":id(51)});
    assert_eq!(
        inspect(&f, parent, Section::Issues).unwrap()["items"],
        json!([issue])
    );
    let before = f.view();
    let angle = |instance, path, value| Tx::EditInstance {
        id: id(instance),
        change: InstanceChange::SetPosition(Position {
            path,
            joint: id(22),
            number: Number::Angle,
            value: Some(value),
        }),
    };
    f.change(data, angle(51, vec![id(31)], 90.));
    let cache = ModelCache::new(modules::kinds());
    let (_, remaining) = design::batch::dependents(&cache, &before, &f.view()).unwrap();
    assert!(remaining.is_empty());
    assert_eq!(
        inspect(&f, parent, Section::Assembly).unwrap()["items"][0]["failed"],
        false
    );
    assert!(inspect(&f, parent, Section::Image).is_ok());
    assert!(inspect(&f, doc, Section::Image).is_err());

    // Reverse the override. The builder now reports the failure at both
    // levels of the flexible chain, but there is still only one failed link.
    f.change(source, angle(31, vec![], 90.));
    f.change(data, angle(51, vec![id(31)], 10.));
    let built = cache
        .shown(&f.view(), data)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert_eq!(built.position_failures, [(vec![id(51), id(31)], id(23))]);
    assert_eq!(wrongs(&f, data), [at_its_positions(data, 51)]);
    assert_eq!(rows(&f, data), HashMap::new());
    assert_eq!(
        inspect(&f, parent, Section::Issues).unwrap()["items"],
        json!([issue])
    );
}

#[test]
fn neither_image_path_can_render_a_rigid_parent_with_a_failed_position() {
    check_images(rigid_parent());
}

#[test]
fn neither_image_path_can_render_a_failed_position() {
    check_images(linked_pair());
}

fn check_images((f, doc): (Fixture, DocumentId)) {
    let call = Call::parse(
        "render",
        json!({"grant":Uuid::new_v4(),"document":doc,"view":"top"}),
    )
    .unwrap();
    let mut project = f.project().fork_replica(f.project().user());
    let rendered = design::execute(
        &mut project,
        call.tool(),
        &ModelCache::new(modules::kinds()),
        Default::default(),
    );
    assert!(matches!(rendered, Err(Error::Design(_))));
    assert!(matches!(
        inspect(&f, doc, Section::Image),
        Err(Error::Design(_))
    ));
}

#[test]
fn a_partial_repair_keeps_the_position_issue_private_and_rejects_a_different_input_error() {
    use modeling_module::expression::{Expression, Units};
    let (mut f, doc) = linked_pair();
    let cache = ModelCache::new(modules::kinds());
    let repaired = f.view();
    let outer = repaired.open_document(doc).unwrap().primary();
    let invalid = |formula| Tx::EditInstance {
        id: id(30),
        change: InstanceChange::SetExpression(
            Number::Position(0),
            Some(Expression::new(formula, Units::default())),
        ),
    };
    f.change(outer, invalid("unknown_length"));
    let before = f.view();
    let (_, remaining) = design::batch::dependents(&cache, &before, &repaired).unwrap();
    assert_eq!(
        remaining,
        [json!({"document":doc,"severity":"error","kind":"position","id":id(31)})]
    );
    f.change(outer, invalid("1 / 0"));
    assert!(design::batch::dependents(&cache, &before, &f.view()).is_err());
}

#[test]
fn motion_cannot_claim_clearance_for_a_failed_position() {
    check_clearance(linked_pair());
}

#[test]
fn motion_cannot_claim_clearance_through_a_rigid_parent() {
    check_clearance(rigid_parent());
}

fn check_clearance((mut f, doc): (Fixture, DocumentId)) {
    use desktop_mcp::policy::assembly_edit::{Edit as AssemblyEdit, Field, Target as Placement};
    let outer = f.view().open_document(doc).unwrap().primary();
    f.change(
        outer,
        Tx::AddJoint(Joint {
            id: id(40),
            kind: JointKind::Revolute,
            first: origin(31),
            second: origin(30),
            flip: true,
            together: true,
            ..Joint::default()
        }),
    );
    let cache = ModelCache::new(modules::kinds());
    let drive = |check_pair| {
        let edit = AssemblyEdit::DriveJoint {
            joint: Placement::Id(id(40)),
            field: Field::AngleDeg,
            value: 15.,
            check_pair,
        };
        design::assembly_edit::plan(
            f.project(),
            f.registry(),
            &cache,
            doc.uuid(),
            &edit,
            Uuid::nil(),
        )
    };
    drive(None).unwrap();
    let pair = [31, 30].map(|n| Placement::Id(id(n)));
    assert!(
        matches!(drive(Some(pair)), Err(design_tools::PlanError::Design(message)) if message.contains("incomplete placement"))
    );
}

fn nested_parts() -> (Fixture, DocumentId, project::DataId, project::DataId) {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (_, empty) = f.document::<modeling_module::ModelingModule>();
    let inner = f.assembly();
    f.place(inner, 1, part, 0.);
    let (outer, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 30, part, 0.);
    f.place(assembly, 31, inner, 4.);
    (f, outer, inner, empty)
}

#[test]
fn an_empty_nested_source_blocks_images_and_clearance_for_its_placement() {
    let (mut f, doc, inner, empty) = nested_parts();
    f.place(inner, 3, empty, 4.);
    let report = inspect(&f, doc, Section::Assembly).unwrap();
    assert_eq!(report["items"][0]["failed"], false);
    assert_eq!(report["items"][1]["failed"], true);
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([{"severity":"error","kind":"placement","id":id(31)}])
    );
    check_images((f, doc));

    let (mut f, doc, inner, empty) = nested_parts();
    f.place(inner, 3, empty, 4.);
    check_clearance((f, doc));
}

#[test]
fn exports_require_each_nested_part_even_when_the_assembly_has_other_solids() {
    use desktop_mcp::policy::ExportFormat;
    use drawing_module::DrawingModule;
    use project::{Change, ChangeBuilder};

    let (mut f, outer, inner, empty) = nested_parts();
    let (drawing, _) = f.document::<DrawingModule>();
    let cache = ModelCache::new(modules::kinds());
    let edit = serde_json::from_value(
        json!({"action":"start_sheet","source_document":outer.uuid(),"direction":"front"}),
    )
    .unwrap();
    let sheet =
        design::drawing_edit::plan(&f.view(), &cache, drawing.uuid(), &edit, id(10)).unwrap();
    let mut changes = ChangeBuilder::from(f.view().as_ref());
    for tx in sheet.writes {
        changes.push(Change::new_transaction::<DrawingModule>(sheet.data, tx));
    }

    let export = |fixture: &Fixture, doc: DocumentId, format| {
        let mut replica = fixture.project().fork_replica(fixture.project().user());
        replica
            .apply_changes(changes.clone(), fixture.registry())
            .unwrap();
        design::export::build(&replica, &cache, doc.uuid(), format, || {
            Some(std::sync::Arc::default())
        })
    };
    let outputs = [(outer, ExportFormat::Step), (drawing, ExportFormat::Pdf)];
    for (doc, format) in outputs {
        assert!(!export(&f, doc, format).unwrap().is_empty());
    }
    f.change(inner, Tx::AddInstance(instance(3, empty, 4.)));
    for (doc, format) in outputs {
        assert!(
            matches!(export(&f, doc, format), Err(Error::Failed)),
            "{format:?}"
        );
    }
}

fn missing_axis() -> (Fixture, DocumentId, project::DataId) {
    use assembly_module::pattern::{
        InstancePattern, InstancePatternKind, PatternAxis, PatternError,
    };
    use modeling_module::operation::pattern::AxisRef;
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let nested = f.assembly();
    f.place(nested, 10, part, 1.);
    f.place(nested, 11, part, 4.);
    f.change(
        nested,
        Tx::AddPattern(InstancePattern {
            id: id(12),
            name: "Feet".into(),
            parts: vec![id(11)],
            kind: InstancePatternKind::Circular {
                axis: PatternAxis {
                    on: Some(id(10)),
                    reference: AxisRef::DatumAxis(id(999)),
                    flip: false,
                },
                count: 4,
                angle_deg: 360.,
            },
            skipped: vec![],
            expressions: Default::default(),
        }),
    );
    let (doc, data) = f.document::<AssemblyModule>();
    f.place(data, 30, part, 15.);
    f.place(data, 31, nested, 0.);
    let cache = ModelCache::new(modules::kinds());
    let inner = cache
        .shown(&f.view(), nested)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert!(matches!(
        inner.pattern_errors.as_slice(),
        [(_, PatternError::Axis(_))]
    ));
    assert_eq!(inner.model.occurrences.len(), 2);
    (f, doc, nested)
}

#[test]
fn a_missing_pattern_axis_in_a_subassembly_blocks_images_and_clearance() {
    let (f, doc, _) = missing_axis();
    let report = inspect(&f, doc, Section::Assembly).unwrap();
    assert_eq!(report["items"][0]["failed"], false);
    assert_eq!(report["items"][1]["failed"], true);
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([{"severity":"error","kind":"placement","id":id(31)}])
    );
    check_images((f, doc));
    let (f, doc, _) = missing_axis();
    check_clearance((f, doc));
}

fn repair_axis(f: &mut Fixture, nested: project::DataId) {
    use assembly_module::pattern::{InstancePatternChange, PatternAxis};
    let cache = ModelCache::new(modules::kinds());
    f.change(
        nested,
        Tx::EditPattern {
            id: id(12),
            change: InstancePatternChange::SetAxis(PatternAxis::world(WorldAxis::Z)),
        },
    );
    let inner = cache
        .committed(&f.view(), nested)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert_eq!(inner.copies.len(), 3);
}

#[test]
fn repairing_the_axis_lets_the_exploded_view_show_all_the_copies() {
    let (mut f, doc, nested) = missing_axis();
    let data = f.view().open_document(doc).unwrap().primary();
    f.change(data, common::pulled_apart(id(21), 31, [0., 0., 4.]));
    let cache = ModelCache::new(modules::kinds());
    let call = Call::parse(
        "render",
        json!({"grant":Uuid::new_v4(),"document":doc,"explosion":id(21),"view":"top",
            "crop":{"center_mm":[0.,0.,4.5],"width_mm":12.},
            "width_px":240,"height_px":240}),
    )
    .unwrap();
    let render = |f: &Fixture| {
        let mut project = f.project().fork_replica(f.project().user());
        design::execute(&mut project, call.tool(), &cache, Default::default())
    };
    assert!(matches!(render(&f), Err(Error::Design(_))));
    repair_axis(&mut f, nested);
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([])
    );
    let image = render(&f).unwrap();
    assert_eq!(image["explosion"], json!(id(21)));
    let png = data_encoding::BASE64
        .decode(image["image_png"].as_str().unwrap().as_bytes())
        .unwrap();
    let rgba = image::load_from_memory(&png).unwrap().to_rgba8();
    // At 20 px/mm the center at (4.5, 0.5) turns through three quarter turns.
    for (x, y) in [(210, 110), (110, 30), (30, 130), (130, 210)] {
        assert_eq!(rgba.get_pixel(x, y)[3], 255, "missing copy at {x},{y}");
    }
    assert_eq!(rgba.get_pixel(120, 120)[3], 0);
}

#[test]
fn an_invalid_pattern_count_cannot_offer_clearance_with_the_previous_copies() {
    use assembly_module::pattern::InstancePatternChange;
    use modeling_module::expression::{Expression, Units};
    let (mut f, doc, nested) = missing_axis();
    repair_axis(&mut f, nested);
    let count = |formula| Tx::EditPattern {
        id: id(12),
        change: InstancePatternChange::SetExpression(
            Number::Count,
            Some(Expression::new(formula, Units::default())),
        ),
    };
    f.change(nested, count("missing_count"));
    let cache = ModelCache::new(modules::kinds());
    let inner = cache
        .committed(&f.view(), nested)
        .unwrap()
        .output::<BuiltAssembly>()
        .unwrap();
    assert_eq!(inner.copies.len(), 3);
    assert_eq!(inner.input_errors.len(), 1);
    assert!(inner.pattern_errors.is_empty());
    assert_eq!(
        inspect(&f, doc, Section::Issues).unwrap()["items"],
        json!([{"severity":"error","kind":"placement","id":id(31)}])
    );
    assert_eq!(
        inspect(&f, doc, Section::Assembly).unwrap()["items"][1]["failed"],
        true
    );
    assert!(inspect(&f, doc, Section::Image).is_err());
    let unbound = f.view();
    f.change(nested, count("1 / 0"));
    assert!(design::batch::dependents(&cache, &unbound, &f.view()).is_err());
    check_clearance((f, doc));
}

#[test]
fn a_rigid_subassembly_with_a_failed_joint_or_link_cannot_claim_clearance() {
    let bad_joint = Tx::AddJoint(Joint {
        id: id(36),
        kind: JointKind::Revolute,
        first: origin(1),
        second: origin(1),
        together: true,
        ..Joint::default()
    });
    let bad_link = Tx::AddMotionLink(MotionLink {
        id: id(37),
        motion: LinkedMotion {
            sides: [36, 38].map(|n| {
                Some(LinkedValue {
                    joint: id(n),
                    number: Number::Angle,
                    per: 1.,
                    at: 0.,
                })
            }),
            ..LinkedMotion::default()
        },
        ..MotionLink::default()
    });
    for change in [bad_joint, bad_link] {
        let (mut f, doc, inner, _) = nested_parts();
        f.change(inner, change);
        let built = ModelCache::new(modules::kinds())
            .committed(&f.view(), inner)
            .unwrap()
            .output::<BuiltAssembly>()
            .unwrap();
        assert_eq!(built.link_errors.len() + built.joint_errors.len(), 1);
        assert!(built.position_failures.is_empty());
        assert_eq!(
            inspect(&f, doc, Section::Issues).unwrap()["items"],
            json!([{"severity":"error","kind":"position","id":id(31)}])
        );
        let report = inspect(&f, doc, Section::Assembly).unwrap();
        assert_eq!(report["items"][0]["failed"], false);
        assert_eq!(report["items"][1]["failed"], true);
        assert!(inspect(&f, doc, Section::Image).is_err());
        check_clearance((f, doc));
    }
}
