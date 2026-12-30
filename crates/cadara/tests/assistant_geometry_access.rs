//! Geometry must stay bound to the exact grant, query, occurrence and model.
#![cfg(not(target_arch = "wasm32"))]

#[path = "common/assistant_work.rs"]
mod assistant_work;
#[path = "../src/assistants/authority.rs"]
pub mod authority;
#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;

use assembly_module::{
    assembly::{AssemblyTransaction, InlinePart, InstanceTarget},
    AssemblyModule,
};
use authority::{Authority, Dispatch, Open, Target, Work};
use common::Fixture;
use desktop_mcp::policy::{Call, Error, Role};
use model_cache::ModelCache;
use modeling_module::{
    body::BodyId,
    operation::{
        import::{FileFormat, Import},
        sketch::Plane,
        split::{Split, SplitTool},
        ModelingOperation,
    },
    persistent_data::{ModelingTransaction, RenameBody},
    ModelingModule,
};
use project::{DataId, ModuleRegistry, Project, UserId};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

struct Window {
    project: Project,
    reg: ModuleRegistry,
    cache: Arc<ModelCache>,
    auth: Authority,
}

impl Window {
    fn for_fixture(f: &Fixture) -> Self {
        Self {
            project: f.project().fork_replica(UserId::new()),
            reg: modules::registry(),
            cache: Arc::new(ModelCache::new(modules::kinds())),
            auth: Authority::default(),
        }
    }

    fn view(&mut self, label: &str) -> Uuid {
        let channel = Uuid::new_v4();
        self.auth.connect(channel, label.to_owned());
        let target = Target::new(
            "/private/scratch".into(),
            "Part".into(),
            &self.project,
            &self.cache,
            &self.project.create_view(&self.reg).unwrap(),
        )
        .unwrap();
        self.auth
            .approve(
                channel,
                &target,
                Role::View,
                Open {
                    project: &mut self.project,
                    cache: &self.cache,
                    reg: &self.reg,
                },
                || true,
            )
            .unwrap();
        channel
    }

    fn begin(&mut self, channel: Uuid, mut args: Value) -> Result<Work, Error> {
        args["grant"] = json!(self.auth.get(channel).unwrap().id);
        let call = Call::parse("geometry", args)?;
        let Dispatch::Run(work) =
            self.auth
                .begin(channel, &self.project, &self.cache, &self.reg, call)?
        else {
            panic!("A geometry read requires fresh evidence.")
        };
        Ok(*work)
    }

    fn read(&mut self, channel: Uuid, args: Value) -> Result<Value, Error> {
        let done = self
            .begin(channel, args)?
            .run(|_, _| panic!("Geometry must use scoped dispatch."));
        self.auth.finish(
            channel,
            &mut self.project,
            &self.cache,
            &self.reg,
            done,
            || true,
        )
    }
}

#[test]
fn the_same_page_reuses_opaque_selections_only_in_its_own_grant() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.);
    let (other, _) = f.part(3.);
    let mut w = Window::for_fixture(&f);
    let a = w.view("A");
    let b = w.view("B");
    let query = json!({"document":doc,"query":"bodies"});
    let page = w.read(a, query.clone()).unwrap();
    assert_eq!(page["result"]["items"][0]["name"], "Part 1");
    let pick = &page["result"]["items"][0]["selection"];
    assert_eq!(pick["kind"], "body");
    assert_eq!(pick["path"], json!([]));
    assert_ne!(pick["snapshot"], page["revision"]);
    assert_eq!(pick.as_object().unwrap().len(), 5);
    assert_eq!(w.read(a, query.clone()).unwrap(), page);
    let own = w.read(b, query).unwrap();
    let mut measure =
        json!({"document":doc,"query":"properties","snapshot":page["snapshot"],"first":pick});
    let value = w.read(a, measure.clone()).unwrap();
    assert_eq!(value["result"]["volume_mm3"].as_f64().unwrap().round(), 1.);
    assert_eq!(w.read(b, measure.clone()), Err(Error::Stale));
    measure["snapshot"] = own["snapshot"].clone();
    measure["first"]["snapshot"] = own["snapshot"].clone();
    assert_eq!(w.read(b, measure.clone()), Err(Error::Stale));
    measure["first"] = pick.clone();
    measure["snapshot"] = page["snapshot"].clone();
    measure["document"] = json!(other);
    measure["first"]["document"] = json!(other);
    assert_eq!(w.read(a, measure), Err(Error::Stale));
}

fn name_body(f: &mut Fixture, part: DataId, index: usize, name: &str) -> BodyId {
    let built = ModelCache::new(modules::kinds())
        .built(&f.view(), part)
        .unwrap();
    let id = built.bodies[index].id.clone();
    f.modeling(
        part,
        ModelingTransaction::RenameBody(RenameBody {
            id: id.clone(),
            new_name: name.to_owned(),
        }),
    );
    id
}

#[test]
fn duplicate_imported_names_on_one_step_keep_distinct_selections() {
    let mut f = Fixture::new();
    let (doc, part) = f.document::<ModelingModule>();
    let file = include_bytes!("../../occara/tests/data/bracket.step");
    let attachment = f.attach(Arc::new(project::Attachment::new(file.to_vec())));
    f.step(
        part,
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
    name_body(&mut f, part, 0, "Lid");
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let page = w
        .read(channel, json!({"document":doc,"query":"bodies"}))
        .unwrap();
    let rows = page["result"]["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["name"], "Lid");
    assert_eq!(rows[1]["name"], "Pin");
    assert_eq!(rows[2]["name"], "Pin");
    assert_eq!(rows[1]["step"], rows[2]["step"]);
    assert_ne!(rows[1]["selection"]["id"], rows[2]["selection"]["id"]);
    let mut args = json!({"document":doc,"query":"properties","snapshot":page["snapshot"]});
    let centers = [1, 2].map(|i| {
        args["first"] = rows[i]["selection"].clone();
        w.read(channel, args.clone()).unwrap()["result"]["centroid_mm"][0]
            .as_f64()
            .unwrap()
    });
    assert!((centers[1] - centers[0] - 24.).abs() < 1e-6);
    args["first"]["name"] = json!("Pin");
    assert_eq!(w.read(channel, args), Err(Error::Invalid));
}

#[test]
fn a_split_keeps_the_name_only_on_the_original_piece() {
    let mut f = Fixture::new();
    let (doc, part) = f.part(-0.5);
    let body = name_body(&mut f, part, 0, "Lid");
    f.step(
        part,
        3,
        ModelingOperation::Split(Split {
            bodies: vec![body],
            tool: Some(SplitTool::World(Plane::YZ)),
        }),
    );
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let page = w
        .read(channel, json!({"document":doc,"query":"bodies"}))
        .unwrap();
    let rows = page["result"]["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "Lid");
    assert_eq!(rows[0]["step"], json!(Uuid::from_u128(2)));
    assert_eq!(rows[1]["name"], "Part 2");
    assert!(rows.iter().all(|row| row["split_piece"] == true));
}

#[test]
fn a_nested_placement_names_only_the_selected_body_of_its_inline_part() {
    let mut f = Fixture::new();
    let (inner_doc, inner) = f.document::<AssemblyModule>();
    let part = f.inline_part(inner_doc);
    f.change(
        inner,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: part,
            name: "Housing".into(),
        }),
    );
    f.cube(part, 3., 3);
    name_body(&mut f, part, 0, "Base");
    let mut placed = common::instance(11, part, 0.);
    placed.name = "Cover".into();
    placed.target = InstanceTarget::Body(name_body(&mut f, part, 1, "Lid"));
    f.change(inner, AssemblyTransaction::AddInstance(placed));
    let (doc, outer) = f.document::<AssemblyModule>();
    f.place(outer, 20, inner, 0.);
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let path = [Uuid::from_u128(20), Uuid::from_u128(11)];
    let page = w
        .read(
            channel,
            json!({"document":doc,"query":"bodies","path":path}),
        )
        .unwrap();
    let rows = page["result"]["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "Lid");
    assert_eq!(rows[0]["step"], json!(Uuid::from_u128(4)));
    assert_eq!(rows[0]["selection"]["path"], json!(path));
    let direct = w
        .read(
            channel,
            json!({"document":inner_doc,"query":"bodies","path":[path[1]]}),
        )
        .unwrap();
    let body = &direct["result"]["items"][0];
    assert_eq!(body["name"], "Lid");
    assert_ne!(body["selection"]["id"], rows[0]["selection"]["id"]);
    let wrong = json!({"document":doc,"query":"bodies","path":[path[1]]});
    assert_eq!(w.read(channel, wrong), Err(Error::Stale));
}

#[test]
fn a_rename_invalidates_old_picks_and_returns_bounded_project_text() {
    let mut f = Fixture::new();
    let (doc, part) = f.part(0.);
    let body = name_body(&mut f, part, 0, "Lid");
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let query = json!({"document":doc,"query":"bodies"});
    let old = w.read(channel, query.clone()).unwrap();
    assert_eq!(old["result"]["items"][0]["name"], "Lid");
    let view = w.project.create_view(&w.reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let mut changes = project::ChangeBuilder::from(&data);
    data.apply_persistent(
        ModelingTransaction::RenameBody(RenameBody {
            id: body,
            new_name: format!("Lid\u{202e}\0{}", "é".repeat(1500)),
        }),
        &mut changes,
    );
    w.project.apply_changes(changes, &w.reg).unwrap();
    let current = w.read(channel, query).unwrap();
    let name = current["result"]["items"][0]["name"].as_str().unwrap();
    assert!(name.starts_with("Lid��é"));
    assert_eq!(name.chars().count(), 1024);
    let stale = json!({"document":doc,"query":"properties","snapshot":old["snapshot"],
        "first":old["result"]["items"][0]["selection"]});
    assert_eq!(w.read(channel, stale), Err(Error::Stale));
}

#[test]
fn measurements_accept_two_real_placements_and_reject_swapped_paths_and_kinds() {
    let mut f = Fixture::new();
    let part = f.part(0.).1;
    let (root, assembly) = f.document::<assembly_module::AssemblyModule>();
    f.place(assembly, 10, part, 0.);
    f.place(assembly, 11, part, 5.);
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let mut pick = |id| {
        w.read(
            channel,
            json!({"query":"vertices","document":root,"path":[Uuid::from_u128(id)]}),
        )
        .unwrap()["result"]["items"][0]["selection"]
            .clone()
    };
    let first = pick(10);
    let second = pick(11);
    assert_ne!(first["id"], second["id"]);
    let args = json!({"document":root,"query":"measure","snapshot":first["snapshot"],"first":first,"second":second});
    let result = w.read(channel, args.clone()).unwrap();
    assert!(!result["result"]["quantities"]
        .as_array()
        .unwrap()
        .is_empty());
    for (field, forged) in [
        ("path", first["path"].clone()),
        ("kind", json!("face")),
        ("id", first["id"].clone()),
    ] {
        let mut bad = args.clone();
        bad["second"][field] = forged;
        assert_eq!(w.read(channel, bad), Err(Error::Stale));
    }
    assert_eq!(w.read(channel, args).unwrap(), result);
}

#[test]
fn geometry_continuations_are_bound_to_the_complete_query() {
    let mut f = Fixture::new();
    let (root, part) = f.part(0.);
    f.cube(part, 3., 3);
    f.cube(part, 6., 5);
    let (other, _) = f.part(9.);
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let read = w
        .read(channel, json!({"query":"edges","document":root}))
        .unwrap();
    let next = &read["result"]["next_offset"];
    assert_eq!(next, 32);
    let continuation =
        json!({"document":root,"query":"edges","offset":next,"snapshot":read["snapshot"]});
    for (field, forged) in [
        ("document", json!(other)),
        ("query", json!("vertices")),
        ("offset", json!(1)),
        ("path", json!([Uuid::new_v4()])),
    ] {
        let mut bad = continuation.clone();
        bad[field] = forged;
        assert!(matches!(w.begin(channel, bad), Err(Error::Stale)));
    }
    let result = w.read(channel, continuation.clone()).unwrap();
    assert_eq!(result["result"]["items"].as_array().unwrap().len(), 4);
    assert_eq!(w.read(channel, continuation).unwrap(), result);
}

#[test]
fn an_old_completion_cannot_publish_picks_after_stop_or_reopen() {
    let mut f = Fixture::new();
    let (root, _) = f.part(0.);
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let args = json!({"document":root,"query":"faces"});
    let read = w.read(channel, args.clone()).unwrap();
    let done = w
        .begin(channel, args.clone())
        .unwrap()
        .run(|_, _| unreachable!());
    w.auth.stop(channel);
    assert_eq!(
        w.auth
            .finish(channel, &mut w.project, &w.cache, &w.reg, done, || true),
        Err(Error::Denied)
    );
    let channel = w.view("A");
    let done = w
        .begin(channel, args.clone())
        .unwrap()
        .run(|_, _| unreachable!());
    w.cache = Arc::new(ModelCache::new(modules::kinds()));
    assert_eq!(
        w.auth
            .finish(channel, &mut w.project, &w.cache, &w.reg, done, || true),
        Err(Error::Denied)
    );
    let channel = w.view("A");
    let mut old = args.clone();
    old["snapshot"] = read["snapshot"].clone();
    assert_eq!(w.read(channel, old), Err(Error::Stale));
    assert_ne!(w.read(channel, args).unwrap()["snapshot"], read["snapshot"]);
}

#[test]
fn delayed_workers_cannot_replace_the_first_page_or_outlive_an_edit() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::for_fixture(&f);
    let channel = w.view("A");
    let args = json!({"document":doc,"query":"bodies"});
    let launch = |w: &mut Window| {
        w.begin(channel, args.clone())
            .unwrap()
            .spawn(
                Arc::new(ModelCache::new(modules::kinds())),
                Default::default(),
                |_, _, _, _| unreachable!(),
            )
            .unwrap()
    };
    let finish = |w: &mut Window, receiver: std::sync::mpsc::Receiver<authority::Completion>| {
        let done = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        w.auth
            .finish(channel, &mut w.project, &w.cache, &w.reg, done, || true)
    };
    let delayed = launch(&mut w);
    let winner = w.read(channel, args.clone()).unwrap();
    assert_eq!(finish(&mut w, delayed), Err(Error::Stale));
    assert_eq!(w.read(channel, args.clone()).unwrap(), winner);
    let after_edit = launch(&mut w);
    let view = w.project.create_view(&w.reg).unwrap();
    let mut changes = project::ChangeBuilder::from(&view);
    view.open_document(doc).unwrap().delete(&mut changes);
    w.project.apply_changes(changes, &w.reg).unwrap();
    assert_eq!(finish(&mut w, after_edit), Err(Error::Stale));
    let old = json!({"document":doc,"query":"properties","snapshot":winner["snapshot"],
        "first":winner["result"]["items"][0]["selection"]});
    assert!(matches!(w.begin(channel, old), Err(Error::Stale)));
}
