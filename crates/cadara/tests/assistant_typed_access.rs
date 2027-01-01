//! Exercise the grant boundary with the real domain planners and History.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/assistants/design/mod.rs"]
pub mod actual;
#[path = "assistant_typed_access/advanced.rs"]
mod advanced;
#[path = "assistant_typed_access/assembly.rs"]
mod assembly;
#[path = "common/assistant_work.rs"]
mod assistant_work;
#[path = "../src/assistants/authority.rs"]
pub mod authority;
#[path = "common/bare.rs"]
mod bare;
#[path = "assistant_typed_access/bodies.rs"]
mod bodies;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "assistant_typed_access/copies.rs"]
mod copies;
#[path = "assistant_typed_access/created.rs"]
mod created;
#[path = "assistant_typed_access/datums.rs"]
mod datums;
#[path = "assistant_typed_access/explosion_history.rs"]
mod explosion_history;
#[path = "assistant_typed_access/explosions.rs"]
mod explosions;
#[path = "assistant_typed_access/forged.rs"]
mod forged;
#[path = "assistant_typed_access/geometry.rs"]
mod geometry;
#[path = "assistant_typed_access/images.rs"]
mod images;
#[path = "assistant_typed_access/inline_parts.rs"]
mod inline_parts;
#[path = "assistant_typed_access/later_picks.rs"]
mod later_picks;
#[path = "assistant_typed_access/new_parts.rs"]
mod new_parts;
#[path = "assistant_typed_access/part_tree.rs"]
mod part_tree;
#[path = "assistant_typed_access/patterns.rs"]
mod patterns;
#[path = "assistant_typed_access/profiles.rs"]
mod profiles;
#[path = "assistant_typed_access/materials.rs"]
mod shared_materials;
#[path = "assistant_typed_access/sketch_modify.rs"]
mod sketch_modify;
#[path = "assistant_typed_access/sketch_project.rs"]
mod sketch_project;
#[path = "assistant_typed_access/sketch_receipts.rs"]
mod sketch_receipts;
#[path = "assistant_typed_access/unchanged.rs"]
mod unchanged;
#[path = "assistant_typed_access/undeclared.rs"]
mod undeclared;
#[path = "assistant_typed_access/work_once.rs"]
mod work_once;

// Deliberately corrupt a trusted plan after its domain checks. The production
// authority must still enforce the requested document, module and group count.
pub mod design {
    pub use super::actual::*;
    pub mod batch {
        pub use super::super::actual::batch::{apply, dependents, expected, resolve, scope, seed};
        use super::super::{actual, Error, ModelCache, Project, Value};
        use design_tools::commands::Exposure;
        use desktop_mcp::policy::Operation;
        use project::{Change, DocumentId, ModuleRegistry};
        /// Reserves the operation a test names so, whatever it does.
        pub fn exposure(op: &Operation) -> Exposure {
            if super::super::forged::output(op) == Some("reserved") {
                Exposure::Reserved(super::super::undeclared::REASON)
            } else {
                actual::batch::exposure(op)
            }
        }
        pub fn plan_checked(
            project: &Project,
            reg: &ModuleRegistry,
            cache: &ModelCache,
            operations: &[Operation],
            preview: bool,
            keys: &std::collections::BTreeMap<uuid::Uuid, actual::inspection::GeometryKey>,
            mut check: impl FnMut(
                &project::ProjectView,
                &Operation,
                uuid::Uuid,
                &[Change],
            ) -> Result<(), Error>,
        ) -> Result<(Value, Vec<Vec<Change>>), Error> {
            if let Some((view, id, group)) =
                super::super::forged::ambiguous_override(project, reg, operations)
            {
                let result = check(&view, &operations[0], id, &group);
                assert_eq!(result, Err(Error::Denied));
                return Err(Error::Denied.at(0));
            }
            // Simulate resolving an alias to another valid target in the same Part.
            if let [_, Operation::PartEdit {
                output: Some(marker),
                ..
            }] = operations
            {
                if marker == "redirect_alias" {
                    let mut redirected = operations.to_vec();
                    let Operation::PartEdit {
                        edit: desktop_mcp::policy::part_edit::Edit::Rename { step, .. },
                        ..
                    } = &mut redirected[1]
                    else {
                        unreachable!()
                    };
                    *step = desktop_mcp::policy::sketch_edit::Target::Id(uuid::Uuid::from_u128(1));
                    return actual::batch::plan_checked(
                        project,
                        reg,
                        cache,
                        &redirected,
                        preview,
                        keys,
                        check,
                    );
                }
            }
            let (value, mut groups) = actual::batch::plan_checked(
                project,
                reg,
                cache,
                operations,
                preview,
                keys,
                |view, op, output, group| {
                    if super::super::forged::asked(op) {
                        // None of these passes, and then the plan itself does.
                        for (what, forged) in super::super::forged::plans(view, op, group) {
                            let result = check(view, op, output, &forged);
                            assert_eq!(result, Err(Error::Denied), "{op:?} passes with {what}");
                        }
                    }
                    if let Some(tampered) = super::super::forged::alter(op, group) {
                        let result = check(view, op, output, &tampered);
                        assert_eq!(result, Err(Error::Denied));
                        return result;
                    }
                    if matches!(op, Operation::PartEdit { output: Some(s), .. } if s == "duplicate_settle")
                    {
                        assert_eq!(group.len(), 2);
                        let mut extra = group.to_vec();
                        extra.push(group[1].clone());
                        let result = check(view, op, output, &extra);
                        assert_eq!(result, Err(Error::Denied));
                        return result;
                    }
                    let forged = matches!(op, Operation::PartEdit { output: Some(s), .. } if s == "wrong_output");
                    check(
                        view,
                        op,
                        if forged {
                            uuid::Uuid::from_u128(1)
                        } else {
                            output
                        },
                        group,
                    )
                },
            )?;
            if let [Operation::AssemblyEdit {
                document,
                output: Some(marker),
                ..
            }] = operations
            {
                if marker == "extra_move" {
                    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
                    let view = project.create_view(reg).unwrap();
                    let data = view
                        .open_document(DocumentId::from_uuid(*document))
                        .unwrap()
                        .primary();
                    groups[0].push(Change::new_transaction::<assembly_module::AssemblyModule>(
                        data,
                        AssemblyTransaction::EditInstance {
                            id: uuid::Uuid::from_u128(12),
                            change: InstanceChange::SetPlacement(
                                modeling_module::placement::Placement {
                                    translation: [42., 0., 0.],
                                    rotation_deg: [0.; 3],
                                },
                            ),
                        },
                    ));
                }
            }
            if let [Operation::PartEdit {
                document,
                output: Some(marker),
                ..
            }] = operations
            {
                let view = project.create_view(reg).unwrap();
                let doc = DocumentId::from_uuid(*document);
                match marker.as_str() {
                    "other_document" => {
                        let other = view.documents().find(|d| d.id != doc).unwrap();
                        let Change::Transaction { id, .. } = &mut groups[0][0] else {
                            unreachable!()
                        };
                        *id = other.primary();
                    }
                    "same_module_delete" => {
                        let data = view.open_document(doc).unwrap().primary();
                        let first = &view
                            .open_data_by_id::<modeling_module::ModelingModule>(data)
                            .unwrap()
                            .persistent
                            .steps()[0];
                        groups[0].push(Change::new_transaction::<modeling_module::ModelingModule>(
                            data,
                            modeling_module::persistent_data::ModelingTransaction::Delete(
                                modeling_module::persistent_data::Delete {
                                    id: first.id,
                                    name: first.name.clone(),
                                },
                            ),
                        ));
                    }
                    "extra_group" => groups.push(groups[0].clone()),
                    "structure" => groups[0].push(Change::DeleteDocument(doc)),
                    "wrong_module" => {
                        groups[0].push(Change::new_transaction::<drawing_module::DrawingModule>(
                            view.open_document(doc).unwrap().primary(),
                            drawing_module::DrawingTransaction::RemoveNote(uuid::Uuid::new_v4()),
                        ))
                    }
                    _ => {}
                }
            }
            Ok((value, groups))
        }
    }
}

use assembly_module::AssemblyModule;
use authority::{revert, Authority, Dispatch, Open, Target};
use desktop_mcp::policy::{Call, Error, Role, Tool};
use drawing_module::DrawingModule;
use model_cache::ModelCache;
use modeling_module::{
    operation::{
        import::{FileFormat, Import},
        ModelingOperation,
    },
    persistent_data::{ModelingTransaction, Rename},
    ModelingModule,
};
use module::{DataSection, Module};
use project::{AttachmentId, ChangeBuilder, DataView, Project, ProjectView, UserId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// The step that imports the STEP file `attachment`.
fn imported(attachment: AttachmentId) -> ModelingOperation {
    ModelingOperation::Import(Import {
        attachment,
        file_name: "plate.step".into(),
        placed_as_written: true,
        part: None,
        names: None,
        format: FileFormat::Step,
    })
}

struct Window {
    project: Project,
    cache: Arc<ModelCache>,
    auth: Authority,
    channel: Uuid,
}

/// Whether `result` names the limit it goes over, at the operation `at` of a batch.
fn over_limit<T>(result: &Result<T, Error>, at: Option<usize>) -> bool {
    match result {
        Err(Error::Operation { index, source }) => at == Some(*index) && source.limit().is_some(),
        Err(error) => at.is_none() && error.limit().is_some(),
        Ok(_) => false,
    }
}

impl Window {
    fn new(project: Project) -> Self {
        Self::with_role(project, Role::Main)
    }

    fn with_role(project: Project, role: Role) -> Self {
        let mut window = Self::without_grant(project);
        window.admit(role);
        window
    }

    fn without_grant(project: Project) -> Self {
        Self {
            project,
            cache: Arc::new(ModelCache::new(modules::kinds())),
            auth: Authority::default(),
            channel: Uuid::new_v4(),
        }
    }

    /// Admits a new connection as `role` to the branch shown.
    fn admit(&mut self, role: Role) {
        let reg = modules::registry();
        self.channel = Uuid::new_v4();
        self.auth.connect(self.channel, "Writer".into());
        let target = Target::new(
            "/private/scratch".into(),
            "Part".into(),
            &self.project,
            &self.cache,
            &self.view(),
        )
        .unwrap();
        let open = Open {
            project: &mut self.project,
            cache: &self.cache,
            reg: &reg,
        };
        if role == Role::Main {
            self.auth
                .confirm_main(self.channel, &target, open, || true)
                .unwrap();
        } else {
            self.auth
                .approve(self.channel, &target, role, open, || true)
                .unwrap();
        }
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&modules::registry()).unwrap()
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, Error> {
        self.call_with(tool, args, |_, _| {
            panic!("Typed writes and scoped picks must bypass general dispatch.")
        })
    }

    /// A call the general dispatch answers.
    fn read(&mut self, tool: &str, args: Value) -> Result<Value, Error> {
        self.call_with(tool, args, |project, tool| {
            let cache = ModelCache::new(modules::kinds());
            let length = modeling_module::expression::LengthUnit::default();
            design::execute(project, tool, &cache, length)
        })
    }

    fn call_with(
        &mut self,
        tool: &str,
        mut args: Value,
        general: fn(&mut Project, &Tool) -> Result<Value, Error>,
    ) -> Result<Value, Error> {
        args["grant"] = json!(self.auth.get(self.channel).unwrap().id);
        let call = Call::parse(tool, args)?;
        let reg = modules::registry();
        let result = self
            .auth
            .begin(self.channel, &self.project, &self.cache, &reg, call)?;
        let work = match result {
            Dispatch::Run(work) => work,
            Dispatch::Retry(value) => return Ok(value),
        };
        let job = work.job();
        let done = work.run(general);
        let result = self.auth.finish(
            self.channel,
            &mut self.project,
            &self.cache,
            &reg,
            done,
            || true,
        );
        if let Some(job) = job {
            self.auth.complete(self.channel, job, result.clone());
        }
        result
    }

    fn batch(
        &mut self,
        document: Uuid,
        ops: &Value,
        preview: bool,
        request: Uuid,
    ) -> Result<Value, Error> {
        let page = self.call("snapshot", json!({"document":document}))?;
        self.call("batch",json!({"operations":ops,"request_id":request,"preview":preview,"revision":page["revision"]}))
    }

    fn reopen(&mut self) {
        self.auth.stop(self.channel);
        let reg = modules::registry();
        *self =
            Self::new(Project::from_bytes(&self.project.to_bytes(&reg).unwrap(), &reg).unwrap());
    }

    fn manual<M: Module>(
        &mut self,
        data: &DataView<'_, M>,
        edit: <M::PersistentData as DataSection>::Args,
    ) {
        let mut cb = ChangeBuilder::from(&self.project);
        data.apply_persistent(edit, &mut cb);
        self.project
            .apply_changes(cb, &modules::registry())
            .unwrap();
    }

    fn check_manual_undo<M: Module>(
        &mut self,
        original: &DataView<'_, M>,
        edited: &M::PersistentData,
    ) {
        let check = |w: &Self, expected: &M::PersistentData| {
            assert_eq!(
                w.view()
                    .open_data_by_id::<M>(original.id)
                    .unwrap()
                    .persistent,
                expected
            );
        };
        check(self, edited);
        self.project.undo();
        check(self, original.persistent);
        self.project.redo();
        check(self, edited);
    }

    fn undo_batch(&mut self, key: project::LogKey) -> Result<(), Error> {
        let reg = modules::registry();
        let entries = revert::proposal(
            self.project.fork_replica(UserId::new()),
            key,
            &ModelCache::new(modules::kinds()),
        )?;
        assert_eq!(entries.len(), 2);
        assert_eq!(self.project.receive(&entries, &reg).exposed, 2);
        Ok(())
    }
}

#[test]
fn edits_and_creation_across_domains_are_one_reversible_change() {
    let mut f = common::Fixture::new();
    let (doc, part) = f.part(0.);
    let (assembly, places) = f.document::<AssemblyModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let before = w.view();
    let step = before
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[1]
        .id;
    let ops = json!([
        {"op":"sketch_edit","document":doc,"as":"profile","edit":{"action":"create","name":"Outline","plane":"xy"}},
        {"op":"sketch_edit","document":doc,"edit":{"action":"point","sketch":{"ref":"profile"},"xy_mm":[3.,4.]}},
        {"op":"part_edit","document":doc,"edit":{"action":"rename","step":step,"name":"Rib"}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"insert","source_document":doc,"translation_mm":[3.,0.,0.],"rotation_deg":[0.,0.,0.]}}
    ]);
    let len = w.project.log_len();
    w.batch(doc.uuid(), &ops, true, Uuid::new_v4()).unwrap();
    assert_eq!(w.project.log_len(), len);
    let request = Uuid::new_v4();
    w.batch(doc.uuid(), &ops, false, request).unwrap();
    assert_eq!(w.project.log_len(), len + 2);
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    assert_eq!(
        w.batch(doc.uuid(), &ops, false, request),
        Err(Error::Reused)
    );
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
            .instances()
            .len(),
        1
    );
    w.undo_batch(key).unwrap();
    let after = w.view();
    assert_eq!(
        before
            .open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .persistent,
        after
            .open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .persistent
    );
    assert_eq!(
        before
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent,
        after
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
    );
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
}

#[test]
fn later_writes_even_back_to_the_same_value_block_revert() {
    let mut f = common::Fixture::new();
    let (doc, part) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let step = w
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[0]
        .id;
    let ops = json!([{"op":"part_edit","document":doc,"edit":{"action":"rename","step":step,"name":"Base"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    for new_name in ["Draft", "Base"] {
        let view = w.view();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<ModelingModule>(part)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::Rename(Rename {
                    id: step,
                    new_name: new_name.into(),
                }),
                &mut cb,
            );
        w.project.apply_changes(cb, &modules::registry()).unwrap();
    }
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn drawing_projection_must_have_been_issued_and_must_match_the_grant() {
    let mut w = Window::new(
        Project::from_bytes(
            include_bytes!("data/assistant-drawing/box"),
            &modules::registry(),
        )
        .unwrap(),
    );
    let initial = w.view();
    let (doc, data) = initial
        .documents()
        .find(|doc| {
            doc.open_data_by_id::<DrawingModule>(doc.primary())
                .is_some()
        })
        .map(|doc| (doc.id.uuid(), doc.primary()))
        .unwrap();
    let first = w.call("snapshot", json!({"document":doc})).unwrap();
    let token = serde_json::from_value(first["snapshot"].clone()).unwrap();
    assert_eq!(
        w.call(
            "drawing_items",
            json!({"document":doc,"snapshot":token,"offset":32})
        )
        .unwrap()["result"]["items"],
        json!([])
    );
    // Knowing a perfectly valid projected ID and snapshot is insufficient.
    // It must have been issued through this grant, after the delivery check.
    let unissued =
        actual::drawing_edit::candidates(&Arc::new(w.view()), &w.cache, doc, token, 0).unwrap();
    let item = unissued["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["bounds_mm"] == json!([[178.5, 108.], [178.5, 124.]]))
        .unwrap();
    let pick = &item["selection"];
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"add_dimension","sheet":item["sheet"],"view":item["view"],"picks":[pick],"at_mm":[195.0,116.0],"decimals":4}}]);
    assert_eq!(
        w.batch(doc, &ops, false, Uuid::new_v4())
            .unwrap_err()
            .code(),
        "stale"
    );
    let page = w.call("drawing_items", json!({"document":doc})).unwrap();
    assert_eq!(page["result"], unissued);
    assert_eq!(
        w.call("drawing_items", json!({"document":doc})).unwrap(),
        page
    );
    for (field, forged) in [
        ("id", json!(Uuid::new_v4())),
        ("snapshot", json!(Uuid::new_v4())),
        ("path", json!([Uuid::new_v4()])),
    ] {
        let mut bad = ops.clone();
        bad[0]["edit"]["picks"][0][field] = forged;
        assert_eq!(
            w.batch(doc, &bad, false, Uuid::new_v4())
                .unwrap_err()
                .code(),
            "stale"
        );
    }
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert_eq!(
        w.batch(doc, &ops, false, Uuid::new_v4())
            .unwrap_err()
            .code(),
        "stale"
    );
    w.undo_batch(key).unwrap();
    assert_eq!(
        initial
            .open_data_by_id::<DrawingModule>(data)
            .unwrap()
            .persistent,
        w.view()
            .open_data_by_id::<DrawingModule>(data)
            .unwrap()
            .persistent
    );
}

#[test]
fn redirected_extra_or_structural_writes_and_mixed_aliases_are_never_committed() {
    let mut f = common::Fixture::new();
    let (doc, part) = f.part(0.);
    let (other, _) = f.part(5.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let step = w
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[1]
        .id;
    let len = w.project.log_len();
    let mut rename = json!({"op":"part_edit","document":doc,"edit":{"action":"rename","step":step,"name":"Rib"}});
    for marker in [
        "other_document",
        "same_module_delete",
        "wrong_output",
        "extra_group",
        "structure",
        "wrong_module",
    ] {
        rename["as"] = json!(marker);
        assert_eq!(
            w.batch(doc.uuid(), &json!([rename]), false, Uuid::new_v4())
                .unwrap_err()
                .code(),
            "denied"
        );
    }
    let old =
        json!({"op":"change_extrude","document":doc,"step":step,"distance_mm":8.0,"as":"depth"});
    let wrong = json!({"op":"part_edit","document":other,"edit":{"action":"rename","step":{"ref":"name"},"name":"Misplaced"}});
    rename["as"] = json!("name");
    for ops in [
        json!([rename, old]),
        json!([old, rename]),
        json!([rename, wrong]),
        json!([rename, rename]),
    ] {
        assert_eq!(
            w.batch(doc.uuid(), &ops, false, Uuid::new_v4())
                .unwrap_err()
                .code(),
            "invalid"
        );
    }
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn staged_sketch_edit_restores_existing_geometry_and_preserves_a_later_name() {
    let mut f = common::Fixture::new();
    let (doc, part) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let initial = w.view();
    let data = initial.open_data_by_id::<ModelingModule>(part).unwrap();
    let sketch = &data.persistent.steps()[0];
    let request = Uuid::new_v4();
    let revision = w.call("snapshot", json!({"document":doc})).unwrap()["revision"].clone();
    let ops = json!([{"op":"sketch_edit","document":doc,"edit":{"action":"point","sketch":sketch.id,"xy_mm":[3.,4.]}}]);
    let first = w
        .call(
            "stage_chunk",
            json!({"revision":revision,"request_id":request,"index":0,"operations":ops}),
        )
        .unwrap();
    w.call(
        "finalize_batch",
        json!({"revision":revision,"request_id":request,"job":first["result"]["job"],"chunks":1}),
    )
    .unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request));
    let rename = ModelingTransaction::Rename(Rename {
        id: sketch.id,
        new_name: "My base".into(),
    });
    let mut expected = data.persistent.clone();
    expected.apply(rename.clone());
    w.manual(&data, rename);
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&data, &expected);
}

#[test]
fn assembly_position_and_grounding_restore_together_after_reopen() {
    let mut f = common::Fixture::new();
    let (_, source) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 19, source, 5.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let initial = w.view();
    let instance = Uuid::from_u128(19);
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"move","instance":instance,"translation_mm":[3.,0.,0.]}},
        {"op":"assembly_edit","document":doc,"edit":{"action":"ground","instance":instance,"grounded":true}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    w.undo_batch(key).unwrap();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent,
        initial
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
    );
}

#[test]
fn revoked_typed_worker_cannot_deliver_a_transaction_or_receipt() {
    let mut f = common::Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let initial = w.project.log_len();
    let page = w.call("snapshot", json!({"document":doc})).unwrap();
    let request = Uuid::new_v4();
    let args = json!({"grant":page["grant"],"revision":page["revision"],"request_id":request,
        "operations":[{"op":"part_edit","document":doc,"edit":{"action":"add_parameter","name":"gap","expression":"2 mm"}}]});
    let call = Call::parse("batch", args).unwrap();
    let reg = modules::registry();
    let Dispatch::Run(work) = w
        .auth
        .begin(w.channel, &w.project, &w.cache, &reg, call)
        .unwrap()
    else {
        unreachable!()
    };
    let done = work.run(|_, _| unreachable!());
    w.auth.stop(w.channel);
    assert_eq!(
        w.auth
            .finish(w.channel, &mut w.project, &w.cache, &reg, done, || true),
        Err(Error::Denied)
    );
    assert_eq!(w.project.log_len(), initial);
    assert!(!revert::committed(&w.project, request));
}

#[test]
fn a_repaired_dimension_must_not_disappear_from_export() {
    let reg = modules::registry();
    let plate = Project::from_bytes(include_bytes!("data/assistant-drawing/plate"), &reg).unwrap();
    let history = plate.history(&reg).unwrap();
    let at = |position| {
        let key = history.entry(position).unwrap().key;
        let copy = plate
            .read_only_at(&reg, Some(key), project::UserStateAt::Present)
            .unwrap();
        Arc::new(copy.create_view(&reg).unwrap())
    };
    let (sure, lost, repaired) = (at(11), at(12), at(13));
    let cache = ModelCache::new(modules::kinds());
    let check = |before, after| actual::batch::dependents(&cache, before, after);
    assert!(check(&sure, &repaired).is_err());
    assert!(check(&repaired, &lost).is_err());
    check(&lost, &repaired).unwrap();
}

#[test]
fn partial_assembly_repairs_keep_only_the_remaining_source_failure() {
    use assembly_module::assembly::AssemblyTransaction;
    let mut f = common::Fixture::new();
    let data = f.assembly();
    let missing = project::DataId::from_uuid(Uuid::new_v4());
    f.place(data, 1, missing, 0.);
    f.place(data, 2, missing, 2.);
    let before = f.view();
    f.change(
        data,
        AssemblyTransaction::RemoveInstance(Uuid::from_u128(1)),
    );
    let after = f.view();
    let cache = ModelCache::new(modules::kinds());
    let (_, diagnostics) = actual::batch::dependents(&cache, &before, &after).unwrap();
    assert!(diagnostics
        .iter()
        .any(|d| d["kind"] == "source" && d["id"] == json!(Uuid::from_u128(2))));
    assert!(diagnostics.iter().all(|d| d.get("private").is_none()));
    assert!(actual::batch::dependents(&cache, &after, &before).is_err());
    // Replacing a failed source with another failure on the same placement
    // must still fail, even though its public summary is identical.
    f.change(
        data,
        AssemblyTransaction::RemoveInstance(Uuid::from_u128(2)),
    );
    f.place(data, 2, project::DataId::from_uuid(Uuid::new_v4()), 2.);
    assert!(actual::batch::dependents(&cache, &after, &f.view()).is_err());
}

#[test]
fn drawing_revert_keeps_a_new_note_but_refuses_a_later_write_to_the_edited_note() {
    use drawing_module::{DrawingTransaction, NoteChange};
    let reg = modules::registry();
    let mut w = Window::new(
        Project::from_bytes(include_bytes!("data/assistant-drawing/box"), &reg).unwrap(),
    );
    let initial = w.view();
    let (doc, data) = initial
        .documents()
        .find_map(|doc| {
            Some((
                doc.id.uuid(),
                initial.open_data_by_id::<DrawingModule>(doc.primary())?,
            ))
        })
        .unwrap();
    let sheet = &data.persistent.sheets()[0];
    let mut note = sheet.notes()[0].clone();
    let id = note.id;
    let dimension = &sheet.dimensions()[0];
    let decimals = if dimension.decimals == Some(3) { 2 } else { 3 };
    let view = &sheet.views()[0];
    let ops = json!([
        {"op":"drawing_edit","document":doc,"edit":{"action":"edit_note","sheet":sheet.id,"note":id,"text":"Revised"}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"set_title","sheet":sheet.id,"field":"number","text":"EB-02"}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"edit_dimension","sheet":sheet.id,"dimension":dimension.id,"decimals":decimals}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"edit_view","sheet":sheet.id,"view":view.id,"hidden":!view.hidden}},
    ]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    note.id = Uuid::new_v4();
    note.text = "Keep this note".into();
    let added = DrawingTransaction::AddNote {
        sheet: sheet.id,
        note,
    };
    let mut expected = data.persistent.clone();
    expected.apply(added.clone());
    w.manual(&data, added);
    let mut conflict = w.project.fork_replica(UserId::new());
    let mut cb = ChangeBuilder::from(&conflict);
    for text in ["Temporary", "Revised"] {
        data.apply_persistent(
            DrawingTransaction::EditNote {
                id,
                change: NoteChange::SetText(text.into()),
            },
            &mut cb,
        );
    }
    conflict.apply_changes(cb, &reg).unwrap();
    assert!(matches!(
        revert::proposal(conflict.fork_replica(UserId::new()), key, &w.cache),
        Err(Error::Stale)
    ));
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&data, &expected);
}

#[test]
fn revert_puts_the_names_and_the_order_of_sheets_back() {
    use drawing_module::{DrawingTransaction, NoteChange};
    let reg = modules::registry();
    let mut w = Window::new(
        Project::from_bytes(include_bytes!("data/assistant-drawing/box"), &reg).unwrap(),
    );
    let initial = w.view();
    let (doc, data) = initial
        .documents()
        .find_map(|doc| {
            let data = initial.open_data_by_id::<DrawingModule>(doc.primary())?;
            Some((doc.id.uuid(), data))
        })
        .unwrap();
    let first = data.persistent.sheets()[0].clone();
    let second = drawing_module::Sheet::new("Second", first.paper, first.scale);
    w.manual(&data, DrawingTransaction::AddSheet(second));
    let before = w.view();
    let data = before.open_data_by_id::<DrawingModule>(data.id).unwrap();
    let ops = json!([
        {"op":"drawing_edit","document":doc,"edit":{"action":"rename_sheet","sheet":first.id,"name":"Overview"}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"move_sheet","sheet":first.id,"position":2}},
    ]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let names = |w: &Window| {
        let view = w.view();
        let drawing = view.open_data_by_id::<DrawingModule>(data.id).unwrap();
        let names = drawing.persistent.sheets().iter().map(|s| s.name.clone());
        names.collect::<Vec<_>>()
    };
    assert_eq!(names(&w), ["Second", "Overview"]);
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    // A later note of the designer stays.
    let change = DrawingTransaction::EditNote {
        id: first.notes()[0].id,
        change: NoteChange::SetText("Keep this note".into()),
    };
    let mut expected = data.persistent.clone();
    expected.apply(change.clone());
    w.manual(&data, change);
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&data, &expected);
}

#[test]
fn assembly_revert_preserves_a_later_move_of_another_instance() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    let mut f = common::Fixture::new();
    let (part, source) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 19, source, 5.);
    f.place(assembly, 20, source, 10.);
    let instance = Uuid::from_u128(19);
    let ops = [
        json!({"op":"assembly_edit","document":doc,"edit":{"action":"move","instance":instance,"translation_mm":[3.,0.,0.]}}),
        json!({"op":"assembly_edit","document":doc,"edit":{"action":"insert","source_document":part,"translation_mm":[12.,0.,0.],"rotation_deg":[0.,0.,0.]}}),
    ];
    for count in [1, 2] {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let initial = w.view();
        let data = initial.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        w.batch(doc.uuid(), &json!(ops[..count]), false, Uuid::new_v4())
            .unwrap();
        let key = w.project.log().last().unwrap().key();
        let later = AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(20),
            change: InstanceChange::SetPlacement(common::instance(20, source, 7.).placement),
        };
        let mut expected = data.persistent.clone();
        expected.apply(later.clone());
        w.manual(&data, later);
        w.undo_batch(key).unwrap();
        w.check_manual_undo(&data, &expected);
    }
}

#[test]
fn revert_cannot_drop_a_sheet_that_now_holds_a_designers_note() {
    use drawing_module::{DrawingTransaction, Finite, Note};
    let mut f = common::Fixture::new();
    let (source, _) = f.part(0.);
    let (doc, data) = f.document::<DrawingModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"start_sheet","source_document":source,"direction":"front"}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let drawing = view.open_data_by_id::<DrawingModule>(data).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    drawing.apply_persistent(
        DrawingTransaction::AddNote {
            sheet: drawing.persistent.sheets()[0].id,
            note: Note {
                id: Uuid::new_v4(),
                text: "Keep".into(),
                at: [Finite::ZERO; 2],
            },
        },
        &mut cb,
    );
    w.project.apply_changes(cb, &modules::registry()).unwrap();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn undo_in_the_assembly_can_still_remove_a_manually_inserted_placement() {
    use assembly_module::assembly::AssemblyTransaction;
    let mut f = common::Fixture::new();
    let (part, source) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"insert","source_document":part,"translation_mm":[3.,0.,0.],"rotation_deg":[0.,0.,0.]}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let manual = common::instance(20, source, 7.);
    let view = w.view();
    let mut cb = ChangeBuilder::from(&view);
    view.open_data_by_id::<AssemblyModule>(assembly)
        .unwrap()
        .apply_persistent(AssemblyTransaction::AddInstance(manual.clone()), &mut cb);
    w.project
        .apply_changes_in(cb, assembly, &modules::registry())
        .unwrap();
    let instances = |w: &Window| {
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
            .instances()
            .to_vec()
    };
    w.undo_batch(key).unwrap();
    assert_eq!(instances(&w), std::slice::from_ref(&manual));
    w.project.undo_in(assembly);
    assert!(instances(&w).is_empty());
    w.project.redo_in(assembly);
    assert_eq!(instances(&w), [manual]);
}

#[test]
fn replacing_a_placement_would_mask_undo_even_when_the_designer_moved_it_back() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    let mut f = common::Fixture::new();
    let (_, source) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 19, source, 5.);
    f.place(assembly, 20, source, 10.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let initial = w.view();
    let original = initial.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"remove_instance","instance":Uuid::from_u128(19)}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    // Placements append. Restoring the first in order requires recreating the second.
    for x in [7., 10.] {
        w.manual(
            &data,
            AssemblyTransaction::EditInstance {
                id: Uuid::from_u128(20),
                change: InstanceChange::SetPlacement(common::instance(20, source, x).placement),
            },
        );
    }
    // Undoing both moves before Revert leaves them on the Redo stack.
    w.project.undo();
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.redo();
    w.project.redo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.undo();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent
            .instances()[0]
            .placement,
        common::instance(20, source, 7.).placement
    );
    w.project.redo();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(assembly)
            .unwrap()
            .persistent,
        data.persistent
    );
    // A fresh edit on this stack discards the moves and can itself be undone.
    w.project.undo();
    w.project.undo();
    let units = AssemblyTransaction::SetLengthUnit(modeling_module::expression::LengthUnit::Inch);
    let mut expected = original.persistent.clone();
    expected.apply(units.clone());
    w.manual(&data, units);
    w.undo_batch(key).unwrap();
    w.check_manual_undo(&original, &expected);
}

#[test]
fn rebuilding_a_sheet_cannot_hide_undo_of_a_later_note_deletion() {
    use drawing_module::DrawingTransaction;
    let mut w = Window::new(
        Project::from_bytes(
            include_bytes!("data/assistant-drawing/box"),
            &modules::registry(),
        )
        .unwrap(),
    );
    let initial = w.view();
    let (doc, data) = initial
        .documents()
        .find_map(|doc| {
            Some((
                doc.id.uuid(),
                initial.open_data_by_id::<DrawingModule>(doc.primary())?,
            ))
        })
        .unwrap();
    let sheet = &data.persistent.sheets()[0];
    let mut note = sheet.notes()[0].clone();
    // Restoring the first note in order needs more than appending it.
    note.id = Uuid::new_v4();
    w.manual(
        &data,
        DrawingTransaction::AddNote {
            sheet: sheet.id,
            note: note.clone(),
        },
    );
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{"action":"delete_note","sheet":sheet.id,"note":sheet.notes()[0].id}}]);
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    note.id = Uuid::new_v4();
    w.manual(
        &data,
        DrawingTransaction::AddNote {
            sheet: sheet.id,
            note: note.clone(),
        },
    );
    w.manual(&data, DrawingTransaction::RemoveNote(note.id));
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.undo();
    assert_eq!(
        w.view()
            .open_data_by_id::<DrawingModule>(data.id)
            .unwrap()
            .persistent
            .note(note.id),
        Some(&note)
    );
    w.project.redo();
    assert!(w
        .view()
        .open_data_by_id::<DrawingModule>(data.id)
        .unwrap()
        .persistent
        .note(note.id)
        .is_none());
}

fn note_history(pending_redo: bool, move_to: Option<[f64; 2]>) {
    use drawing_module::{DrawingTransaction, NoteChange};
    let mut w = Window::new(
        Project::from_bytes(
            include_bytes!("data/assistant-drawing/box"),
            &modules::registry(),
        )
        .unwrap(),
    );
    let initial = w.view();
    let (doc, data) = initial
        .documents()
        .find_map(|doc| {
            Some((
                doc.id.uuid(),
                initial.open_data_by_id::<DrawingModule>(doc.primary())?,
            ))
        })
        .unwrap();
    let sheet = &data.persistent.sheets()[0];
    let note = &sheet.notes()[0];
    let mut ops = json!([
        {"op":"drawing_edit","document":doc,"edit":{"action":"edit_note","sheet":sheet.id,"note":note.id,"text":"Assistant"}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"edit_note","sheet":sheet.id,"note":note.id,"text":note.text}},
        {"op":"drawing_edit","document":doc,"edit":{"action":"add_note","sheet":sheet.id,"text":"Extra"}},
    ]);
    if let Some(at) = move_to {
        ops[0]["edit"]["at_mm"] = json!(at);
    }
    w.batch(doc, &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    for text in ["Manual", &note.text] {
        w.manual(
            &data,
            DrawingTransaction::EditNote {
                id: note.id,
                change: NoteChange::SetText(text.into()),
            },
        );
    }
    if pending_redo {
        w.project.undo();
        w.project.undo();
    }
    w.undo_batch(key).unwrap();
    let drawing = |w: &Window| {
        w.view()
            .open_data_by_id::<DrawingModule>(data.id)
            .unwrap()
            .persistent
            .clone()
    };
    assert_eq!(&drawing(&w), data.persistent);
    if pending_redo {
        w.project.redo();
    } else {
        w.project.undo();
    }
    assert_eq!(drawing(&w).note(note.id).unwrap().text, "Manual");
    w.project.redo();
    assert_eq!(&drawing(&w), data.persistent);
}

#[test]
fn reverting_an_added_note_preserves_undo_of_an_edit_to_the_original_note() {
    note_history(false, None);
}

#[test]
fn reverting_an_added_note_preserves_redo_of_an_edit_to_the_original_note() {
    note_history(true, None);
}

#[test]
fn reverting_a_note_move_preserves_redo_of_its_text() {
    note_history(true, Some([40., 78.]));
}

#[test]
fn revert_leaves_unchanged_step_and_placement_fields_for_redo() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    let mut f = common::Fixture::new();
    let (doc, part) = f.part(0.);
    let (assembly, places) = f.document::<AssemblyModule>();
    f.place(places, 19, part, 5.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let initial = w.view();
    let data = initial.open_data_by_id::<ModelingModule>(part).unwrap();
    let step = data.persistent.steps()[1].id;
    let instance = Uuid::from_u128(19);
    let ops = json!([
        {"op":"part_edit","document":doc,"edit":{"action":"suppress","step":step,"suppressed":true}},
        {"op":"part_edit","document":doc,"edit":{"action":"suppress","step":step,"suppressed":false}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"ground","instance":instance,"grounded":true}},
        {"op":"assembly_edit","document":assembly,"edit":{"action":"ground","instance":instance,"grounded":false}},
        {"op":"part_edit","document":doc,"edit":{"action":"rename","step":data.persistent.steps()[0].id,"name":"Outline"}}
    ]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    w.manual(
        &data,
        ModelingTransaction::Suppress {
            step_id: step,
            suppressed: true,
        },
    );
    w.manual(
        &initial.open_data_by_id::<AssemblyModule>(places).unwrap(),
        AssemblyTransaction::EditInstance {
            id: instance,
            change: InstanceChange::SetGrounded(true),
        },
    );
    w.project.undo();
    w.project.undo();
    w.undo_batch(key).unwrap();
    w.project.redo();
    w.project.redo();
    let view = w.view();
    let steps = view
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps();
    assert_eq!(steps[0].name, data.persistent.steps()[0].name);
    assert!(steps[1].suppressed);
    assert!(
        view.open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
            .instance(instance)
            .unwrap()
            .grounded
    );
}

#[test]
fn revert_refuses_to_mask_redo_of_a_change_to_the_same_field() {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    let (doc, places) = f.document::<AssemblyModule>();
    f.place(places, 19, part, 5.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let id = Uuid::from_u128(19);
    let ops = json!([{"op":"assembly_edit","document":doc,"edit":{"action":"move","instance":id,"translation_mm":[3.,0.,0.]}}]);
    w.batch(doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    let key = w.project.log().last().unwrap().key();
    let view = w.view();
    let data = view.open_data_by_id::<AssemblyModule>(places).unwrap();
    let placement = common::instance(19, part, 7.).placement;
    w.manual(
        &data,
        AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetPlacement(placement),
        },
    );
    w.project.undo();
    let len = w.project.log_len();
    assert_eq!(w.undo_batch(key), Err(Error::Stale));
    assert_eq!(w.project.log_len(), len);
    w.project.redo();
    assert_eq!(
        w.view()
            .open_data_by_id::<AssemblyModule>(places)
            .unwrap()
            .persistent
            .instance(id)
            .unwrap()
            .placement,
        placement
    );
}
