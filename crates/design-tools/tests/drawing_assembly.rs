//! A drawing follows the saved exploded view, including its later changes.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;

use assembly_module::{
    assembly::AssemblyTransaction as AssemblyTx, explosion::ExplosionChange, AssemblyModule,
};
use common::Fixture;
use design_tools::{
    assembly_edit,
    commands::drawing_edit::{base_view_id, Edit, MAX_SHEETS, MAX_VIEWS},
    dependencies::{dependents, report, DependencyError},
    drawing_edit::{self, Plan},
    PlanError as Error,
};
use drawing_module::{
    Cut, CutSide, Dimension, DimensionChange, Drawing, DrawingModule, DrawingTransaction as Tx,
    Finite, GivenTolerance, ItemRef, Paper, Part, PartNumber, PartsTable, PartsTableChange, Scale,
    Sheet, SheetChange, Shows, Tolerance, View, ViewChange,
};
use model_cache::ModelCache;
use modeling_module::{persistent_data::ModelingTransaction, ModelingModule};
use project::{Change, ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;
use view_lines::LineKind;

const APART: Uuid = Uuid::from_u128(101);

fn pair(f: &mut Fixture, part: DataId) -> (Uuid, DataId) {
    let (source, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 11, part, 0.);
    f.place(assembly, 12, part, 3.);
    f.change(assembly, common::pulled_apart(APART, 12, [4., 0., 0.]));
    (source.uuid(), assembly)
}

struct Book {
    project: Project,
    registry: ModuleRegistry,
    cache: ModelCache,
    document: Uuid,
    data: DataId,
}

impl Book {
    fn new(f: &mut Fixture) -> Self {
        let (drawing, data) = f.document::<DrawingModule>();
        Self {
            project: f.project().fork_replica(f.project().user()),
            registry: modules::registry(),
            cache: ModelCache::new(modules::kinds()),
            document: drawing.uuid(),
            data,
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&self.registry).unwrap())
    }

    fn drawing(&self) -> Drawing {
        self.view()
            .open_data_by_id::<DrawingModule>(self.data)
            .unwrap()
            .persistent
            .clone()
    }

    fn plan(&self, edit: Value, seed: Uuid) -> Result<Plan, Error> {
        let edit: Edit = serde_json::from_value(edit).map_err(|_| Error::Invalid)?;
        drawing_edit::plan(&self.view(), &self.cache, self.document, &edit, seed)
    }

    fn write(&mut self, changes: impl IntoIterator<Item = Change>) {
        let mut cb = ChangeBuilder::from(self.view().as_ref());
        for change in changes {
            cb.push(change);
        }
        self.project.apply_changes(cb, &self.registry).unwrap();
    }

    fn apply(&mut self, edit: Value) -> Plan {
        let plan = self.plan(edit, Uuid::new_v4()).unwrap();
        assert_eq!(plan.data, self.data);
        self.write(
            plan.writes
                .iter()
                .cloned()
                .map(|tx| Change::new_transaction::<DrawingModule>(plan.data, tx)),
        );
        plan
    }

    fn start(&mut self, source: Uuid) -> (Uuid, Uuid) {
        let page = self
            .apply(json!({"action":"start_sheet","source_document":source,"direction":"front"}));
        (page.id, base_view_id(page.id))
    }

    fn reopen(&mut self) {
        let bytes = self.project.to_bytes(&self.registry).unwrap();
        self.project = Project::from_bytes(&bytes, &self.registry).unwrap();
        self.cache = ModelCache::new(modules::kinds());
    }

    fn projection(&self, id: Uuid) -> drawing_edit::Projection {
        drawing_edit::projection(&self.view(), &self.cache, self.document, id).unwrap()
    }

    fn rows(&self) -> Value {
        drawing_edit::read(&self.view(), &self.cache, self.document, 0).unwrap()["items"].clone()
    }
}

fn assign(sheet: Uuid, view: Uuid, source: Uuid, explosion: Value) -> Value {
    json!({"action":"set_explosion","sheet":sheet,"view":view,
        "source_document":source,"explosion":explosion})
}

#[test]
fn adding_a_sheet_is_one_reversible_edit_with_a_fitted_model_view() {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (source, assembly) = pair(&mut f, solid);
    let mut book = Book::new(&mut f);
    let add = json!({"action":"add_sheet","source_document":source,"direction":"top"});
    assert!(matches!(
        book.plan(add.clone(), Uuid::new_v4()),
        Err(Error::Invalid | Error::Input(_))
    ));
    let (first, front) = book.start(part.uuid());
    book.apply(
        json!({"action":"set_sheet","sheet":first,"length_unit":"inch","projection_angle":"third"}),
    );
    book.apply(
        json!({"action":"add_dimension","sheet":first,"view":front,"picks":{"overall":"width"}}),
    );
    let original = book.drawing();
    let before = book.project.log_len();
    let second = book.apply(add.clone());
    let base = base_view_id(second.id);
    assert_eq!(book.project.log_len(), before + 1);
    assert_eq!(second.changed_ids, [second.id, base]);
    assert_eq!(second.result["id"], json!(second.id));
    assert_eq!(second.result["sheet"], json!(second.id));
    assert_eq!(second.result["view"], json!(base));
    assert_eq!(second.result["name"], "Sheet 2");
    assert_eq!(second.result["source_document"], json!(source));
    let [Tx::AddSheet(page), Tx::AddView { sheet, view }] = second.writes.as_slice() else {
        panic!("A new sheet and its base must be separate, ordered transactions");
    };
    assert_eq!((*sheet, page.id, view.id), (second.id, second.id, base));
    assert!(page.views().is_empty() && page.dimensions().is_empty() && page.notes().is_empty());
    assert_eq!(page.size(), [297., 210.]);
    assert!(
        matches!(view.shows, Shows::Model { source, explosion: None, .. } if source == assembly)
    );
    book.project.undo();
    assert_eq!(book.drawing(), original);
    assert_eq!(book.plan(add, second.id).unwrap().writes, second.writes);
    book.project.redo();
    book.reopen();
    let drawing = book.drawing();
    assert_eq!(drawing.sheets().len(), 2);
    assert_eq!(drawing.sheet(first), original.sheet(first));
    assert_eq!(drawing.angle(), original.angle());
    assert_eq!(drawing.length(), original.length());
    assert_eq!(
        drawing.sheet(second.id).unwrap().views(),
        std::slice::from_ref(view)
    );
    let rows = book.rows();
    assert_eq!(rows[2]["trust"], "sure");
    assert_eq!(rows[4]["source_document"], json!(source));
    assert_eq!(rows[4]["effective_direction"], "top");
    assert_eq!(rows[4]["status"], "projected");
    assert!(rows[4]["collision"].is_null());
    assert_eq!(book.projection(base).size, [40., 10.]);
    let part_page = book.apply(
        json!({"action":"add_sheet","source_document":part,"direction":"iso","name":"  Detail  "}),
    );
    assert_eq!(part_page.result["name"], "Detail");

    let moved = book.apply(json!({"action":"move_sheet","sheet":part_page.id,"position":1}));
    let order = [part_page.id, first, second.id];
    assert_eq!(moved.result["sheets"], json!(order));
    assert_eq!(
        book.drawing()
            .sheets()
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        order
    );
    for position in [0, 4] {
        let edit = json!({"action":"move_sheet","sheet":first,"position":position});
        assert!(matches!(
            book.plan(edit, Uuid::new_v4()),
            Err(Error::Invalid | Error::Input(_))
        ));
    }
    let named = book.apply(json!({"action":"rename_sheet","sheet":first,"name":" Overview "}));
    assert_eq!(
        (named.id, &named.result["name"]),
        (first, &json!("Overview"))
    );
    for name in ["", " ", "Detail"] {
        let edit = json!({"action":"rename_sheet","sheet":first,"name":name});
        assert!(
            matches!(
                book.plan(edit, Uuid::new_v4()),
                Err(Error::Invalid | Error::Input(_))
            ),
            "{name:?}"
        );
    }
    book.apply(json!({"action":"move_sheet","sheet":part_page.id,"position":3}));
    assert_eq!(book.rows()[6]["status"], "projected");
}

#[test]
fn the_base_and_its_side_follow_the_assembly_and_expire_old_picks() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (source, assembly) = pair(&mut f, part);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let side = book
        .apply(json!({"action":"add_side","sheet":sheet,"parent":base,"side":"above"}))
        .id;
    let height =
        json!({"action":"add_dimension","sheet":sheet,"view":side,"picks":{"overall":"height"}});
    book.apply(height.clone());
    let picks =
        drawing_edit::candidates(&book.view(), &book.cache, book.document, Uuid::new_v4(), 0)
            .unwrap();
    let pick = picks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["view"] == json!(side)
                && row["single_kinds"]
                    .as_array()
                    .is_some_and(|k| !k.is_empty())
        })
        .unwrap();
    let manual =
        json!({"action":"add_dimension","sheet":sheet,"view":side,"picks":[pick["selection"]]});
    assert!(book.plan(manual.clone(), Uuid::new_v4()).is_ok());
    let before = book.projection(base);
    let set = book.apply(assign(sheet, base, source, json!(APART)));
    assert_eq!(set.id, base);
    assert_eq!(set.changed_ids, [base]);
    assert_eq!(
        set.writes,
        [Tx::EditView {
            id: base,
            change: ViewChange::SetExplosion(Some(APART))
        }]
    );
    assert_eq!(set.result["source_document"], json!(source));
    assert_eq!(set.result["explosion"], json!(APART));
    assert!(matches!(
        book.plan(manual, Uuid::new_v4()),
        Err(Error::Stale)
    ));
    assert!(matches!(
        book.plan(height, Uuid::new_v4()),
        Err(Error::Design(_))
    ));
    book.reopen();
    let rows = book.rows();
    assert_eq!(rows[1]["explosion"], json!(APART));
    assert_eq!(rows[2]["parent"], json!(base));
    for row in [&rows[1], &rows[2]] {
        assert_eq!(row["source_document"], json!(source));
        assert_eq!(row["effective_explosion"], json!(APART));
        assert_eq!(row["explosion_name"], "Exploded 1");
        assert_eq!(row["explosion_step_count"], 1);
        assert_eq!(row["explosion_trails"], true);
        assert_eq!(row["status"], "projected");
    }
    assert_eq!(rows[3]["trust"], "sure");
    assert_eq!(rows[3]["value_mm"], 1.);
    let apart = book.projection(base);
    assert_eq!(
        apart.model.occurrences[1].placement,
        before.model.occurrences[1].placement
    );
    assert_eq!(apart.size, [80., 10.]);
    assert_eq!(book.projection(side).size, apart.size);
    assert!(apart.lines.iter().any(|line| line.kind == LineKind::Trail));

    let AssemblyTx::AddExplosion(another) = common::pulled_apart(APART, 12, [6., 0., 0.]) else {
        unreachable!()
    };
    book.write(
        [
            ExplosionChange::SetSteps(another.steps),
            ExplosionChange::SetTrails(false),
        ]
        .map(|change| {
            Change::new_transaction::<AssemblyModule>(
                assembly,
                AssemblyTx::EditExplosion { id: APART, change },
            )
        }),
    );
    assert_eq!(book.projection(side).size, [100., 10.]);
    assert!(book
        .projection(base)
        .lines
        .iter()
        .all(|line| line.kind != LineKind::Trail));
    assert_eq!(book.rows()[2]["explosion_trails"], false);
    let clear = book.apply(assign(sheet, base, source, json!("assembled")));
    assert_eq!(
        clear.writes,
        [Tx::EditView {
            id: base,
            change: ViewChange::SetExplosion(None)
        }]
    );
    assert_eq!(clear.result.get("explosion"), Some(&Value::Null));
    book.reopen();
    assert_eq!(book.projection(base).size, before.size);
    assert_eq!(book.drawing().explosion(side), None);
    assert_eq!(book.rows()[3]["trust"], "sure");
}

#[test]
fn an_explosion_can_only_be_selected_on_its_own_assembly_base() {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (source, _) = pair(&mut f, solid);
    // Both assemblies have a view with the same ID. The guard checks the source too.
    let (other, second) = pair(&mut f, solid);
    let foreign = Uuid::new_v4();
    f.change(second, common::pulled_apart(foreign, 11, [0., 0., 3.]));
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let side = book
        .apply(json!({"action":"add_side","sheet":sheet,"parent":base,"side":"left"}))
        .id;
    let page = book.apply(json!({"action":"add_sheet","source_document":part,"direction":"front"}));
    let original = book.drawing();
    for edit in [
        assign(sheet, base, other, json!(APART)),
        assign(sheet, base, source, json!(foreign)),
        assign(sheet, base, source, json!("assembled")),
        assign(sheet, side, source, json!(APART)),
        assign(page.id, base, source, json!(APART)),
        assign(page.id, base_view_id(page.id), part.uuid(), json!(APART)),
        assign(sheet, Uuid::new_v4(), source, json!(APART)),
        assign(sheet, base, Uuid::new_v4(), json!(APART)),
    ] {
        assert!(book.plan(edit.clone(), Uuid::new_v4()).is_err(), "{edit}");
    }
    assert_eq!(book.drawing(), original);
    let set = assign(sheet, base, source, json!(APART));
    book.apply(set.clone());
    assert!(matches!(
        book.plan(set, Uuid::new_v4()),
        Err(Error::Invalid | Error::Input(_))
    ));
    let clear = assign(sheet, base, other, json!("assembled"));
    assert!(matches!(
        book.plan(clear, Uuid::new_v4()),
        Err(Error::Stale)
    ));
    // An explicit change of source is still available and resets the entire family.
    book.apply(json!({"action":"edit_view","sheet":sheet,"view":base,"source_document":part}));
    assert_eq!(book.drawing().explosion(side), None);
    assert_eq!(book.rows()[2]["source_document"], json!(part));
    book.apply(json!({"action":"edit_view","sheet":sheet,"view":base,
        "source_document":other,"explosion":foreign}));
    assert_eq!(book.drawing().explosion(side), Some(foreign));
    assert_eq!(book.rows()[2]["source_document"], json!(other));
}

#[test]
fn a_missing_explosion_has_no_projection_or_stale_measurement_and_can_be_cleared() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (source, assembly) = pair(&mut f, part);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    book.apply(
        json!({"action":"add_dimension","sheet":sheet,"view":base,"picks":{"overall":"height"}}),
    );
    book.apply(assign(sheet, base, source, json!(APART)));
    book.write([Change::new_transaction::<AssemblyModule>(
        assembly,
        AssemblyTx::RemoveExplosion(APART),
    )]);
    let rows = book.rows();
    assert_eq!(rows[1]["explosion"], json!(APART));
    assert_eq!(rows[1]["status"], "unavailable");
    assert!(rows[1].get("bounds_mm").is_none());
    assert!(rows[1].get("explosion_name").is_none());
    assert_eq!(rows[2]["trust"], "unavailable");
    assert!(rows[2].get("value_mm").is_none());
    book.apply(assign(sheet, base, source, json!("assembled")));
    assert_eq!(book.rows()[2]["trust"], "sure");
}

#[test]
fn final_rebuild_rejects_losing_a_dimension_on_an_inherited_side_view() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (source, _) = pair(&mut f, part);
    let mut trial = Book::new(&mut f);
    let (sheet, base) = trial.start(source);
    let side = trial
        .apply(json!({"action":"add_side","sheet":sheet,"parent":base,"side":"above"}))
        .id;
    let span = trial.apply(
        json!({"action":"add_dimension","sheet":sheet,"view":side,"picks":{"overall":"width"}}),
    );
    assert_eq!(span.result["value_mm"], 4.);
    let before = trial.view();

    // The batch compares its final private view to the original before delivery.
    trial.apply(assign(sheet, base, source, json!(APART)));
    let apart = trial.view();
    let rows = trial.rows();
    assert_eq!(rows[3]["dimension"], json!(span.id));
    assert_eq!(rows[3]["trust"], "lost");
    assert_eq!(rows[3]["reason"], "apart");
    assert_eq!(rows[3]["export"], "omitted");
    assert!(rows[3]["value_mm"].is_null());
    assert!(matches!(
        dependents(&trial.cache, &before, &apart),
        Err(DependencyError::Plan(Error::Design(_)))
    ));

    trial.apply(assign(sheet, base, source, json!("assembled")));
    dependents(&trial.cache, &apart, &trial.view()).unwrap();
    assert_eq!(trial.rows()[3]["trust"], "sure");
    assert_eq!(trial.rows()[3]["value_mm"], 4.);
}

#[test]
fn an_assembly_step_rechecks_dimensions_between_parts_that_moved_together() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let (source, assembly) = pair(&mut f, part);
    let AssemblyTx::AddExplosion(mut together) = common::pulled_apart(APART, 12, [4., 0., 0.])
    else {
        unreachable!()
    };
    together.steps[0].instances.insert(Uuid::from_u128(11));
    f.change(
        assembly,
        AssemblyTx::EditExplosion {
            id: APART,
            change: ExplosionChange::SetSteps(together.steps),
        },
    );
    let mut trial = Book::new(&mut f);
    let (sheet, base) = trial.start(source);
    trial.apply(
        json!({"action":"add_dimension","sheet":sheet,"view":base,"picks":{"overall":"width"}}),
    );
    let assembled = trial.view();
    trial.apply(assign(sheet, base, source, json!(APART)));
    let before = trial.view();
    dependents(&trial.cache, &assembled, &before).unwrap();
    assert_eq!(trial.rows()[2]["value_mm"], 4.);

    // Only the Assembly changes. Rebuilding the Drawing must still see both steps.
    let edit = serde_json::from_value(json!({"action":"add_step","explosion":APART,
        "instances":[Uuid::from_u128(12)],"translation_mm":[3,0,0]}))
    .unwrap();
    let plan = assembly_edit::plan(
        &trial.project,
        &trial.registry,
        &trial.cache,
        source,
        &edit,
        Uuid::new_v4(),
    )
    .unwrap();
    trial.write(
        plan.writes
            .into_iter()
            .map(|tx| Change::new_transaction::<AssemblyModule>(assembly, tx)),
    );
    assert_eq!(trial.rows()[1]["explosion_step_count"], 2);
    assert_eq!(trial.rows()[2]["reason"], "apart");
    assert!(matches!(
        dependents(&trial.cache, &before, &trial.view()),
        Err(DependencyError::Plan(Error::Design(_)))
    ));
}

#[test]
fn an_incomplete_nested_source_or_partly_missing_step_cannot_pass_as_a_complete_view() {
    let mut f = Fixture::new();
    let (_, solid) = f.part(0.);
    let (_, empty) = f.document::<modeling_module::ModelingModule>();
    let (source, assembly) = pair(&mut f, solid);
    let stale = Uuid::new_v4();
    let AssemblyTx::AddExplosion(mut saved) = common::pulled_apart(stale, 11, [1., 0., 0.]) else {
        unreachable!()
    };
    saved.steps[0].instances.insert(Uuid::new_v4());
    f.change(assembly, AssemblyTx::AddExplosion(saved));
    let nested = f.assembly();
    f.place(nested, 21, solid, 0.);
    f.place(nested, 22, empty, 3.);
    let (partial, _) = pair(&mut f, nested);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let missing = assign(sheet, base, source, json!(stale));
    assert!(matches!(
        book.plan(missing, Uuid::new_v4()),
        Err(Error::Stale)
    ));
    let legacy = json!({"action":"edit_view","sheet":sheet,"view":base,"explosion":stale});
    assert!(matches!(
        book.plan(legacy, Uuid::new_v4()),
        Err(Error::Stale)
    ));
    let broken = json!({"action":"add_sheet","direction":"top","source_document":partial});
    assert!(matches!(
        book.plan(broken, Uuid::new_v4()),
        Err(Error::Failed)
    ));
    assert_eq!(book.drawing().sheets().len(), 1);
    // Existing drawings of partial assemblies remain readable. They cannot
    // be used to approve an exploded view of just the successfully built parts.
    let mut incomplete = Book::new(&mut f);
    let (sheet, base) = incomplete.start(partial);
    let set = assign(sheet, base, partial, json!(APART));
    assert!(matches!(
        incomplete.plan(set, Uuid::new_v4()),
        Err(Error::Failed)
    ));
}

#[test]
fn an_added_sheet_checks_its_final_source_without_blocking_older_partial_sheets() {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (_, empty) = f.document::<ModelingModule>();
    let nested = f.assembly();
    f.place(nested, 21, solid, 0.);
    f.place(nested, 22, empty, 3.);
    let (partial, _) = pair(&mut f, nested);
    let mut book = Book::new(&mut f);
    book.start(part.uuid());
    let before = book.view();
    let sheet = book
        .apply(json!({"action":"add_sheet","source_document":part,"direction":"front"}))
        .id;
    let base = base_view_id(sheet);
    book.apply(json!({"action":"edit_view","sheet":sheet,"view":base,"source_document":partial}));
    let broken = book.view();
    let trial = report(&book.cache, &before, &broken).unwrap();
    assert!(trial
        .diagnostics
        .iter()
        .any(|issue| issue["kind"] == "incomplete_source" && issue["view"] == json!(base)));
    assert!(matches!(
        dependents(&book.cache, &before, &broken),
        Err(DependencyError::Plan(Error::Design(_)))
    ));
    book.apply(json!({"action":"set_title","sheet":sheet,"field":"number","text":"A1"}));
    dependents(&book.cache, &broken, &book.view()).unwrap();
}

#[test]
fn a_new_sheet_refuses_a_view_that_still_clips_at_the_smallest_automatic_scale() {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (wide, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 11, solid, 0.);
    f.place(assembly, 12, solid, 100_000.);
    let mut book = Book::new(&mut f);
    book.start(part.uuid());
    let add = json!({"action":"add_sheet","source_document":wide,"direction":"front"});
    assert!(matches!(
        book.plan(add, Uuid::new_v4()),
        Err(e) if e.is_too_large()
    ));
    assert_eq!(book.drawing().sheets().len(), 1);
}

#[test]
fn losing_the_last_body_breaks_the_view_but_does_not_prevent_its_repair() {
    let mut f = Fixture::new();
    let (source, part) = f.part(0.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source.uuid());
    let suppress = |suppressed| {
        Change::new_transaction::<ModelingModule>(
            part,
            ModelingTransaction::Suppress {
                step_id: Uuid::from_u128(2),
                suppressed,
            },
        )
    };
    let good = book.view();
    // Nothing changes on the Drawing itself.
    book.write([suppress(true)]);
    let empty = book.view();
    let trial = report(&book.cache, &good, &empty).unwrap();
    assert!(trial
        .introduced
        .iter()
        .any(|issue| issue["kind"] == "empty_source" && issue["document"] == json!(book.document)));
    assert!(trial
        .diagnostics
        .iter()
        .any(|issue| issue["kind"] == "empty_source" && issue["view"] == json!(base)));
    assert!(matches!(
        dependents(&book.cache, &good, &empty),
        Err(DependencyError::Plan(Error::Design(_)))
    ));
    book.apply(json!({"action":"set_title","sheet":sheet,"field":"number","text":"A1"}));
    let annotated = book.view();
    dependents(&book.cache, &empty, &annotated).unwrap();
    book.write([suppress(false)]);
    dependents(&book.cache, &annotated, &book.view()).unwrap();
    assert_eq!(book.rows()[1]["status"], "projected");
}

#[test]
fn the_final_view_count_rejects_growth_but_allows_repairs_to_a_large_drawing() {
    let mut f = Fixture::new();
    let (part, _) = f.part(0.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(part.uuid());
    let other = book
        .apply(json!({"action":"add_sheet","source_document":part,"direction":"top"}))
        .id;
    let data = book.data;
    let original = book.drawing();
    let add = |sheet| {
        let mut view = original.view(base).unwrap().1.clone();
        view.id = Uuid::new_v4();
        Change::new_transaction::<DrawingModule>(data, Tx::AddView { sheet, view })
    };
    // Neither sheet alone reaches the limit. Check the combined transactions
    // directly so the per-operation guard cannot mask a missing final check.
    book.write((2..MAX_VIEWS).map(|_| add(sheet)));
    let full = book.view();
    book.write([add(other), add(other)]);
    let large = book.view();
    assert!(matches!(
        dependents(&book.cache, &full, &large),
        Err(DependencyError::Plan(e)) if e.is_too_large()
    ));
    book.apply(json!({"action":"set_title","sheet":sheet,"field":"number","text":"A1"}));
    let annotated = book.view();
    dependents(&book.cache, &large, &annotated).unwrap();
    book.apply(json!({"action":"delete_view","sheet":sheet,"view":base}));
    dependents(&book.cache, &annotated, &book.view()).unwrap();
    let after = book.drawing();
    assert_eq!(
        after
            .sheets()
            .iter()
            .map(|s| s.views().len())
            .sum::<usize>(),
        MAX_VIEWS + 1
    );
}

#[test]
fn duplicate_names_ids_and_full_drawings_never_create_half_a_sheet() {
    let mut f = Fixture::new();
    let (part, _) = f.part(0.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(part.uuid());
    let mut add = json!({"action":"add_sheet","source_document":part,"direction":"front"});
    for id in [Uuid::nil(), sheet, base] {
        assert!(matches!(
            book.plan(add.clone(), id),
            Err(Error::Invalid | Error::Input(_))
        ));
    }
    let data = book.data;
    let original = book.drawing();
    let view = original.view(base).unwrap().1;
    let add_view = |id| {
        let mut copy = view.clone();
        copy.id = id;
        Change::new_transaction::<DrawingModule>(data, Tx::AddView { sheet, view: copy })
    };
    let seed = Uuid::new_v4();
    book.write([add_view(base_view_id(seed))]);
    assert!(matches!(
        book.plan(add.clone(), seed),
        Err(Error::Invalid | Error::Input(_))
    ));
    book.project.undo();
    book.write((1..MAX_VIEWS).map(|_| add_view(Uuid::new_v4())));
    assert!(matches!(book.plan(add.clone(), seed), Err(e) if e.is_too_large()));
    book.project.undo();
    book.write((1..MAX_SHEETS).map(|i| {
        let page = Sheet::new(format!("Other {i}"), Paper::A4, Scale::FULL);
        Change::new_transaction::<DrawingModule>(data, Tx::AddSheet(page))
    }));
    assert!(matches!(book.plan(add.clone(), seed), Err(e) if e.is_too_large()));
    book.project.undo();
    assert_eq!(book.drawing(), original);
    add["name"] = json!(" Sheet 1 ");
    assert!(matches!(
        book.plan(add.clone(), seed),
        Err(Error::Invalid | Error::Input(_))
    ));
    add["name"] = json!("Sheet 3");
    book.apply(add.clone());
    add.as_object_mut().unwrap().remove("name");
    assert_eq!(book.apply(add).result["name"], "Sheet 4");
}

#[test]
fn only_the_sheet_and_view_bind_aliases_and_string_fields_reject_maps() {
    let (sheet, base, source) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut fields = assign(sheet, base, source, json!(APART));
    fields["sheet"] = json!({"ref":"page"});
    fields["view"] = json!({"ref":"base"});
    let mut malformed = fields.clone();
    malformed["sheet"] = json!({"ref":"invalid name"});
    let mut malformed: Edit = serde_json::from_value(malformed).unwrap();
    assert!(!malformed.resolve(|_| Some(sheet)));
    let mut edit: Edit = serde_json::from_value(fields.clone()).unwrap();
    assert!(edit.valid());
    assert!(!edit.clone().resolve(|_| None));
    assert!(edit.resolve(|name| match name {
        "page" => Some(sheet),
        "base" => Some(base),
        _ => None,
    }));
    assert_eq!(
        edit,
        serde_json::from_value(assign(sheet, base, source, json!(APART))).unwrap()
    );
    let valid = |v| serde_json::from_value::<Edit>(v).is_ok_and(|edit| edit.valid());
    for bad in [
        json!({"ref":"other"}),
        json!({"assembled":null}),
        json!(Uuid::nil()),
        Value::Null,
    ] {
        fields["explosion"] = bad;
        assert!(!valid(fields.clone()));
    }
    let mut add = json!({"action":"add_sheet","source_document":source,"direction":{"top":null}});
    assert!(!valid(add.clone()));
    add["direction"] = json!("top");
    for bad in [
        json!("  "),
        json!("a\u{202e}b"),
        json!("a\nb"),
        json!("a".repeat(101)),
        Value::Null,
    ] {
        add["name"] = bad;
        assert!(!valid(add.clone()));
    }
    add["name"] = json!("板".repeat(100));
    assert!(valid(add));
}

#[test]
fn parts_left_out_go_from_a_view_and_its_sides_and_come_back() {
    let mut f = Fixture::new();
    let (part, solid) = f.part(0.);
    let (source, _) = pair(&mut f, solid);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let side = book
        .apply(json!({"action":"add_side","sheet":sheet,"parent":base,"side":"above"}))
        .id;
    let whole = book.projection(base).size;
    let [first, second] = [11, 12].map(Uuid::from_u128);
    let edit = |view: Uuid, parts: Value| json!({"action":"edit_view","sheet":sheet,"view":view,"left_out":parts});
    assert!(book.rows()[1].get("left_out").is_none());

    let done = book.apply(edit(base, json!([second])));
    assert_eq!(done.result["left_out"], json!([second]));
    let rows = book.rows();
    for row in [1, 2] {
        assert_eq!(rows[row]["left_out"], json!([second]), "{rows:#}");
        assert_eq!(rows[row]["status"], "projected");
    }
    assert!(book.projection(base).size[0] < whole[0]);
    assert!(book.projection(side).size[0] < whole[0]);

    let original = book.drawing();
    let refused = |edit| book.plan(edit, Uuid::new_v4()).err().unwrap();
    assert!(matches!(
        refused(edit(base, json!([Uuid::new_v4()]))),
        Error::Stale
    ));
    assert!(matches!(
        refused(edit(base, json!([first, second]))),
        Error::Design(_)
    ));
    // A side view takes them from its view, and nothing changes nothing.
    assert!(matches!(
        refused(edit(side, json!([first]))),
        Error::Input(_)
    ));
    assert!(matches!(
        refused(edit(base, json!([second]))),
        Error::Input(_)
    ));
    assert_eq!(book.drawing(), original);

    let done = book.apply(edit(base, json!([])));
    assert_eq!(done.result["left_out"], json!([]));
    assert_eq!(book.projection(base).size, whole);
    assert!(book.rows()[2].get("left_out").is_none());
    // Another model has other parts.
    book.apply(edit(base, json!([second])));
    book.apply(json!({"action":"edit_view","sheet":sheet,"view":base,"source_document":part}));
    assert!(book.drawing().left_out(side).is_empty());
}

#[test]
fn a_section_cuts_what_its_view_shows_and_leaves_parts_whole() {
    let mut f = Fixture::new();
    let (_, solid) = f.part(0.);
    let (source, _) = pair(&mut f, solid);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let [first, second] = [11, 12].map(Uuid::from_u128);
    let add = |line: Value, whole: Value| json!({"action":"add_section","sheet":sheet,"parent":base,"line_mm":line,"whole":whole});
    // Along the row of the two cubes at half their height, looking up at them.
    let level = json!([[-1.0, 0.5], [9.0, 0.5]]);
    let refused = |book: &Book, edit| book.plan(edit, Uuid::new_v4()).err().unwrap();
    for (line, whole, name) in [
        (json!([[-1.0, 9.0], [9.0, 9.0]]), json!([]), "beside both"),
        (level.clone(), json!([first, second]), "with both whole"),
        (json!([[1.0, 1.0], [1.0, 1.0]]), json!([]), "without a way"),
    ] {
        let why = refused(&book, add(line, whole));
        assert!(
            matches!(why, Error::Design(_) | Error::Invalid),
            "{name}: {why:?}"
        );
    }
    let unknown = refused(&book, add(level.clone(), json!([Uuid::new_v4()])));
    assert!(matches!(unknown, Error::Stale), "{unknown:?}");

    let made = book.apply(add(level.clone(), json!([])));
    assert_eq!(made.result["letter"], "A");
    let cut = made.id;
    let hatched = |book: &Book| {
        let lines = book.projection(cut).lines;
        let lines = lines.iter().filter(|line| line.kind == LineKind::Hatch);
        let solids: std::collections::BTreeSet<u32> = lines.map(|line| line.from.solid).collect();
        solids.len()
    };
    assert_eq!(hatched(&book), 2);
    let row = |book: &Book| {
        let rows = book.rows();
        let rows = rows.as_array().unwrap().iter();
        rows.clone()
            .find(|row| row["type"] == "view" && row["view"] == json!(cut))
            .unwrap()
            .clone()
    };
    assert_eq!(row(&book)["parent"], json!(base));
    assert_eq!(row(&book)["line_mm"], level);
    assert_eq!(row(&book)["flip"], false);
    assert_eq!(row(&book)["status"], "projected");

    let edit = |fields: Value| {
        let mut edit = json!({"action":"edit_view","sheet":sheet,"view":cut});
        let all = edit.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        edit
    };
    book.apply(edit(json!({"whole":[first],"flip":true})));
    assert_eq!(hatched(&book), 1);
    assert_eq!(row(&book)["whole"], json!([first]));
    assert_eq!(row(&book)["flip"], true);
    // Only a section has a line, and it can't get one of its own.
    let on_base = json!({"action":"edit_view","sheet":sheet,"view":base,"flip":true});
    assert!(matches!(refused(&book, on_base), Error::Input(_)));
    let mut of_cut = add(level, json!([]));
    of_cut["parent"] = json!(cut);
    let of_cut = refused(&book, of_cut);
    assert!(
        matches!(of_cut, Error::Input(_) | Error::Design(_)),
        "{of_cut:?}"
    );
    let direction = refused(&book, edit(json!({"direction":"top"})));
    assert!(
        matches!(direction, Error::Input(_) | Error::Design(_)),
        "{direction:?}"
    );
}

#[test]
fn a_parts_list_counts_the_assembly_and_keeps_its_numbers() {
    let mut f = Fixture::new();
    let (_, block) = f.part(0.);
    let (_, pin) = f.part(0.);
    let (source, assembly) = f.document::<AssemblyModule>();
    let source = source.uuid();
    f.place(assembly, 11, block, 0.);
    f.place(assembly, 12, pin, 3.);
    f.place(assembly, 13, block, 6.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let add = json!({"action":"add_parts_list","sheet":sheet,"view":base});
    let made = book.apply(add.clone());
    let list = made.id;
    let row = |book: &Book| {
        let rows = book.rows();
        let mut rows = rows.as_array().unwrap().iter();
        rows.find(|row| row["parts_list"] == json!(list))
            .unwrap_or_else(|| panic!("the list: {rows:?}"))
            .clone()
    };
    let counts = |row: &Value| -> Vec<[u64; 2]> {
        let parts = row["parts"].as_array().unwrap().iter();
        parts
            .map(|part| ["number", "quantity"].map(|key| part[key].as_u64().unwrap()))
            .collect()
    };
    let read = row(&book);
    assert_eq!(read["status"], "listed", "{read:#}");
    assert_eq!(read["at_mm"], "auto");
    assert_eq!(counts(&read), [[1, 2], [2, 1]]);
    assert_eq!(counts(&made.result), [[1, 2], [2, 1]]);
    assert_eq!(read["balloon_places"].as_array().unwrap().len(), 2);
    assert!(read["bounds_mm"][0][1].as_f64().unwrap() > 0.0, "{read:#}");

    let refused = |book: &Book, edit| book.plan(edit, Uuid::new_v4()).err().unwrap();
    assert!(
        matches!(refused(&book, add), Error::Design(_)),
        "it has one"
    );
    let edit = |fields: Value| {
        let mut edit = json!({"action":"edit_parts_list","sheet":sheet,"parts_list":list});
        let all = edit.as_object_mut().unwrap();
        all.extend(fields.as_object().unwrap().clone());
        edit
    };
    let nine = refused(&book, edit(json!({"balloon":{"number":9,"at_mm":[50,50]}})));
    assert!(matches!(nine, Error::Stale | Error::Design(_)), "{nine:?}");

    // The blocks go, another pin comes, and then a block again.
    let change = |change| Change::new_transaction::<AssemblyModule>(assembly, change);
    book.write([11, 13].map(|id| change(AssemblyTx::RemoveInstance(Uuid::from_u128(id)))));
    assert_eq!(counts(&row(&book)), [[2, 1]], "the pin stays number 2");
    book.write([change(AssemblyTx::AddInstance(common::instance(
        14, pin, 9.,
    )))]);
    assert_eq!(counts(&row(&book)), [[2, 2]]);
    book.write([change(AssemblyTx::AddInstance(common::instance(
        15, block, 12.,
    )))]);
    assert_eq!(
        counts(&row(&book)),
        [[1, 1], [2, 2]],
        "back with its number"
    );

    book.apply(edit(
        json!({"at_mm":[180.0,120.0],"balloon":{"number":2,"at_mm":[40.0,190.0]}}),
    ));
    let read = row(&book);
    assert_eq!(read["at_mm"], json!([180.0, 120.0]));
    let places = read["balloon_places"].as_array().unwrap();
    let two = places.iter().find(|place| place["number"] == 2).unwrap();
    let at = [0, 1].map(|axis| two["at_mm"][axis].as_f64().unwrap());
    assert!((at[0] - 40.0).abs() < 1e-3 && (at[1] - 190.0).abs() < 1e-3);
    book.apply(edit(
        json!({"at_mm":"auto","balloons":false,"balloon":{"number":2,"at_mm":"auto"}}),
    ));
    let read = row(&book);
    assert_eq!(
        (&read["at_mm"], &read["balloons"]),
        (&json!("auto"), &json!(false))
    );
    assert_eq!(read["balloon_places"], json!([]));
    book.apply(json!({"action":"delete_parts_list","sheet":sheet,"parts_list":list}));
    assert!(book.drawing().sheets()[0].parts_tables().is_empty());
}

#[test]
fn only_a_view_of_an_assembly_has_a_parts_list() {
    let mut f = Fixture::new();
    let (part, _) = f.part(0.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(part.uuid());
    let add = json!({"action":"add_parts_list","sheet":sheet,"view":base});
    let why = book.plan(add, Uuid::new_v4()).err().unwrap();
    assert!(matches!(why, Error::Design(_)), "{why:?}");
}

/// A row of a block, a pin and a block again, with their documents.
fn trio(f: &mut Fixture) -> (Uuid, DataId, [DataId; 2]) {
    let (_, block) = f.part(0.);
    let (_, pin) = f.part(0.);
    let (source, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 11, block, 0.);
    f.place(assembly, 12, pin, 3.);
    f.place(assembly, 13, block, 6.);
    (source.uuid(), assembly, [block, pin])
}

/// Every number an entry can bring in what a section, a parts list and a dimension save. Whatever
/// it is, the sheet can still be laid out, at once and with what was there before.
#[test]
fn no_number_an_entry_brings_keeps_a_sheet_from_being_laid_out() {
    let finite = |number: f64| Finite::try_from(number).unwrap();
    let mut f = Fixture::new();
    let (source, _, [block, pin]) = trio(&mut f);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let level = json!([[-1.0, 0.5], [9.0, 0.5]]);
    let cut = book
        .apply(json!({"action":"add_section","sheet":sheet,"parent":base,"line_mm":level}))
        .id;
    let list = book
        .apply(json!({"action":"add_parts_list","sheet":sheet,"view":base}))
        .id;
    let size = book
        .apply(
            json!({"action":"add_dimension","sheet":sheet,"view":base,"picks":{"overall":"width"}}),
        )
        .id;
    let good = book.drawing();
    let section = good.view(cut).unwrap().1.clone();
    let dimension = good.dimension(size).unwrap().clone();
    let table = good.parts_table(list).unwrap().clone();

    let view = |change| Tx::EditView { id: cut, change };
    let tx_list = |change| Tx::EditPartsTable { id: list, change };
    let tolerance = |off| {
        let on = dimension.measures.quantity();
        let change = DimensionChange::SetTolerance(Some(GivenTolerance { on, off }));
        Tx::EditDimension { id: size, change }
    };
    // Anew after the one that is there goes, with one thing changed.
    let anew_section = |change: &dyn Fn(&mut Cut, &mut [Finite; 2], &mut String)| {
        let mut view: View = section.clone();
        view.id = Uuid::new_v4();
        if let Shows::Section {
            cut, at, letter, ..
        } = &mut view.shows
        {
            change(cut, at, letter);
        }
        vec![Tx::AddView { sheet, view }]
    };
    let anew_list = |change: &dyn Fn(&mut PartsTable)| {
        let mut table = table.clone();
        change(&mut table);
        vec![
            Tx::RemovePartsTable(list),
            Tx::AddPartsTable(Box::new(table)),
        ]
    };
    let anew_dimension = |side: [f64; 3]| {
        let mut dimension: Dimension = dimension.clone();
        dimension.id = Uuid::new_v4();
        dimension.view = cut;
        dimension.measures = dimension.measures.with_items(|item| ItemRef {
            cut: Some(CutSide {
                in_part: side.map(finite),
                in_model: Some(side.map(finite)),
            }),
            ..item.clone()
        });
        vec![Tx::AddDimension(Box::new(dimension))]
    };
    let given = |source, number| PartNumber {
        part: Part {
            source,
            overrides: modeling_module::expression::ParameterOverrides::new(),
        },
        number,
    };
    let most = f64::MAX;
    let line = |from: [f64; 2], to: [f64; 2]| [from, to].map(|end| end.map(finite));
    let bad_lines = [
        line([0.0; 2], [1.7e308; 2]),
        line([-most; 2], [most; 2]),
        line([0.0; 2], [1e12, 0.0]),
        line([1.0; 2], [1.0; 2]),
        line([0.0; 2], [5e-324, 0.0]),
    ];
    let mut entries: Vec<(String, Vec<Tx>)> = Vec::new();
    for line in bad_lines {
        let change = ViewChange::SetCutLine(line);
        entries.push((format!("the line {line:?}"), vec![view(change)]));
        let anew = anew_section(&|cut, _, _| cut.line = line);
        entries.push((format!("a new section along {line:?}"), anew));
    }
    for far in [most, -most, 1e9] {
        let at = [finite(far); 2];
        entries.extend([
            (
                format!("a section at {far}"),
                vec![view(ViewChange::SetPlace(at))],
            ),
            (
                format!("a new section at {far}"),
                anew_section(&|_, place, _| *place = at),
            ),
            (
                format!("a list at {far}"),
                vec![tx_list(PartsTableChange::SetPlace(Some(at)))],
            ),
            (
                format!("a new list at {far}"),
                anew_list(&|table| table.at = Some(at)),
            ),
            (
                format!("a circle at {far}"),
                vec![tx_list(PartsTableChange::PlaceBalloon {
                    number: 1,
                    at: Some(at),
                })],
            ),
            (
                format!("a new circle at {far}"),
                anew_list(&|table| {
                    table.placed.insert(1, at);
                }),
            ),
            (
                format!("the side {far} of a face"),
                anew_dimension([far; 3]),
            ),
            (
                format!("a tolerance of {far}"),
                vec![tolerance(Tolerance::Symmetric(finite(far)))],
            ),
            (
                format!("limits from {far}"),
                vec![tolerance(Tolerance::Limits {
                    upper: finite(far),
                    lower: finite(-far),
                })],
            ),
        ]);
    }
    entries.push(("no side of a face".into(), anew_dimension([0.0; 3])));
    for number in [0, u32::MAX] {
        let both = vec![given(block, number), given(pin, number)];
        entries.push((
            format!("the number {number} for all"),
            anew_list(&|table| table.numbers.clone_from(&both)),
        ));
        let give = PartsTableChange::GiveNumbers(both.clone());
        entries.push((format!("the number {number} given"), vec![tx_list(give)]));
    }
    for letter in ["", " ", &"M".repeat(100_000)] {
        let anew = anew_section(&|_, _, own| *own = letter.to_owned());
        entries.push((format!("{} letters", letter.len()), anew));
    }
    for (paper, model) in [(u32::MAX, 1), (1, u32::MAX)] {
        let scale = Scale::new(paper, model).unwrap();
        let change = SheetChange::SetScale(scale);
        let whole = Tx::EditSheet { id: sheet, change };
        entries.push((format!("the sheet at {paper}:{model}"), vec![whole]));
        let change = ViewChange::SetScale(Some(scale));
        entries.push((format!("a section at {paper}:{model}"), vec![view(change)]));
    }

    let before = book.project.fork_replica(book.project.user());
    for (what, entries) in entries {
        book.project = before.fork_replica(before.user());
        let data = book.data;
        book.write(
            (entries.into_iter()).map(|tx| Change::new_transaction::<DrawingModule>(data, tx)),
        );
        let rows = book.rows();
        let rows = rows.as_array().unwrap();
        let views = rows.iter().filter(|row| row["type"] == "view").count();
        assert!(views >= 2, "{what}: {rows:#?}");
        let lists =
            drawing_edit::parts_lists(&book.view(), &book.cache, book.document, sheet).unwrap();
        let Some(list) = lists.first() else {
            // One whose own places lie far off never comes onto the sheet.
            assert!(what.starts_with("a new "), "{what}: its list is gone");
            continue;
        };
        let numbers = list.rows.iter().map(|row| row.number);
        let numbers: std::collections::BTreeSet<_> = numbers.collect();
        assert_eq!(numbers.len(), 2, "{what}: every part has its own number");
        for area in &list.table.areas {
            let all = area.low.iter().chain(&area.high);
            assert!(all.copied().all(f64::is_finite), "{what}: {area:?}");
        }
    }
}

/// A change of the numbers of a list.
type Forge<'a> = &'a dyn Fn(&mut Vec<PartNumber>);

#[test]
fn a_command_gives_only_the_numbers_the_list_has_for_its_parts() {
    let mut f = Fixture::new();
    let (source, assembly, [block, pin]) = trio(&mut f);
    let (_, plate) = f.part(0.);
    let mut book = Book::new(&mut f);
    let (sheet, base) = book.start(source);
    let counted = |book: &Book, writes: &[Tx]| {
        drawing_edit::gives_free_numbers(&book.view(), &book.cache, book.document, writes)
    };
    let add = json!({"action":"add_parts_list","sheet":sheet,"view":base});
    let plan = book.plan(add.clone(), Uuid::new_v4()).unwrap();
    assert!(counted(&book, &plan.writes));
    let [Tx::AddPartsTable(table)] = plan.writes.as_slice() else {
        panic!("{:?}", plan.writes);
    };
    let changed: [Forge<'_>; 3] = [
        &|numbers| numbers[0].number = 7,
        &|numbers| drop(numbers.pop()),
        &|numbers| numbers[0].part.source = numbers[1].part.source,
    ];
    for change in changed {
        let mut forged = table.clone();
        change(&mut forged.numbers);
        assert!(!counted(&book, &[Tx::AddPartsTable(forged)]));
    }

    let list = book.apply(add).id;
    let placed = AssemblyTx::AddInstance(common::instance(14, plate, 9.));
    book.write([Change::new_transaction::<AssemblyModule>(assembly, placed)]);
    let edit = json!({"action":"edit_parts_list","sheet":sheet,"parts_list":list,"balloons":false});
    let plan = book.plan(edit, Uuid::new_v4()).unwrap();
    assert_eq!(plan.writes.len(), 2, "the new part has a number to save");
    assert!(counted(&book, &plan.writes));
    let give = |source: DataId, number| Tx::EditPartsTable {
        id: list,
        change: PartsTableChange::GiveNumbers(vec![PartNumber {
            part: Part {
                source,
                overrides: modeling_module::expression::ParameterOverrides::new(),
            },
            number,
        }]),
    };
    assert!(counted(&book, &[give(plate, 3)]));
    for (source, number) in [(plate, 4), (plate, 1), (pin, 3), (block, 1)] {
        assert!(!counted(&book, &[give(source, number)]), "{number}");
    }
}
