//! Runs every command once and compares its plan with what it declares. Then
//! each write no declaration covers is put into the same group and has to be
//! refused.
#![cfg(not(target_arch = "wasm32"))]

#[path = "assistant_command_effects/assembly.rs"]
mod assembly;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;
#[path = "assistant_command_effects/drawing.rs"]
mod drawing;
#[path = "../src/assistants/authority/typed/permissions/effects.rs"]
mod host;
#[path = "assistant_command_effects/material.rs"]
mod material;
#[path = "assistant_command_effects/part.rs"]
mod part;
#[path = "assistant_command_effects/sketch.rs"]
mod sketch;
#[path = "assistant_command_effects/sketch_modify.rs"]
mod sketch_modify;
#[path = "assistant_command_effects/smuggle.rs"]
mod smuggle;

use design::{
    batch,
    inspection::{GeometryKey, Inspection, Kind, Source},
};
use design_tools::BranchLibrary;
use desktop_mcp::policy::{
    assembly_edit, drawing_edit, part_edit, sketch_edit, Operation, Selection, SelectionKind,
};
use model_cache::ModelCache;
use modeling_module::topo::name::SubshapeKind;
use module::Module;
use project::{Change, ChangeBuilder, DataId, DocumentId, ModuleId, Project, ProjectView, UserId};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

/// A project whose commands are checked while they run.
struct Bench {
    project: Project,
    cache: ModelCache,
    keys: BTreeMap<Uuid, GeometryKey>,
    /// The part modeled in the Assembly of the document that the commands of a Part name, if any.
    inside: Option<DataId>,
    /// What the last command answered.
    report: Value,
    /// The commands that passed, by the names clients use.
    ran: BTreeSet<String>,
    /// The kinds of writes that were smuggled in and refused.
    refused: BTreeSet<&'static str>,
}

impl Bench {
    fn new(project: &Project) -> Self {
        Self {
            project: project.fork_replica(UserId::new()),
            cache: ModelCache::new(modules::kinds()),
            keys: BTreeMap::new(),
            inside: None,
            report: Value::Null,
            ran: BTreeSet::new(),
            refused: BTreeSet::new(),
        }
    }

    fn view(&self) -> Arc<ProjectView> {
        Arc::new(self.project.create_view(&modules::registry()).unwrap())
    }

    fn push(&mut self, changes: impl IntoIterator<Item = Change>) {
        let mut cb = ChangeBuilder::from(&*self.view());
        for change in changes {
            cb.push(change);
        }
        self.project
            .apply_changes(cb, &modules::registry())
            .unwrap();
    }

    fn write<M: Module>(
        &mut self,
        data: DataId,
        args: <M::PersistentData as module::DataSection>::Args,
    ) {
        self.push([Change::new_transaction::<M>(data, args)]);
    }

    /// The data the commands on `document` edit.
    fn data(&self, document: DocumentId) -> DataId {
        let primary = || self.view().open_document(document).unwrap().primary();
        self.inside.unwrap_or_else(primary)
    }

    /// Runs one command and returns the ID its new item gets.
    fn run(&mut self, op: &str, document: DocumentId, edit: Value) -> Uuid {
        let (op, seed, plan) = self.check(op, document, &edit);
        self.push(plan.clone());
        // What it added is there now, so its IDs are no longer free.
        if smuggle::creates_new(&plan) {
            let view = self.view();
            let library = BranchLibrary::of(&self.project);
            let again = host::declared(&view, library, &op, seed, &plan);
            assert!(again.is_none(), "{op:?} creates what is already there");
        }
        seed
    }

    /// Checks one command without running it.
    fn check(
        &mut self,
        op: &str,
        document: DocumentId,
        edit: &Value,
    ) -> (Operation, Uuid, Vec<Change>) {
        // Another replica gives the next command other IDs.
        self.project = self.project.fork_replica(UserId::new());
        let name = format!("{op}.{}", edit["action"].as_str().unwrap());
        let mut command = json!({"op":op,"document":document,"edit":edit});
        if let Some(part) = self.inside {
            command["inline_part"] = json!(part);
        }
        let ops: Vec<Operation> =
            serde_json::from_value(json!([command])).unwrap_or_else(|e| panic!("{edit}: {e}"));
        let seed = batch::seed(&self.project, 0).unwrap();
        let refused = &mut self.refused;
        let library = BranchLibrary::of(&self.project);
        let planned = batch::plan_checked(
            &self.project,
            &modules::registry(),
            &self.cache,
            &ops,
            false,
            &self.keys,
            |view, op, _, group| {
                refused.extend(smuggle::judge(view, library, op, seed, group));
                Ok(())
            },
        );
        let (mut report, groups) = planned.unwrap_or_else(|e| panic!("{edit}: {e:?}"));
        self.report = report["operations"][0].take();
        self.ran.insert(name);
        let op = ops.into_iter().next().unwrap();
        (op, seed, groups.into_iter().flatten().collect())
    }

    /// The first face or edge, of the one placement a path names.
    fn pick(&mut self, document: DocumentId, path: &[Uuid], kind: SubshapeKind) -> Selection {
        self.picks(document, path, kind).remove(0)
    }

    /// Faces or edges of the part of `document` by where their middles lie, all from one reading.
    fn near<const N: usize>(
        &mut self,
        document: DocumentId,
        at: [(SubshapeKind, [f64; 3]); N],
    ) -> [Selection; N] {
        let snapshot = Uuid::new_v4();
        at.map(|(kind, at)| {
            let picks = self.picks(document, &[], kind);
            let view = self.view();
            let part = Source::Definition(self.data(document));
            let inspected = Inspection::open(&view, &self.cache, document, part).unwrap();
            let apart = |pick: &Selection| {
                let middle = inspected.geometry(&self.keys[&pick.id]).unwrap().centroid;
                (0..3).map(|i| (middle[i] - at[i]).powi(2)).sum::<f64>()
            };
            let near = picks
                .into_iter()
                .min_by(|a, b| apart(a).total_cmp(&apart(b)));
            Selection {
                snapshot,
                ..near.unwrap()
            }
        })
    }

    fn picks(&mut self, document: DocumentId, path: &[Uuid], kind: SubshapeKind) -> Vec<Selection> {
        let view = self.view();
        let source = match path {
            [] => Source::Definition(self.data(document)),
            path => Source::Occurrence(path),
        };
        let inspected = Inspection::open(&view, &self.cache, document, source).unwrap();
        let keys = inspected.page(Kind::Topology(kind), 0).unwrap().0;
        let snapshot = Uuid::new_v4();
        let picks = keys.into_iter().map(|key| {
            let id = Uuid::new_v4();
            self.keys.insert(id, key);
            Selection {
                id,
                snapshot,
                document: document.uuid(),
                path: path.to_vec(),
                kind: match kind {
                    SubshapeKind::Face => SelectionKind::Face,
                    SubshapeKind::Edge => SelectionKind::Edge,
                    SubshapeKind::Vertex => SelectionKind::Vertex,
                },
            }
        });
        picks.collect()
    }

    /// Fails for a command this file forgot, also for one added later.
    fn finish(&self, op: &str, commands: impl IntoIterator<Item = String>, writes: &[&str]) {
        let missing: Vec<_> = commands
            .into_iter()
            .filter(|name| !self.ran.contains(&format!("{op}.{name}")))
            .collect();
        assert!(missing.is_empty(), "no plan was checked for {missing:?}");
        for write in writes.iter().chain(smuggle::LIBRARY) {
            assert!(
                self.refused.contains(write),
                "{write} was never smuggled in"
            );
        }
    }
}

#[test]
fn a_part_command_writes_no_more_than_it_declares() {
    let bench = part::run(false);
    let names = part_edit::Action::ALL.iter().map(|a| a.name());
    bench.finish(
        "part_edit",
        names,
        &[part::SMUGGLED, material::SMUGGLED].concat(),
    );
}

/// Of the Assembly around the part, of a part beside it or of another document.
const BESIDE: &[&str] = &[
    "a write to another document",
    "a write to a part beside it",
    "a write to an assembly",
];

#[test]
fn a_command_on_an_inline_part_writes_nothing_beside_it() {
    let bench = part::run(true);
    let names = part_edit::Action::ALL.iter().map(|a| a.name());
    // The part shows the units of the Assembly.
    let names = names.filter(|name| name != "set_units");
    let smuggled = part::SMUGGLED.iter().filter(|w| **w != "another unit");
    let smuggled = smuggled.chain(material::SMUGGLED).chain(BESIDE);
    let smuggled: Vec<_> = smuggled.copied().collect();
    bench.finish("part_edit", names, &smuggled);
    let bench = sketch::run(true);
    let names = sketch_edit::Action::ALL.iter().map(|a| a.name());
    bench.finish("sketch_edit", names, &[sketch::SMUGGLED, BESIDE].concat());
}

#[test]
fn an_assembly_command_models_nothing_in_an_inline_part() {
    let bench = assembly::run();
    bench.finish("assembly_edit", [], assembly::MODELED);
}

#[test]
fn a_sketch_command_writes_no_more_than_it_declares() {
    let bench = sketch::run(false);
    let names = sketch_edit::Action::ALL.iter().map(|a| a.name());
    bench.finish("sketch_edit", names, sketch::SMUGGLED);
}

#[test]
fn an_assembly_command_writes_no_more_than_it_declares() {
    let bench = assembly::run();
    let names = assembly_edit::Action::ALL.iter().map(|a| a.name());
    bench.finish("assembly_edit", names, assembly::SMUGGLED);
}

#[test]
fn a_drawing_command_writes_no_more_than_it_declares() {
    let bench = drawing::run();
    let names = drawing_edit::Action::ALL.iter().map(|a| a.name());
    bench.finish("drawing_edit", names, drawing::SMUGGLED);
}
