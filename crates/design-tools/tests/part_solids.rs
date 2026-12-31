#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use common::Fixture;
use design_tools::{
    commands::{part_edit::Edit, sketch_edit::Edit as SketchEdit},
    dependencies::{dependents, report, DependencyError},
    part_edit, sketch_edit, PlanError,
};
use model_cache::ModelCache;
use modeling_module::{
    body::Body,
    operation::{
        extrude::ExtrudeMode,
        loft::Loft,
        pattern::{Pattern, PatternChange},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, ModelingTransaction as Tx, PersistentData},
    ModelingModule,
};
use module::DataSection;
use project::{Change, ChangeBuilder, DataId, DocumentId, Project, ProjectView};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

#[derive(Default, Clone)]
struct Part {
    data: PersistentData,
    aliases: BTreeMap<String, Uuid>,
    writes: Vec<Tx>,
}

impl Part {
    fn apply(&mut self, alias: &str, id: Uuid, writes: Vec<Tx>) {
        assert!(self.aliases.insert(alias.to_owned(), id).is_none());
        for tx in writes {
            self.data.apply(tx.clone());
            self.writes.push(tx);
        }
    }

    fn sketch(&mut self, alias: &str, input: Value) {
        let mut edit: SketchEdit = serde_json::from_value(input).unwrap();
        assert!(edit.resolve(|name| self.aliases.get(name).copied()));
        let (writes, id, _) =
            sketch_edit::plan(&self.data, &self.data.build(), &edit, Uuid::new_v4()).unwrap();
        self.apply(alias, id, writes);
    }

    fn section(&mut self, name: &str, z: f64, corner: [f64; 2], size: [f64; 2]) {
        self.sketch(
            name,
            json!({"action":"create","name":name,"plane":"xy","offset_mm":z}),
        );
        self.sketch(
            &format!("{name}_corner"),
            json!({"action":"rectangle","sketch":{"ref":name},"anchor":"corner",
                "xy_mm":corner,"width_mm":size[0],"height_mm":size[1]}),
        );
    }

    fn create(&mut self, name: &str, mut input: Value) {
        input["name"] = json!(name);
        let mut edit: Edit = serde_json::from_value(input).unwrap();
        assert!(edit.valid());
        assert!(edit.selections().is_empty());
        assert!(edit.resolve(|alias| self.aliases.get(alias).copied()));
        let model = self.data.build();
        let seed = Uuid::new_v4();
        let plan = || part_edit::plan(&self.data, &model, &edit, seed).unwrap();
        let (writes, id, result) = plan();
        assert_eq!(id, seed);
        assert_eq!(result, json!({"object":seed}));
        assert_eq!(writes, plan().0);
        let [Tx::Create(step)] = writes.as_slice() else {
            panic!("Each solid feature must append exactly one step.");
        };
        assert_eq!(step.id, seed);
        assert_eq!(step.name, name);
        assert!(step.joins_touching && step.folder.is_none() && step.before.is_none());
        assert_eq!(
            step.part_number.is_some(),
            matches!(edit, Edit::Extrude { .. } | Edit::Loft { .. })
        );
        self.apply(name, id, writes);
    }

    fn block(&mut self, name: &str, corner: [f64; 2], size: [f64; 3]) {
        let sketch = format!("{name}_profile");
        self.section(&sketch, 0., corner, [size[0], size[1]]);
        self.create(
            name,
            json!({"action":"extrude","mode":"new_body","depth_mm":size[2],"sketch":{"ref":sketch}}),
        );
    }

    fn model(&self, count: usize) -> BuiltModel {
        let model = self.data.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        assert_eq!(model.bodies.len(), count);
        assert!(model
            .bodies
            .iter()
            .all(|body| body.shape.is_valid() && body.shape.is_closed_solid()));
        model
    }

    fn body<'a>(&self, model: &'a BuiltModel, name: &str) -> &'a Body {
        model
            .bodies
            .iter()
            .find(|b| b.id.step == self.aliases[name])
            .unwrap()
    }

    fn rejected(&self, input: Value) -> PlanError {
        let edit: Edit = serde_json::from_value(input).unwrap();
        part_edit::plan(&self.data, &self.data.build(), &edit, Uuid::new_v4()).unwrap_err()
    }

    fn check_replay(&self) {
        let registry = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&registry).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut changes, "/Part".try_into().unwrap())
            .primary;
        for tx in &self.writes {
            changes.push(Change::new_transaction::<ModelingModule>(data, tx.clone()));
        }
        project.apply_changes(changes, &registry).unwrap();
        let bytes = project.to_bytes(&registry).unwrap();
        let reopened = Project::from_bytes(&bytes, &registry).unwrap();
        let view = reopened.create_view(&registry).unwrap();
        let saved = view
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent;
        assert_eq!(saved, &self.data);
        let rebuilt = saved.build();
        assert!(rebuilt.errors.is_empty(), "{:?}", rebuilt.errors);
        close(rebuilt.shape.volume(), self.data.build().shape.volume());
    }
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
}

#[test]
fn loft_keeps_section_order_and_rebuilds_after_an_offset_change() {
    let mut p = Part::default();
    p.section("base", 0., [-10., -10.], [20., 20.]);
    p.section("top", 12., [-5., -5.], [10., 10.]);
    p.create(
        "taper",
        json!({"action":"loft","sections":[{"ref":"top"},{"ref":"base"}],"mode":"new_body"}),
    );
    let step = p.data.steps().last().unwrap();
    assert_eq!(step.part_number, Some(1));
    assert_eq!(
        step.operation,
        ModelingOperation::Loft(Loft {
            sections: vec![p.aliases["top"], p.aliases["base"]],
            mode: ExtrudeMode::NewBody,
            owns_faces: true,
            ..Loft::new()
        })
    );
    // A square frustum of height h has volume h * (20² + 20*10 + 10²) / 3.
    let before = p.model(1);
    close(before.shape.volume(), 2800.);
    p.sketch(
        "raise",
        json!({"action":"offset","sketch":{"ref":"top"},"offset_mm":18.}),
    );
    let after = p.model(1);
    close(after.shape.volume(), 4200.);
    assert_eq!(before.bodies[0].id, after.bodies[0].id);
    p.check_replay();
}

#[test]
fn loft_can_join_or_cut_a_body() {
    let mut p = Part::default();
    p.block("plate", [0., 0.], [10., 10., 5.]);
    p.section("lower", 0., [3., 3.], [4., 4.]);
    p.section("upper", 9., [3., 3.], [4., 4.]);
    for (mode, volume) in [("add", 564.), ("subtract", 420.)] {
        let mut trial = p.clone();
        trial.create(
            "loft",
            json!({"action":"loft","sections":[p.aliases["lower"],p.aliases["upper"]],"mode":mode}),
        );
        let model = trial.model(1);
        close(trial.body(&model, "plate").shape.volume(), volume);
    }
}

#[test]
fn a_moved_tool_combines_with_the_chosen_body_in_all_three_modes() {
    let mut p = Part::default();
    p.block("tool", [20., 0.], [10.; 3]);
    p.block("base", [0., 0.], [10.; 3]);
    let original = p.model(2);
    p.create(
        "shift",
        json!({"action":"move","body_step":{"ref":"tool"},"translation_mm":[-13,0,0]}),
    );
    let moved = p.model(2);
    let tool = p.body(&moved, "tool");
    assert_eq!(p.body(&original, "tool").id, tool.id);
    close(tool.shape.exact_box().unwrap().0[0], 7.);
    close(p.body(&moved, "base").shape.exact_box().unwrap().0[0], 0.);
    for (mode, volume, keep) in [
        ("add", 1700., false),
        ("subtract", 700., false),
        ("intersect", 300., false),
        ("subtract", 700., true),
    ] {
        let mut trial = p.clone();
        trial.create(
            "merge",
            json!({"action":"combine","target_step":{"ref":"base"},
            "tool_steps":[{"ref":"tool"}],"mode":mode,"keep_tools":keep}),
        );
        let after = trial.model(1 + usize::from(keep));
        let target = trial.body(&after, "base");
        assert_eq!(target.id, p.body(&original, "base").id);
        close(target.shape.volume(), volume);
        if keep {
            assert_eq!(trial.body(&after, "tool").id, tool.id);
            close(trial.body(&after, "tool").shape.volume(), 1000.);
            trial.check_replay();
        } else {
            let stale = json!({"action":"move","body_step":tool.id.step,"translation_mm":[1,0,0],"name":"Gone"});
            assert_eq!(trial.rejected(stale), PlanError::Stale);
        }
    }
}

#[test]
fn editing_a_move_rotates_the_selected_body_about_its_own_center() {
    let mut p = Part::default();
    p.block("other", [-12., 0.], [2.; 3]);
    p.block("stock", [16., -2.], [8., 4., 6.]);
    p.create(
        "shift",
        json!({"action":"move","body_step":{"ref":"stock"},"translation_mm":[3,0,0]}),
    );
    let moved = p.model(2);
    let edit = serde_json::from_value(json!({"action":"number","step":p.aliases["shift"],
        "field":"rotate_z","value":90,"unit":"deg"}))
    .unwrap();
    let (writes, output, _) = part_edit::plan(&p.data, &moved, &edit, Uuid::new_v4()).unwrap();
    assert_eq!(output, p.aliases["shift"]);
    p.apply("turn", output, writes);
    let turned = p.model(2);
    let (min, max) = p.body(&turned, "stock").shape.exact_box().unwrap();
    // Turning an 8 by 4 block swaps its widths, keeping the shifted center at (23, 0).
    close(min[0], 21.);
    close(max[0], 25.);
    close(min[1], -4.);
    close(max[1], 4.);
    let ModelingOperation::Move(movement) = &p.data.steps().last().unwrap().operation else {
        panic!("Expected a Move step.");
    };
    for (actual, expected) in movement.pivot.iter().zip([20., 0., 3.]) {
        close(*actual, expected);
    }
    p.check_replay();
}

fn loft_with_cutters(second: [i32; 2]) -> Part {
    let mut p = Part::default();
    for (name, z, [x, y], radius) in [
        ("base", 0, [0, 0], 16),
        ("tip", 24, [0, 0], 10),
        ("a", -1, [-4, 0], 2),
        ("b", -1, second, 2),
    ] {
        p.sketch(
            name,
            json!({"action":"create","name":name,"plane":"xy","offset_mm":z}),
        );
        p.sketch(
            &format!("{name}_center"),
            json!({"action":"round_profile","sketch":{"ref":name},"x_mm":x,"y_mm":y,"radius_mm":radius}),
        );
    }
    p.create(
        "blank",
        json!({"action":"loft","sections":[{"ref":"base"},{"ref":"tip"}],"mode":"new_body"}),
    );
    for (name, sketch) in [("left", "a"), ("right", "b")] {
        p.create(
            name,
            json!({"action":"extrude","mode":"new_body","depth_mm":26,"sketch":{"ref":sketch}}),
        );
    }
    p
}

#[test]
fn a_cut_cannot_consume_a_tool_that_misses_or_only_touches_the_loft() {
    // At (18, 0) the cutter grazes the radius 16 bottom rim. At (14, 14)
    // the bounding boxes overlap, but the solids do not touch.
    for position in [[30, 0], [18, 0], [14, 14]] {
        let p = loft_with_cutters(position);
        let (left, right) = (p.aliases["left"], p.aliases["right"]);
        for tools in [vec![left, right], vec![right, left], vec![right]] {
            let input = json!({"action":"combine","name":"Bore","target_step":p.aliases["blank"],
                "tool_steps":tools,"mode":"subtract","keep_tools":false});
            assert!(matches!(p.rejected(input), PlanError::Design(_)));
        }
        p.model(3);
    }
}

#[test]
fn a_loft_with_two_bores_keeps_its_identity_through_both_transforms() {
    let mut p = loft_with_cutters([4, 0]);
    let stock = p.model(3);
    p.create(
        "bore",
        json!({"action":"combine","target_step":{"ref":"blank"},
            "tool_steps":[{"ref":"right"},{"ref":"left"}],"mode":"subtract","keep_tools":false}),
    );
    let ModelingOperation::Combine(cut) = &p.data.steps().last().unwrap().operation else {
        panic!("Expected a Combine step.");
    };
    assert_eq!(cut.target.as_ref(), Some(&p.body(&stock, "blank").id));
    assert_eq!(
        cut.tools,
        ["right", "left"].map(|tool| p.body(&stock, tool).id.clone())
    );
    p.create(
        "center",
        json!({"action":"move","body_step":{"ref":"blank"},"translation_mm":[0,0,-12]}),
    );
    p.create(
        "enlarge",
        json!({"action":"scale","body_steps":[{"ref":"blank"}],"center":"origin","factor":1.25}),
    );
    let result = p.model(1);
    let solid = p.body(&result, "blank");
    assert_eq!(solid.id, p.body(&stock, "blank").id);
    let (min, max) = solid.shape.exact_box().unwrap();
    close(min[2], -15.);
    close(max[2], 15.);
    // The conical frustum loses two cylindrical bores before scaling.
    let volume = std::f64::consts::PI * 24. * ((256. + 160. + 100.) / 3. - 2. * 4.);
    close(solid.shape.volume(), volume * 1.25_f64.powi(3));
    p.check_replay();
}

#[test]
fn scale_uses_the_world_origin_or_the_box_around_all_requested_bodies() {
    let mut p = Part::default();
    p.block("left", [0., 0.], [2.; 3]);
    p.block("right", [10., 0.], [2.; 3]);
    let before = p.model(2);
    for (center, left, right) in [("bodies", 3., 8.), ("origin", 0., 5.)] {
        let mut trial = p.clone();
        trial.create(
            "shrink",
            json!({"action":"scale","body_steps":[{"ref":"right"},{"ref":"left"}],
            "center":center,"factor":0.5}),
        );
        let after = trial.model(2);
        for (alias, x) in [("left", left), ("right", right)] {
            let body = trial.body(&after, alias);
            assert_eq!(body.id, p.body(&before, alias).id);
            close(body.shape.volume(), 1.);
            close(body.shape.exact_box().unwrap().0[0], x);
        }
        let edit = serde_json::from_value(json!({"action":"number","step":trial.aliases["shrink"],
            "field":"factor","value":2,"unit":"scalar"}))
        .unwrap();
        let (writes, output, _) =
            part_edit::plan(&trial.data, &after, &edit, Uuid::new_v4()).unwrap();
        assert_eq!(output, trial.aliases["shrink"]);
        trial.apply("resize", output, writes);
        close(trial.model(2).shape.volume(), 128.);
        trial.check_replay();
    }
}

#[test]
fn a_creator_with_several_bodies_or_a_cut_piece_cannot_identify_a_whole_body() {
    let mut p = Part::default();
    p.section("pair", 0., [0., 0.], [2., 2.]);
    p.sketch(
        "another",
        json!({"action":"rectangle","sketch":{"ref":"pair"},"anchor":"corner",
        "xy_mm":[5,0],"width_mm":2,"height_mm":2}),
    );
    p.create(
        "both",
        json!({"action":"extrude","sketch":{"ref":"pair"},"mode":"new_body","depth_mm":2}),
    );
    let built = p.model(2);
    assert!(built.bodies.iter().all(|b| b.id.step == p.aliases["both"]));
    let translate =
        |id| json!({"action":"move","body_step":id,"name":"Move","translation_mm":[1,0,0]});
    assert!(matches!(
        p.rejected(translate(p.aliases["both"])),
        PlanError::Design(_)
    ));

    let mut split = Part::default();
    split.block("base", [0., 0.], [10.; 3]);
    split.block("blade", [4., -1.], [2., 12., 12.]);
    split.create(
        "cut",
        json!({"action":"combine","target_step":{"ref":"base"},
        "tool_steps":[{"ref":"blade"}],"mode":"subtract","keep_tools":false}),
    );
    let built = split.model(2);
    for body in &built.bodies {
        assert!(built.piece_mark(&body.id).is_some());
        assert!(matches!(
            split.rejected(translate(body.id.step)),
            PlanError::Design(_)
        ));
    }
}

#[test]
fn loft_rejects_missing_suppressed_empty_and_multiple_regions() {
    let mut p = Part::default();
    p.section("bottom", 0., [0., 0.], [2., 2.]);
    p.sketch(
        "top",
        json!({"action":"create","plane":"xy","offset_mm":4,"name":"Top"}),
    );
    let loft = |id| json!({"action":"loft","name":"Loft","sections":[p.aliases["bottom"],id],"mode":"new_body"});
    let input = loft(p.aliases["top"]);
    assert_eq!(p.rejected(loft(Uuid::new_v4())), PlanError::Stale);
    assert!(matches!(p.rejected(input.clone()), PlanError::Design(_)));
    for (name, x) in [("first", 0.), ("second", 5.)] {
        p.sketch(
            name,
            json!({"action":"rectangle","sketch":{"ref":"top"},"anchor":"corner",
            "xy_mm":[x,0],"width_mm":2,"height_mm":2}),
        );
    }
    assert!(matches!(p.rejected(input.clone()), PlanError::Design(_)));
    p.data.apply(Tx::Suppress {
        step_id: p.aliases["top"],
        suppressed: true,
    });
    assert_eq!(
        p.rejected(input).to_string(),
        "The sketch is suppressed. Turn it on with suppress before using it."
    );
}

#[test]
fn a_missing_input_or_failed_build_never_yields_a_partial_plan() {
    let mut p = Part::default();
    p.block("base", [0., 0.], [4.; 3]);
    p.block("tool", [2., 0.], [4.; 3]);
    let (base, tool) = (p.aliases["base"], p.aliases["tool"]);
    let gone = Uuid::new_v4();
    for input in [
        json!({"action":"combine","name":"Join","target_step":base,"tool_steps":[tool,gone],
            "mode":"add","keep_tools":false}),
        json!({"action":"scale","name":"Shrink","body_steps":[base,gone],"factor":0.5,"center":"origin"}),
        json!({"action":"move","name":"Shift","body_step":p.aliases["base_profile"],"translation_mm":[1,0,0]}),
    ] {
        assert_eq!(p.rejected(input), PlanError::Stale);
    }
    let input = json!({"action":"move","name":"Shift","body_step":base,"translation_mm":[0,1,0]});
    let edit = serde_json::from_value(input.clone()).unwrap();
    let model = p.model(2);
    for seed in [base, Uuid::nil()] {
        assert_eq!(
            part_edit::plan(&p.data, &model, &edit, seed).unwrap_err(),
            PlanError::Invalid
        );
    }
    p.data.apply(Tx::Suppress {
        step_id: p.aliases["tool_profile"],
        suppressed: true,
    });
    assert!(!p.data.build().errors.is_empty());
    assert_eq!(p.rejected(input), PlanError::Failed);
}

#[test]
fn a_preview_or_a_body_from_another_document_cannot_supply_a_move() {
    let mut part = Part::default();
    part.block("stock", [0., 0.], [4.; 3]);
    let stock = part.aliases["stock"];
    let mut model = part.model(1);
    let edit = serde_json::from_value(
        json!({"action":"move","name":"Shift","body_step":stock,"translation_mm":[0,1,0]}),
    )
    .unwrap();
    let error = |data: &PersistentData, built: &BuiltModel| {
        part_edit::plan(data, built, &edit, Uuid::new_v4()).unwrap_err()
    };
    let mut other = Part::default();
    other.block("stock", [0., 0.], [4.; 3]);
    assert_eq!(error(&other.data, &other.model(1)), PlanError::Stale);
    assert_eq!(error(&other.data, &model), PlanError::Stale);
    model.unpreviewed_bodies = Some(model.bodies.clone());
    assert_eq!(error(&part.data, &model), PlanError::Failed);
    model.unpreviewed_bodies = None;
    part.data.apply(Tx::Suppress {
        step_id: stock,
        suppressed: true,
    });
    // The old build still contains stock. The active Part no longer does.
    assert_eq!(error(&part.data, &model), PlanError::Stale);
    assert_eq!(error(&part.data, &part.model(0)), PlanError::Stale);
}

// Rebuild and compare actual project revisions. The native Combine can
// succeed and consume both tools when only one hole remains.
struct CutTrial {
    project: Fixture,
    doc: DocumentId,
    data: DataId,
    cache: ModelCache,
    before_cut: Arc<ProjectView>,
    left: Uuid,
    right: Uuid,
    cut: Uuid,
}

impl CutTrial {
    fn new(keep_tools: bool) -> Self {
        let mut p = loft_with_cutters([4, 0]);
        for (alias, body, x) in [("shift_left", "left", -1), ("shift_right", "right", 1)] {
            p.create(
                alias,
                json!({"action":"move","body_step":{"ref":body},"translation_mm":[x,0,0]}),
            );
        }
        p.create(
            "bore",
            json!({"action":"combine","target_step":{"ref":"blank"},
                "tool_steps":[{"ref":"left"},{"ref":"right"}],"mode":"subtract","keep_tools":keep_tools}),
        );
        let mut project = Fixture::new();
        let (doc, data) = project.document::<ModelingModule>();
        let cut = p.writes.pop().expect("Combine appended one step");
        for tx in p.writes {
            project.part_change(data, tx);
        }
        let before_cut = project.view();
        project.part_change(data, cut);
        Self {
            project,
            doc,
            data,
            cache: ModelCache::new(modules::kinds()),
            before_cut,
            left: p.aliases["shift_left"],
            right: p.aliases["shift_right"],
            cut: p.aliases["bore"],
        }
    }

    fn model(&self) -> Arc<BuiltModel> {
        self.cache.built(&self.project.view(), self.data).unwrap()
    }

    fn edit(&mut self, input: Value) -> Uuid {
        let view = self.project.view();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let edit = serde_json::from_value(input).unwrap();
        let (writes, id, _) =
            part_edit::plan(data.persistent, &self.model(), &edit, Uuid::new_v4()).unwrap();
        for tx in writes {
            self.project.part_change(self.data, tx);
        }
        id
    }

    fn link_shift(&mut self) -> Uuid {
        let shift = self.edit(json!({"action":"add_parameter","name":"shift","expression":"1 mm"}));
        self.edit(json!({"action":"expression","step":self.right,"field":"x","unit":"mm","expression":"shift"}));
        shift
    }

    fn number(&mut self, step: Uuid, field: &str, value: f64) {
        self.edit(json!({"action":"number","step":step,"field":field,"unit":"mm","value":value}));
    }

    fn rejected(&self, before: &Arc<ProjectView>) {
        let after = self.project.view();
        let trial = report(&self.cache, before, &after).unwrap();
        assert_eq!(
            trial.introduced,
            [json!({"document":self.doc,"kind":"combine_cutter","step":self.cut})],
        );
        assert!(matches!(
            dependents(&self.cache, before, &after),
            Err(DependencyError::Plan(PlanError::Design(message))) if message.contains("cutting body")
        ));
    }

    fn accepted(&self, before: &Arc<ProjectView>) {
        let after = self.project.view();
        let trial = report(&self.cache, before, &after).unwrap();
        assert!(trial.introduced.is_empty(), "{trial:?}");
        dependents(&self.cache, before, &after).unwrap();
    }
}

#[test]
fn changing_an_earlier_move_cannot_lose_a_cutter_silently() {
    let mut trial = CutTrial::new(false);
    let before = trial.project.view();
    let two = trial.model();
    trial.number(trial.right, "x", 26.);
    let one = trial.model();
    assert!(one.errors.is_empty() && one.warnings.is_empty() && one.notes.is_empty());
    assert_eq!(one.bodies.len(), 1);
    // The right tool is gone, but the hole's worth of material remains.
    close(
        one.shape.volume() - two.shape.volume(),
        24. * 4. * std::f64::consts::PI,
    );
    trial.rejected(&before);
    // Creating the Combine and moving the tool in one batch must fail too.
    trial.rejected(&trial.before_cut);

    // Keep an existing miss distinct from losing a different cutter.
    let broken = trial.project.view();
    trial.number(trial.right, "x", 27.);
    trial.accepted(&broken);
    trial.number(trial.right, "x", 2.);
    trial.number(trial.left, "x", -26.);
    trial.rejected(&broken);
    trial.number(trial.left, "x", -2.);
    trial.accepted(&broken);
    trial.accepted(&before);
    trial.accepted(&trial.before_cut);
}

#[test]
fn a_changed_formula_and_a_reactivated_cut_check_the_effective_cutter_positions() {
    let mut trial = CutTrial::new(false);
    let shift = trial.link_shift();
    let before = trial.project.view();
    trial.edit(json!({"action":"edit_parameter","parameter":shift,"expression":"26 mm"}));
    trial.rejected(&before);
    trial.edit(json!({"action":"suppress","step":trial.cut,"suppressed":true}));
    trial.accepted(&before);
    let suppressed = trial.project.view();
    trial.edit(json!({"action":"suppress","step":trial.cut,"suppressed":false}));
    trial.rejected(&suppressed);
}

#[test]
fn a_positive_gap_checks_the_grown_cutter_and_a_kept_tool_is_never_consumed() {
    let mut trial = CutTrial::new(false);
    let before = trial.project.view();
    trial.number(trial.cut, "gap", 2.);
    trial.number(trial.right, "x", 15.);
    // The cutter at X = 19 misses the radius 16 rim until grown by 2 mm.
    trial.accepted(&before);
    let grown = trial.project.view();
    trial.number(trial.cut, "gap", 0.5);
    trial.rejected(&grown);

    let mut kept = CutTrial::new(true);
    let before = kept.project.view();
    kept.number(kept.right, "x", 26.);
    assert_eq!(kept.model().bodies.len(), 3);
    kept.accepted(&before);
}

#[test]
fn an_override_can_lose_a_cutter_only_in_the_placed_part() {
    let mut trial = CutTrial::new(false);
    let shift = trial.link_shift();
    let (doc, assembly) = trial.project.document::<assembly_module::AssemblyModule>();
    trial.project.place(assembly, 10, trial.data, 0.);
    let instance = Uuid::from_u128(10);
    let before = trial.project.view();
    let volume = trial.model().shape.volume();
    let set = json!({"action":"set_override","instance":instance,
        "parameter":shift,"expression":"26 mm"});
    let plan = design_tools::assembly_edit::plan(
        trial.project.project(),
        trial.project.registry(),
        &trial.cache,
        doc.uuid(),
        &serde_json::from_value(set).unwrap(),
        Uuid::new_v4(),
    )
    .unwrap();
    for write in plan.writes {
        trial.project.change(plan.data, write);
    }
    close(trial.model().shape.volume(), volume);
    let after = trial.project.view();
    let result = report(&trial.cache, &before, &after).unwrap();
    assert_eq!(
        result.introduced,
        [json!({"document":doc,"kind":"combine_cutter"})]
    );
    // The failed occurrence is public. The source and its private body IDs stay hidden.
    assert_eq!(
        result.diagnostics,
        [json!({"document":doc,"kind":"combine_cutter",
        "severity":"error","id":instance})]
    );
    assert!(matches!(
        dependents(&trial.cache, &before, &after),
        Err(DependencyError::Plan(PlanError::Design(_)))
    ));
}

#[test]
fn a_combine_of_too_many_copies_names_the_limit_before_it_builds() {
    let mut p = Part::default();
    p.block("tool", [0., 20.], [1.; 3]);
    p.block("base", [0., 0.], [10.; 3]);
    let row = json!({"action":"linear_pattern","name":"Row","source":"body",
        "step":p.aliases["tool"],"axis":"x","count":2,"spacing_mm":2});
    let row: Edit = serde_json::from_value(row).unwrap();
    let (writes, id, _) = part_edit::plan(&p.data, &p.data.build(), &row, Uuid::new_v4()).unwrap();
    p.apply("row", id, writes);
    // A person can make more copies than a command.
    let row = p.aliases["row"];
    let ModelingOperation::Pattern(mut copies) = p.data.steps().last().unwrap().operation.clone()
    else {
        panic!("a pattern");
    };
    let Pattern::Linear { count, .. } = &mut copies else {
        panic!("a row, not {copies:?}");
    };
    *count = 514;
    p.data.apply(Tx::Edit {
        step_id: row,
        change: ModelingChange::Pattern(PatternChange::Set(copies)),
    });
    let refused = p.rejected(
        json!({"action":"combine","name":"Join","target_step":p.aliases["base"],
        "tool_steps":[row],"mode":"add","keep_tools":true}),
    );
    let PlanError::Design(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains("more than 512 bodies"), "{why}");
}

#[test]
fn the_second_step_of_a_move_keeps_within_the_longest_name() {
    let name = "é".repeat(512);
    let mut p = Part::default();
    p.block("one", [0., 0.], [1.; 3]);
    p.block("two", [5., 0.], [1.; 3]);
    let edit = json!({"action":"move","name":name,"body_step":p.aliases["one"],
        "more_body_steps":[p.aliases["two"]],"translation_mm":[1,0,0]});
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let (writes, _, _) = part_edit::plan(&p.data, &p.data.build(), &edit, Uuid::new_v4()).unwrap();
    let names: Vec<_> = writes
        .iter()
        .map(|tx| match tx {
            Tx::Create(step) => step.name.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(names, [name.clone(), format!("{} 2", "é".repeat(511))]);
}
