#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use common::Fixture;
use design_tools::{
    dependencies::{dependents, report, DependencyError},
    part_edit::{check_result, check_source_regions, plan},
    sketch_edit, PlanError,
};
use model_cache::ModelCache;
use modeling_module::{
    persistent_data::{BuiltModel, ModelingTransaction, PersistentData},
    ModelingModule,
};
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

struct Part {
    project: Fixture,
    doc: DocumentId,
    data: DataId,
    cache: ModelCache,
}

impl Part {
    fn new() -> Self {
        let mut project = Fixture::new();
        let (doc, data) = project.document::<ModelingModule>();
        Self {
            project,
            doc,
            data,
            cache: ModelCache::new(modules::kinds()),
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        self.project.view()
    }

    fn model(&self) -> Arc<BuiltModel> {
        self.cache.built(&self.view(), self.data).unwrap()
    }

    fn apply(
        &mut self,
        command: impl FnOnce(&PersistentData, &BuiltModel) -> (Vec<ModelingTransaction>, Uuid, Value),
    ) -> Uuid {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let (writes, id, _) = command(part.persistent, &self.model());
        for tx in writes {
            self.project.part_change(self.data, tx);
        }
        id
    }

    fn edit(&mut self, edit: Value) -> Uuid {
        let edit = serde_json::from_value(edit).unwrap();
        self.apply(|part, model| plan(part, model, &edit, Uuid::new_v4()).unwrap())
    }

    fn block(&mut self, x: f64, width: f64, depth: f64, mode: &str) -> Uuid {
        self.blocks(&[[x, 0.]], width, depth, mode)
    }

    fn blocks(&mut self, centers: &[[f64; 2]], width: f64, depth: f64, mode: &str) -> Uuid {
        let sketch = Uuid::new_v4();
        let create =
            serde_json::from_value(json!({"action":"create","plane":"xy","name":"Outline"}))
                .unwrap();
        self.apply(|part, model| sketch_edit::plan(part, model, &create, sketch).unwrap());
        for center in centers {
            let input = json!({"action":"rectangle","sketch":sketch,"anchor":"center",
                "xy_mm":center,"width_mm":width,"height_mm":width});
            let input = serde_json::from_value(input).unwrap();
            self.apply(|part, model| {
                sketch_edit::plan(part, model, &input, Uuid::new_v4()).unwrap()
            });
        }
        self.edit(
            json!({"action":"extrude","name":"Block","sketch":sketch,"mode":mode,"depth_mm":depth}),
        )
    }

    fn stock(&mut self) -> Uuid {
        self.block(0., 64., 5., "new_body");
        let boss = self.block(-10., 4., 7., "add");
        self.block(0., 6., 8., "add");
        boss
    }

    fn row(&mut self, boss: Uuid, spacing: f64) -> Uuid {
        self.edit(
            json!({"action":"linear_pattern","name":"Bosses","source":"feature",
            "step":boss,"axis":"x","count":3,"spacing_mm":spacing}),
        )
    }

    fn spacing(&mut self, step: Uuid, value: f64) {
        self.edit(
            json!({"action":"number","step":step,"field":"spacing","unit":"mm","value":value}),
        );
    }

    fn check_regions(&self, step: Uuid) -> Result<(), PlanError> {
        let view = self.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        check_source_regions(part.persistent, &self.model(), step)
    }

    fn rejected(&self, before: &Arc<ProjectView>, step: Uuid) {
        let after = self.view();
        let trial = report(&self.cache, before, &after).unwrap();
        assert_eq!(
            trial.introduced,
            [json!({"document":self.doc,"kind":"pattern_copy","step":step})]
        );
        assert!(matches!(dependents(&self.cache, before, &after),
            Err(DependencyError::Plan(PlanError::Design(message))) if message.contains("pattern")));
    }
}

#[test]
fn a_centered_body_cannot_disappear_from_a_multi_body_mirror() {
    check_centered_body(true);
    check_centered_body(false);
}

fn check_centered_body(new_body: bool) {
    use modeling_module::{
        operation::{
            pattern::{Pattern, PatternSource},
            sketch::{Plane, SketchPlane},
            ModelingOperation,
        },
        persistent_data::Create,
    };
    let mut part = Part::new();
    let first = part.block(-10., 4., 5., "new_body");
    part.block(-24., 4., 5., "new_body");
    let shift = part.edit(json!({"action":"move","name":"Shift","body_step":first,
        "translation_mm":[2,0,0]}));
    let bodies = part.model().bodies.iter().map(|b| b.id.clone()).collect();
    let mirror = Uuid::new_v4();
    part.project.part_change(
        part.data,
        ModelingTransaction::Create(Create {
            id: mirror,
            before: None,
            folder: None,
            name: "Pair".into(),
            part_number: None,
            joins_touching: true,
            operation: ModelingOperation::Pattern(Pattern::Mirror {
                source: PatternSource::Bodies { bodies, new_body },
                plane: SketchPlane::World(Plane::YZ),
            }),
        }),
    );
    let before = part.view();
    assert_eq!(part.model().body_count(), 4);
    part.check_regions(mirror).unwrap();
    let move_by = |x| json!({"action":"number","step":shift,"field":"x","unit":"mm","value":x});
    part.edit(move_by(10));
    let incomplete = part.model();
    assert_eq!(incomplete.body_count(), 3);
    assert!(
        incomplete.errors.is_empty()
            && incomplete.warnings.is_empty()
            && incomplete.notes.is_empty()
    );
    if new_body {
        assert!(matches!(
            part.check_regions(mirror),
            Err(PlanError::Design(_))
        ));
    }
    part.rejected(&before, mirror);
    let broken = part.view();
    part.edit(move_by(4));
    assert_eq!(part.model().body_count(), 4);
    part.accepted(&broken);

    part.block(0., 64., 7., "add");
    let covered = part.view();
    assert!(part.model().face_of_step(mirror).is_none());
    part.edit(move_by(10));
    part.rejected(&covered, mirror);
}

#[test]
fn each_face_of_a_desktop_extrusion_needs_a_copy() {
    use modeling_module::{
        operation::{
            extrude::{Extrude, ExtrudeExtent},
            ModelingOperation,
        },
        persistent_data::Create,
        topo::name::{CapSide, NameTag},
    };
    use occara::shape::Shape;

    let mut part = Part::new();
    part.block(0., 64., 5., "new_body");
    let pads = part.blocks(&[[-10., 0.], [-10., 12.]], 4., 7., "add");
    let model = part.model();
    let faces: Vec<_> = model
        .shape
        .faces()
        .filter_map(|face| {
            let shape = Shape::from_face(&face);
            let name = model.names.name_of(&shape)?;
            if name.step == pads
                && matches!(
                    name.tag,
                    NameTag::ExtrudeCap {
                        side: CapSide::End,
                        ..
                    }
                )
            {
                model.names.reference(&shape, &model.shape)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(faces.len(), 2);
    let pair = Uuid::new_v4();
    part.project.part_change(
        part.data,
        ModelingTransaction::Create(Create {
            id: pair,
            before: None,
            folder: None,
            name: "Pair".into(),
            part_number: None,
            joins_touching: true,
            operation: ModelingOperation::Extrude(Extrude {
                extent: ExtrudeExtent::Blind { depth: 2. },
                faces,
                ..Extrude::default()
            }),
        }),
    );
    part.block(0., 64., 7., "add");
    part.block(0., 6., 10., "add");
    let row = part.row(pair, 16.);
    let before = part.view();
    let complete = part.model();
    part.check_regions(row).unwrap();
    part.spacing(row, 10.);
    let incomplete = part.model();
    assert!(
        incomplete.errors.is_empty()
            && incomplete.warnings.is_empty()
            && incomplete.notes.is_empty()
    );
    assert!((complete.shape.volume() - incomplete.shape.volume() - 32.).abs() < 1e-6);
    assert!(matches!(part.check_regions(row), Err(PlanError::Design(_))));
    part.rejected(&before, row);
    let broken = part.view();
    part.spacing(row, 17.);
    part.accepted(&broken);
}

#[test]
fn each_region_of_a_copied_feature_must_leave_evidence() {
    let mut part = Part::new();
    part.block(0., 64., 5., "new_body");
    let boss = part.blocks(&[[-10., 0.], [-10., 12.]], 4., 7., "add");
    part.block(0., 6., 8., "add");
    let row = part.row(boss, 16.);
    let before = part.view();
    let complete = part.model();
    check_result(&complete, row, 3).unwrap();
    part.check_regions(row).unwrap();
    part.spacing(row, 10.);
    let incomplete = part.model();
    assert!(
        incomplete.errors.is_empty()
            && incomplete.warnings.is_empty()
            && incomplete.notes.is_empty()
    );
    assert!((complete.shape.volume() - incomplete.shape.volume() - 32.).abs() < 1e-6);
    assert!(matches!(part.check_regions(row), Err(PlanError::Design(_))));
    part.rejected(&before, row);
    let broken = part.view();
    part.spacing(row, 17.);
    part.accepted(&broken);

    // Both rows are now covered. Only the pattern boundary can say which
    // region disappeared when the spacing changed.
    part.block(0., 60., 9., "add");
    let covered = part.view();
    assert!(part.model().face_of_step(row).is_none());
    part.spacing(row, 10.);
    part.rejected(&covered, row);
}

#[test]
fn losing_the_other_region_at_the_same_position_is_a_regression() {
    let mut part = Part::new();
    part.block(0., 64., 5., "new_body");
    let boss = part.blocks(&[[-10., 0.], [-10., 12.]], 2., 7., "add");
    part.blocks(&[[0., 0.], [6., 12.]], 4., 8., "add");
    let row = part.row(boss, 10.);
    assert!(matches!(part.check_regions(row), Err(PlanError::Design(_))));
    let before = part.view();
    let volume = part.model().shape.volume();
    part.spacing(row, 16.);
    assert!((part.model().shape.volume() - volume).abs() < 1e-6);
    part.rejected(&before, row);
}

#[test]
fn merging_adjacent_profiles_and_copying_through_cuts_preserve_the_intended_regions() {
    for (mode, depth, offset) in [("add", 7., 4.), ("subtract", 5., 12.)] {
        let mut part = Part::new();
        part.block(0., 64., 5., "new_body");
        let source = part.blocks(&[[-10., 0.], [-10., offset]], 4., depth, mode);
        let row = part.row(source, 16.);
        check_result(&part.model(), row, 3).unwrap();
        part.check_regions(row).unwrap();
        let before = part.view();
        part.spacing(row, 17.);
        part.accepted(&before);
    }
}

#[test]
fn an_unselected_region_is_not_a_missing_copy() {
    use modeling_module::operation::{
        extrude::{ExtrudeChange, RegionSelection},
        ModelingChange, ModelingOperation,
    };
    let mut part = Part::new();
    part.block(0., 64., 5., "new_body");
    let boss = part.blocks(&[[-10., 0.], [-10., 12.]], 4., 7., "add");
    let built = part.model();
    let view = part.view();
    let source = view.open_data_by_id::<ModelingModule>(part.data).unwrap();
    let step = source
        .persistent
        .steps()
        .iter()
        .find(|step| step.id == boss)
        .unwrap();
    let ModelingOperation::Extrude(extrude) = &step.operation else {
        panic!("The boss is a sketch extrusion");
    };
    let (sketch, solved) = built
        .sketches
        .iter()
        .find(|(id, _)| *id == extrude.sketch_id)
        .unwrap();
    let profile = modeling_module::profile::build_profile(*sketch, solved);
    assert_eq!(profile.regions.len(), 2);
    let one = &profile.regions[0];
    let selected = RegionSelection::Regions(vec![profile.pick(one, one.probe)]);
    part.project.part_change(
        part.data,
        ModelingTransaction::Edit {
            step_id: boss,
            change: ModelingChange::Extrude(ExtrudeChange::SetRegions(selected)),
        },
    );
    let row = part.row(boss, 16.);
    check_result(&part.model(), row, 3).unwrap();
    part.check_regions(row).unwrap();
    let before = part.view();
    part.spacing(row, 17.);
    part.accepted(&before);
}

#[test]
fn a_hole_with_two_centers_leaves_two_distinct_copies_per_position() {
    let mut part = Part::new();
    part.block(0., 64., 5., "new_body");
    let hole = part.edit(
        json!({"action":"through_hole","name":"Bores","diameter_mm":4,
        "centers_mm":[[-10,0],[-10,12]],"plane":"xy"}),
    );
    part.block(0., 6., 5., "subtract");
    let row = part.row(hole, 16.);
    check_result(&part.model(), row, 3).unwrap();
    part.check_regions(row).unwrap();
    let before = part.view();
    part.spacing(row, 10.);
    part.rejected(&before, row);
}

#[test]
fn a_numeric_edit_can_silently_hide_the_middle_boss() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let before = part.view();
    let complete = part.model();
    check_result(&complete, row, 3).unwrap();
    part.spacing(row, 10.);
    let incomplete = part.model();
    assert!(
        incomplete.errors.is_empty()
            && incomplete.warnings.is_empty()
            && incomplete.notes.is_empty()
    );
    assert!((complete.shape.volume() - incomplete.shape.volume() - 4. * 4. * 2.).abs() < 1e-6);
    assert!(check_result(&incomplete, row, 3).is_err());
    part.rejected(&before, row);
}

impl Part {
    fn accepted(&self, before: &Arc<ProjectView>) {
        let after = self.view();
        let trial = report(&self.cache, before, &after).unwrap();
        assert!(trial.introduced.is_empty(), "{trial:?}");
        dependents(&self.cache, before, &after).unwrap();
    }

    fn link(&mut self, step: Uuid, expression: &str) {
        self.edit(json!({"action":"expression","step":step,"field":"spacing",
            "unit":"mm","expression":expression}));
    }

    fn pitch(&mut self, expression: &str) -> Uuid {
        self.edit(json!({"action":"add_parameter","name":"pitch","expression":expression}))
    }
}

#[test]
fn replacing_a_formula_and_changing_a_parameter_are_checked_at_their_resolved_values() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let pitch = part.pitch("8 mm");
    part.link(row, "pitch * 2");
    let before = part.view();
    part.link(row, "pitch + 2 mm");
    part.rejected(&before, row);
    let broken = part.view();
    part.link(row, "pitch * 2");
    part.accepted(&broken);
    let before = part.view();
    part.edit(json!({"action":"edit_parameter","parameter":pitch,"expression":"5 mm"}));
    part.rejected(&before, row);
}

#[test]
fn a_new_pattern_can_lose_a_copy_later_in_the_same_batch() {
    let mut part = Part::new();
    let boss = part.stock();
    let before = part.view();
    let row = part.row(boss, 16.);
    check_result(&part.model(), row, 3).unwrap();
    part.spacing(row, 10.);
    part.rejected(&before, row);
    // A final correction in the same change restores every requested copy.
    part.spacing(row, 17.);
    part.accepted(&before);
}

#[test]
fn a_later_extrusion_can_consume_all_the_faces_of_a_complete_or_incomplete_pattern() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let original = part.view();
    part.block(0., 60., 9., "add");
    assert!(part.model().face_of_step(row).is_none());
    part.accepted(&original);
    let before = part.view();
    part.spacing(row, 17.);
    assert!(part.model().face_of_step(row).is_none());
    part.accepted(&before);
    let before = part.view();
    part.spacing(row, 10.);
    assert!(part.model().face_of_step(row).is_none());
    part.rejected(&before, row);
}

#[test]
fn a_repair_must_not_lose_a_different_position_of_the_same_pattern() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 10.);
    let first_missing = part.view();
    // At 5 mm the first copy is beside the blocker but the last one is inside it.
    part.spacing(row, 5.);
    part.rejected(&first_missing, row);
    let last_missing = part.view();
    part.edit(json!({"action":"number","step":row,"field":"count","unit":"count","value":2}));
    check_result(&part.model(), row, 2).unwrap();
    part.accepted(&last_missing);
    let before = part.view();
    part.edit(json!({"action":"expression","step":row,"field":"count","unit":"count","expression":"1 + 2"}));
    part.rejected(&before, row);
}

#[test]
fn a_suppressed_pattern_is_ignored_until_it_is_reactivated() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 10.);
    let broken = part.view();
    part.edit(json!({"action":"suppress","step":row,"suppressed":true}));
    part.accepted(&broken);
    let suppressed = part.view();
    part.edit(json!({"action":"suppress","step":row,"suppressed":false}));
    part.rejected(&suppressed, row);
}

#[test]
fn validation_reports_the_lost_copy_without_changing_the_project() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let pitch = part.pitch("11.2 mm");
    part.link(row, "pitch");
    check_result(&part.model(), row, 3).unwrap();
    let before = part.view();
    let result = design_tools::validation::check(
        part.project.project(),
        part.project.registry(),
        &part.cache,
        part.doc.uuid(),
        Some(pitch),
    )
    .unwrap();
    let smaller = &result["trials"][0];
    assert_eq!(smaller["percent"], -10);
    assert_eq!(smaller["status"], "dependency_failed", "{result}");
    assert_eq!(
        smaller["introduced"],
        json!([{"document":part.doc,"kind":"pattern_copy","step":row}])
    );
    assert_eq!(result["trials"][1]["introduced"], json!([]));
    assert!(part.view().outdated_since(&before).is_empty());
}

impl Part {
    fn assembly_edit(&mut self, doc: DocumentId, input: Value) {
        let plan = design_tools::assembly_edit::plan(
            self.project.project(),
            self.project.registry(),
            &self.cache,
            doc.uuid(),
            &serde_json::from_value(input).unwrap(),
            Uuid::new_v4(),
        )
        .unwrap();
        for write in plan.writes {
            self.project.change(plan.data, write);
        }
    }

    fn placement_rejected(&self, before: &Arc<ProjectView>, doc: DocumentId, instance: Uuid) {
        let after = self.view();
        let trial = report(&self.cache, before, &after).unwrap();
        assert_eq!(
            trial.introduced,
            [json!({"document":doc,"kind":"pattern_copy"})]
        );
        assert_eq!(
            trial.diagnostics,
            [json!({"document":doc,"kind":"pattern_copy","severity":"error","id":instance})]
        );
        assert!(matches!(dependents(&self.cache, before, &after),
            Err(DependencyError::Plan(PlanError::Design(message))) if message.contains("pattern")));
    }
}

#[test]
fn setting_and_resetting_a_placement_override_checks_the_effective_pattern() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let pitch = part.pitch("16 mm");
    part.link(row, "pitch");
    let (doc, assembly) = part.project.document::<assembly_module::AssemblyModule>();
    part.project.place(assembly, 10, part.data, 0.);
    let instance = Uuid::from_u128(10);
    let set = |expression| {
        json!({"action":"set_override","instance":instance,
        "parameter":pitch,"expression":expression})
    };
    let before = part.view();
    part.assembly_edit(doc, set("10 mm"));
    check_result(&part.model(), row, 3).unwrap();
    part.placement_rejected(&before, doc, instance);
    let broken = part.view();
    part.assembly_edit(doc, set("17 mm"));
    part.accepted(&broken);

    // Reverting to the source can also introduce a failure in the placement.
    part.edit(json!({"action":"edit_parameter","parameter":pitch,"expression":"10 mm"}));
    let before = part.view();
    part.assembly_edit(
        doc,
        json!({"action":"reset_override","instance":instance,"parameter":pitch}),
    );
    part.placement_rejected(&before, doc, instance);
}

#[test]
fn a_source_parameter_edit_can_hide_a_boss_only_in_the_placed_part() {
    let mut part = Part::new();
    let boss = part.stock();
    let row = part.row(boss, 16.);
    let pitch = part.pitch("16 mm");
    let extra = part.edit(json!({"action":"add_parameter","name":"extra","expression":"0 mm"}));
    part.link(row, "pitch + extra");
    let (doc, assembly) = part.project.document::<assembly_module::AssemblyModule>();
    part.project.place(assembly, 10, part.data, 0.);
    let instance = Uuid::from_u128(10);
    part.assembly_edit(
        doc,
        json!({"action":"set_override","instance":instance,
        "parameter":extra,"expression":"-4 mm"}),
    );
    let before = part.view();
    part.edit(json!({"action":"edit_parameter","parameter":pitch,"expression":"14 mm"}));
    check_result(&part.model(), row, 3).unwrap();
    part.placement_rejected(&before, doc, instance);
}

#[test]
fn each_revolved_groove_of_a_desktop_pattern_must_still_cut_at_every_position() {
    use modeling_module::operation::{
        extrude::{ExtrudeMode, RegionSelection},
        pattern::{Axis, Pattern, PatternSource, WorldAxis},
        revolve::Revolve,
        sketch::{Point2D, Sketch, SketchEntity, SketchPoint},
        ModelingOperation,
    };
    let mut part = Part::new();
    part.block(0., 64., 10., "new_body");
    let mut section = Sketch::default();
    for (id, y) in [(10, 2.), (20, 6.)] {
        let center = Uuid::from_u128(id);
        section.points.push((
            center,
            SketchPoint {
                pos: Point2D::new(-10., y),
                fixed: false,
            },
        ));
        section.entities.push((
            Uuid::from_u128(id + 1),
            SketchEntity::Circle {
                center,
                radius: 0.5,
            },
        ));
    }
    let sketch = Uuid::from_u128(70);
    let profile = modeling_module::profile::build_profile(sketch, &section);
    let regions = RegionSelection::Regions(
        profile
            .regions
            .iter()
            .map(|r| profile.pick(r, r.probe))
            .collect(),
    );
    part.project
        .step(part.data, 70, ModelingOperation::Sketch(section));
    part.project.step(
        part.data,
        71,
        ModelingOperation::Revolve(Revolve {
            sketch_id: sketch,
            mode: ExtrudeMode::Subtract,
            regions,
            angle: std::f64::consts::PI,
            axis: Some(Axis::world(WorldAxis::X)),
            ..Revolve::default()
        }),
    );
    // At 10 mm spacing this pocket swallows just the inner groove.
    part.block(0., 8., 4., "subtract");
    part.project.step(
        part.data,
        72,
        ModelingOperation::Pattern(Pattern::Linear {
            source: PatternSource::Features(vec![Uuid::from_u128(71)]),
            direction: Axis::world(WorldAxis::X),
            count: 3,
            spacing: 16.,
            second: None,
        }),
    );
    let row = Uuid::from_u128(72);
    let before = part.view();
    check_result(&part.model(), row, 3).unwrap();
    part.check_regions(row).unwrap();
    part.spacing(row, 10.);
    let incomplete = part.model();
    assert!(incomplete.errors.is_empty(), "{:?}", incomplete.errors);
    assert!(matches!(part.check_regions(row), Err(PlanError::Design(_))));
    part.rejected(&before, row);
}
