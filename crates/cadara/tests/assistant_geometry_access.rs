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

use authority::{Authority, Dispatch, Open, Target, Work};
use common::Fixture;
use desktop_mcp::policy::{Call, Error, Role};
use model_cache::ModelCache;
use project::{ModuleRegistry, Project, UserId};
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
