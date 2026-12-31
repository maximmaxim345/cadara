//! One approval with several branches. Nothing issued on one may work on another.
use super::extrude::TargetStep;
use super::*;
use project::LogKey;

#[path = "ideas.rs"]
mod ideas;

struct Ideas {
    f: Fixture,
    auth: Authority,
    channel: Uuid,
    plate: TargetStep,
    /// The branch made at approval.
    first: Uuid,
}

impl Ideas {
    fn new() -> Self {
        let mut f = Fixture::new();
        let plate = TargetStep::add(&mut f, "Plate");
        plate.make_literal(&mut f, 5.);
        let mut auth = Authority::default();
        let channel = f.admit(&mut auth, "A", Role::Own);
        let first = auth.get(channel).unwrap().target.branch.uuid();
        Self {
            f,
            auth,
            channel,
            plate,
            first,
        }
    }

    /// With a second branch from the shared design, which is current now.
    fn two() -> (Self, Uuid) {
        let mut w = Self::new();
        let second = w.create("round base", None);
        (w, second)
    }

    fn start(&mut self, channel: Uuid, name: &str, from: Option<Uuid>) -> Result<Value, Error> {
        let mut args = json!({"grant":self.auth.get(channel).unwrap().id,"name":name});
        if let Some(from) = from {
            args["from"] = json!(from);
        }
        let call = Call::parse("create_branch", args)?;
        let open = Open {
            project: &mut self.f.project,
            cache: &self.f.cache,
            reg: &self.f.reg,
        };
        self.auth.create_branch(channel, open, &call, || true)
    }

    fn create(&mut self, name: &str, from: Option<Uuid>) -> Uuid {
        let reply = self.start(self.channel, name, from).unwrap();
        assert_eq!(reply["branch_name"], format!("Assistant A: {name}"));
        serde_json::from_value(reply["branch"].clone()).unwrap()
    }

    fn call(&mut self, name: &str, args: Value) -> Result<Value, Error> {
        self.f.invoke(&mut self.auth, self.channel, name, args)
    }

    fn on(&mut self, branch: Uuid, name: &str, mut args: Value) -> Result<Value, Error> {
        args["branch"] = json!(branch);
        self.call(name, args)
    }

    fn revision(&mut self, branch: Uuid) -> Value {
        self.on(branch, "documents", json!({})).unwrap()["revision"].clone()
    }

    fn width_call(&mut self, branch: Uuid, value: u32) -> Value {
        json!({"grant":self.auth.get(self.channel).unwrap().id,"branch":branch,
            "document":self.f.document.uuid(),"parameter":self.f.parameter,"unit":"mm","value":value,
            "revision":self.revision(branch),"request_id":Uuid::new_v4()})
    }

    fn set_width(&mut self, branch: Uuid, value: u32) {
        let call = self.width_call(branch, value);
        let work = Call::parse("change_parameter", call).unwrap();
        let done = self.f.work(&mut self.auth, self.channel, work).run(change);
        self.f.finish(&mut self.auth, self.channel, done).unwrap();
    }

    fn width(&self, branch: Uuid) -> String {
        let mut copy = self.f.project.fork_replica(project::UserId::new());
        copy.switch_branch(BranchId::from_uuid(branch));
        self.width_in(&copy)
    }

    /// The width the owner sees on the branch they have open.
    fn shown(&self) -> String {
        self.width_in(&self.f.project)
    }

    // The project has two parts, so the shared helper would read either.
    fn width_in(&self, project: &Project) -> String {
        let view = project.create_view(&self.f.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(self.f.data).unwrap();
        let parameters = part.persistent.parameters();
        let width = parameters.iter().find(|p| p.id == self.f.parameter);
        width.unwrap().expression.text.clone()
    }

    fn depth(&self, branch: Uuid) -> f64 {
        let mut copy = self.f.project.fork_replica(project::UserId::new());
        copy.switch_branch(BranchId::from_uuid(branch));
        design::extrusion::literal_depth(&self.plate.saved(&copy)).unwrap()
    }

    /// The owner works on `branch` and goes back to Main.
    fn owner(&mut self, branch: BranchId, edit: impl FnOnce(&mut Fixture)) {
        self.f.project.switch_branch(branch);
        edit(&mut self.f);
        self.f.project.switch_branch(BranchId::main());
    }

    fn owner_sets_width(&mut self, branch: BranchId, value: u32) {
        let tool = Tool::ChangeParameter {
            document: self.f.document.uuid(),
            parameter: self.f.parameter,
            value: f64::from(value),
            unit: "mm".into(),
        };
        self.owner(branch, |f| {
            change(&mut f.project, &tool).unwrap();
        });
    }

    fn owner_deletes(&mut self, branch: Uuid) {
        let branch = BranchId::from_uuid(branch);
        self.f.project.delete_branch(branch, &self.f.reg).unwrap();
        self.window_update();
    }

    /// What the window does on every update.
    fn window_update(&mut self) {
        let view = self.f.project.create_view(&self.f.reg).unwrap();
        self.auth.retain(|_, grant| {
            grant.is_none_or(|g| g.still_open(&self.f.project, &self.f.cache, &view, &self.f.reg))
        });
    }

    fn resize(&self, step: Value, distance: f64) -> Value {
        json!([{"op":"change_extrude","document":self.plate.document,"step":step,"distance_mm":distance}])
    }

    fn batch(&mut self, branch: Uuid, distance: f64) -> LogKey {
        let args = json!({"operations":self.resize(json!(self.plate.step), distance),
            "revision":self.revision(branch),"request_id":Uuid::new_v4()});
        self.on(branch, "batch", args).unwrap();
        self.f.project.log().last().unwrap().key()
    }
}

fn is_design(result: Result<Value, Error>, words: &str) {
    match result {
        Err(Error::Design(reason)) => assert!(reason.contains(words), "{reason}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn ideas_start_from_the_shared_design_or_from_an_own_branch() {
    let mut w = Ideas::new();
    let first = w.first;
    let host = w.f.project.current_session();
    let rows = w.call("branches", json!({})).unwrap();
    assert!(rows.get("branch").is_none());
    assert_eq!(rows["result"]["items"][0]["from"], "shared");
    w.owner_sets_width(BranchId::main(), 25);
    w.set_width(first, 30);
    // The owner's later edit is not part of what they shared.
    let round = w.create("round base", None);
    assert_eq!(w.width(round), "20 mm");
    let tall = w.create("round base, tall", Some(first));
    assert_eq!(w.width(tall), "30 mm");
    let rows = w.call("branches", json!({})).unwrap();
    let row = |id: Uuid| {
        let mut items = rows["result"]["items"].as_array().unwrap().iter();
        items.find(|b| b["branch"] == json!(id)).unwrap().clone()
    };
    assert_eq!(rows["result"]["items"].as_array().unwrap().len(), 3);
    assert_eq!(row(round)["from"], "shared");
    assert_eq!(row(tall)["from"], json!(first));
    assert_eq!(row(tall)["current"], true);
    assert_eq!(row(first)["current"], false);
    assert_eq!(rows["branch"], json!(tall));
    let switched = w.on(round, "switch_branch", json!({})).unwrap();
    assert_eq!(switched["branch_name"], "Assistant A: round base");
    assert_eq!(w.auth.status(w.channel).unwrap()["branch"], json!(round));
    assert_eq!(
        w.call("documents", json!({})).unwrap()["branch"],
        json!(round)
    );

    // The owner stays on their branch and finds all three in History.
    assert_eq!(w.f.project.current_branch(), BranchId::main());
    assert_ne!(host, None);
    assert_eq!(w.f.project.current_session(), host);
    assert_eq!(w.shown(), "25 mm");
    let bytes = w.f.project.to_bytes(&w.f.reg).unwrap();
    let saved = Project::from_bytes(&bytes, &w.f.reg).unwrap();
    for branch in [first, round, tall] {
        let listed = saved.branches(&w.f.reg).unwrap();
        let listed = listed.iter().find(|b| b.id.uuid() == branch).unwrap();
        assert_eq!(listed.author_name.as_deref(), Some("Assistant A"));
    }
}

#[test]
fn at_most_eight_branches_and_only_names_the_app_takes() {
    let mut w = Ideas::new();
    w.f.project
        .create_branch(BranchId::new(), "Assistant A: Taken", &w.f.reg)
        .unwrap();
    w.f.project.switch_branch(BranchId::main());
    w.create("one", None);
    let len = w.f.project.log_len();
    for name in ["taken", "ONE"] {
        let refused = w.start(w.channel, name, None);
        is_design(
            refused,
            "no other branch of this project has. Call branches, it may",
        );
    }
    // What the connections box says about the current branch.
    for name in ["square working here", "Working Here: square"] {
        is_design(
            w.start(w.channel, name, None),
            "leave out what the app says",
        );
    }
    assert_eq!(w.f.project.log_len(), len);
    let mut last = Uuid::nil();
    for name in ["two", "three", "four", "five", "six", "seven"] {
        last = w.create(name, None);
    }
    let len = w.f.project.log_len();
    is_design(w.start(w.channel, "eight", None), "8 branches");
    assert_eq!(w.f.project.log_len(), len);
    w.owner_deletes(last);
    w.create("eight", None);
}

#[test]
fn view_main_and_foreign_branches_get_no_new_rights() {
    let (mut w, second) = Ideas::two();
    let owners = BranchId::new();
    w.f.project.create_branch(owners, "Mine", &w.f.reg).unwrap();
    w.f.project.switch_branch(BranchId::main());
    let other = w.f.admit(&mut w.auth, "B", Role::Own);
    let others = w.auth.get(other).unwrap().target.branch.uuid();
    let earlier = w.f.admit(&mut w.auth, "C", Role::Own);
    let earlier_branch = w.auth.get(earlier).unwrap().target.branch.uuid();
    w.auth.stop(earlier);
    let len = w.f.project.log_len();
    // An unknown ID and a private branch look the same.
    for foreign in [
        Uuid::nil(),
        owners.uuid(),
        others,
        earlier_branch,
        Uuid::new_v4(),
    ] {
        for name in ["switch_branch", "documents", "history", "branches"] {
            assert_eq!(w.on(foreign, name, json!({})), Err(Error::Denied));
        }
        let with = json!({"with":foreign});
        assert_eq!(w.call("compare_branches", with), Err(Error::Denied));
        assert_eq!(
            w.start(w.channel, "theirs", Some(foreign)),
            Err(Error::Denied)
        );
        let mut write = w.width_call(second, 40);
        write["branch"] = json!(foreign);
        let write = Call::parse("change_parameter", write).unwrap();
        assert!(matches!(
            w.f.dispatch(&mut w.auth, w.channel, write),
            Err(Error::Denied)
        ));
    }
    let rows = w.call("branches", json!({})).unwrap().to_string();
    for private in [others, owners.uuid(), earlier_branch] {
        assert!(!rows.contains(&private.to_string()));
    }
    for role in [Role::View, Role::Main] {
        let channel = w.f.admit(&mut w.auth, "D", role);
        for from in [None, Some(Uuid::nil()), Some(second)] {
            is_design(w.start(channel, "more", from), "Own branch");
        }
        let compared =
            w.f.invoke(&mut w.auth, channel, "compare_branches", json!({}));
        is_design(compared, "Own branch");
        let to = json!({"branch":second});
        assert_eq!(
            w.f.invoke(&mut w.auth, channel, "switch_branch", to),
            Err(Error::Denied)
        );
        assert_eq!(w.auth.approval(channel).unwrap().branches.len(), 1);
    }
    assert_eq!(w.f.project.log_len(), len);
    // Another connection's grant opens nothing here.
    let grant = w.auth.get(other).unwrap().id;
    let args = json!({"grant":grant,"name":"theirs"});
    let call = Call::parse("create_branch", args).unwrap();
    let denied = w.auth.create_branch(w.channel, w.f.open(), &call, || true);
    assert_eq!(denied, Err(Error::Denied));
    let args = json!({"grant":w.auth.get(w.channel).unwrap().id,"name":"late"});
    let call = Call::parse("create_branch", args).unwrap();
    let stopped = w.auth.create_branch(w.channel, w.f.open(), &call, || false);
    assert_eq!(stopped, Err(Error::Denied));
    assert_eq!(w.f.project.log_len(), len);
}

#[test]
fn revisions_picks_snapshots_and_aliases_stay_on_their_branch() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let document = json!({"document":w.plate.document});
    let page = w.on(first, "snapshot", document.clone()).unwrap();
    let there = w.on(second, "snapshot", document.clone()).unwrap();
    assert_ne!(page["snapshot"], there["snapshot"]);
    assert_ne!(page["revision"], there["revision"]);
    let pick = page["result"]["items"][0]["selection"].clone();
    let len = w.f.project.log_len();
    let write = |w: &Ideas, step: &Value, revision: &Value| {
        json!({"operations":w.resize(step.clone(), 7.),"revision":revision,
            "request_id":Uuid::new_v4()})
    };
    let literal = json!(w.plate.step);
    // A revision of the first, a pick of the first, both.
    for (step, revision) in [
        (&literal, &page["revision"]),
        (&pick, &there["revision"]),
        (&pick, &page["revision"]),
    ] {
        for preview in [false, true] {
            let mut args = write(&w, step, revision);
            args["preview"] = json!(preview);
            assert_eq!(w.on(second, "batch", args).unwrap_err().code(), "stale");
        }
    }
    let mut next = document;
    next["snapshot"] = page["snapshot"].clone();
    let refused = w.on(second, "snapshot", next.clone());
    assert_eq!(refused.unwrap_err().code(), "stale");
    next["query"] = json!("faces");
    let refused = w.on(second, "geometry", next);
    assert_eq!(refused.unwrap_err().code(), "stale");

    // An alias from a chunk on the first is unknown on the second.
    let request = json!(Uuid::new_v4());
    let mut named = w.resize(literal.clone(), 7.);
    named[0]["as"] = json!("plate");
    let chunk = |revision: &Value, index: u32, operations: &Value| json!({"revision":revision,"request_id":request,"index":index,"operations":operations});
    w.on(first, "stage_chunk", chunk(&page["revision"], 0, &named))
        .unwrap();
    let by_name = w.resize(json!({"ref":"plate"}), 8.);
    let later = chunk(&there["revision"], 1, &by_name);
    assert_eq!(w.on(second, "stage_chunk", later), Err(Error::Stale));
    let args =
        json!({"operations":by_name,"revision":there["revision"],"request_id":Uuid::new_v4()});
    assert_eq!(w.on(second, "batch", args).unwrap_err().code(), "invalid");
    assert_eq!(w.f.project.log_len(), len);
    // What belongs to the second still works after all of this.
    let own = there["result"]["items"][0]["selection"].clone();
    let args = write(&w, &own, &there["revision"]);
    w.on(second, "batch", args).unwrap();
    assert!((w.depth(second) - 7.).abs() < 1e-9);
    assert!((w.depth(first) - 5.).abs() < 1e-9);
}

#[test]
fn a_staged_job_and_its_id_stay_on_their_branch() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let request = json!(Uuid::new_v4());
    let revision = w.revision(first);
    let chunk = json!({"revision":revision,"request_id":request,"index":0,
        "operations":w.resize(json!(w.plate.step), 7.)});
    let staged = w.on(first, "stage_chunk", chunk).unwrap();
    let job = staged["result"]["job"].clone();
    let there = w.revision(second);
    let elsewhere = Err(Error::Outdated(
        "This job is from your branch \"Assistant A\". Name that branch in the call.".into(),
    ));
    for name in ["job_status", "job_result", "cancel_job"] {
        // Also without a branch, since the second is current.
        assert_eq!(w.call(name, json!({"job":job})), elsewhere);
        assert_eq!(w.on(second, name, json!({"job":job})), elsewhere);
        // One nobody issued names no branch.
        let unknown = json!({"job":Uuid::new_v4()});
        assert_eq!(w.on(second, name, unknown), Err(Error::Stale));
    }
    for (revision, refusal) in [(&revision, &Err(Error::Stale)), (&there, &elsewhere)] {
        let args = json!({"revision":revision,"request_id":request,"job":job,"chunks":1});
        assert_eq!(&w.on(second, "finalize_batch", args), refusal);
    }
    // Another assistant learns nothing of it.
    let other = w.f.admit(&mut w.auth, "B", Role::Own);
    let refused =
        w.f.invoke(&mut w.auth, other, "job_status", json!({"job":job}));
    assert_eq!(refused, Err(Error::Stale));
    let args = json!({"grant":staged["grant"],"branch":first,"revision":revision,
        "request_id":request,"job":job,"chunks":1});
    let call = Call::parse("finalize_batch", args).unwrap();
    let work = w.f.work(&mut w.auth, w.channel, call);
    // A write on the current branch lands while the job of the other runs.
    w.set_width(second, 44);
    let done = work.run(|p, t| design::execute(p, t, &cache(), LengthUnit::default()));
    let result = w.f.finish(&mut w.auth, w.channel, done);
    assert_eq!(result.as_ref().unwrap()["branch"], json!(first));
    let id = serde_json::from_value(job.clone()).unwrap();
    w.auth.complete(w.channel, id, result);
    assert!((w.depth(first) - 7.).abs() < 1e-9);
    assert!((w.depth(second) - 5.).abs() < 1e-9);
    assert_eq!(w.width(first), "20 mm");
    assert!(w.on(first, "job_result", json!({"job":job})).is_ok());
    assert_eq!(w.on(second, "job_result", json!({"job":job})), elsewhere);
}

#[test]
fn a_retry_never_moves_to_the_branch_it_switched_to() {
    let mut w = Ideas::new();
    let first = w.first;
    let page = w.revision(first);
    let request = Uuid::new_v4();
    let args = json!({"operations":w.resize(json!(w.plate.step), 7.),
        "revision":page,"request_id":request});
    // Sent without a branch, from the only one there was.
    let receipt = w.call("batch", args.clone()).unwrap();
    let second = w.create("round base", None);
    let len = w.f.project.log_len();
    assert_eq!(w.call("batch", args.clone()), Err(Error::Stale));
    let mut forced = args.clone();
    forced["revision"] = w.revision(second);
    let lookup = json!({"document":w.plate.document,"lookup":request});
    let there = w.on(second, "snapshot", lookup.clone()).unwrap();
    assert_eq!(there["result"]["committed"], false);
    // With the branch it was meant for the window still has the receipt.
    assert_eq!(w.on(first, "batch", args).unwrap(), receipt);
    let here = w.on(first, "snapshot", lookup).unwrap();
    assert_eq!(here["result"]["committed"], true);
    assert_eq!(w.f.project.log_len(), len);
    assert!((w.depth(second) - 5.).abs() < 1e-9);
    // A request ID belongs to one branch, so this is a new edit of the second.
    w.on(second, "batch", forced).unwrap();
    assert!((w.depth(second) - 7.).abs() < 1e-9);
    assert_eq!(w.f.project.log_len(), len + 2);
}

#[test]
fn calls_in_flight_land_on_the_branch_they_started_on() {
    let mut w = Ideas::new();
    let first = w.first;
    let mut args = w.width_call(first, 31);
    args.as_object_mut().unwrap().remove("branch");
    let call = Call::parse("change_parameter", args).unwrap();
    let early = w.f.work(&mut w.auth, w.channel, call);
    let second = w.create("round base", None);
    let mut args = w.width_call(second, 42);
    args.as_object_mut().unwrap().remove("branch");
    let call = Call::parse("change_parameter", args).unwrap();
    let late = w.f.work(&mut w.auth, w.channel, call);
    let reply = w.f.finish(&mut w.auth, w.channel, late.run(change));
    assert_eq!(reply.unwrap()["branch"], json!(second));
    let call = json!({"grant":w.auth.get(w.channel).unwrap().id,"branch":first});
    let read = w.f.work(
        &mut w.auth,
        w.channel,
        Call::parse("documents", call).unwrap(),
    );
    let reply =
        w.f.finish(&mut w.auth, w.channel, read.run(super::read))
            .unwrap();
    assert_eq!(reply["branch"], json!(first));
    assert_eq!(reply["result"]["branch"], json!(first));
    let reply = w.f.finish(&mut w.auth, w.channel, early.run(change));
    assert_eq!(reply.unwrap()["branch"], json!(first));
    assert_eq!(w.width(first), "31 mm");
    assert_eq!(w.width(second), "42 mm");
    assert_eq!(w.shown(), "20 mm");
}

#[test]
fn a_worker_cannot_write_to_a_sibling_branch() {
    let (mut w, second) = Ideas::two();
    let first = BranchId::from_uuid(w.first);
    let len = w.f.project.log_len();
    for unlock in [false, true] {
        let args = w.width_call(second, 40);
        let call = Call::parse("change_parameter", args).unwrap();
        let work = w.f.work(&mut w.auth, w.channel, call);
        let done = work.run(move |p, tool| {
            p.switch_branch(first);
            if unlock {
                p.set_access(Access::Edit);
                p.switch_branch(first);
                return change(p, tool);
            }
            assert!(p.write_refusal().is_some());
            Ok(json!({"new":40}))
        });
        assert!(w.f.finish(&mut w.auth, w.channel, done).is_err());
    }
    assert_eq!(w.f.project.log_len(), len);
}

#[test]
fn comments_answer_only_threads_of_their_branch() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let document = json!(w.f.document);
    let mut args = json!({"document":document,"text":"Is the base stiff?",
        "revision":w.revision(first),"request_id":Uuid::new_v4()});
    let started = w.on(first, "start_thread", args.clone()).unwrap();
    args["thread"] = started["result"]["thread"].clone();
    args["text"] = json!("Yes.");
    args["request_id"] = json!(Uuid::new_v4());
    args["revision"] = w.revision(second);
    let len = w.f.project.log_len();
    assert!(w.on(second, "reply", args.clone()).is_err());
    assert_eq!(w.f.project.log_len(), len);
    let read = json!({"document":document,"section":"comments"});
    let there = w.on(second, "inspect", read).unwrap();
    assert_eq!(there["result"]["items"], json!([]));
    args["revision"] = w.revision(first);
    w.on(first, "reply", args).unwrap();
}

#[test]
fn deleting_one_branch_ends_only_that_branch() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let kept = w.revision(first);
    let call = Call::parse("change_parameter", w.width_call(second, 40)).unwrap();
    let work = w.f.work(&mut w.auth, w.channel, call);
    w.owner_deletes(second);
    let done = work.run(change);
    assert_eq!(w.f.finish(&mut w.auth, w.channel, done), Err(Error::Denied));
    // The current one is gone. Nothing falls back to the other idea unnoticed.
    assert_eq!(w.auth.status(w.channel).unwrap()["branch"], Value::Null);
    is_design(w.call("documents", json!({})), "deleted");
    assert_eq!(w.on(second, "documents", json!({})), Err(Error::Denied));
    assert_eq!(w.start(w.channel, "x", Some(second)), Err(Error::Denied));
    let rows = w.call("branches", json!({})).unwrap();
    assert_eq!(rows["branch"], json!(first));
    assert_eq!(rows["result"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(rows["result"]["items"][0]["current"], false);
    w.on(first, "switch_branch", json!({})).unwrap();
    assert_eq!(w.call("documents", json!({})).unwrap()["revision"], kept);
    w.set_width(first, 33);

    // Deleted without a window update between, the call itself finds out.
    let third = w.create("third", Some(first));
    w.f.project
        .delete_branch(BranchId::from_uuid(third), &w.f.reg)
        .unwrap();
    assert_eq!(w.on(third, "documents", json!({})), Err(Error::Denied));
    is_design(w.call("documents", json!({})), "deleted");
    w.owner_deletes(first);
    assert!(w.auth.get(w.channel).is_none());
}

#[test]
fn the_owners_rename_merge_undo_and_edits_reach_only_the_branch_they_change() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    w.set_width(first, 31);
    let (one, two) = (w.revision(first), w.revision(second));
    w.f.project
        .rename_branch(BranchId::from_uuid(first), "Square", &w.f.reg)
        .unwrap();
    assert_ne!(w.revision(first), one);
    assert_eq!(w.revision(second), two);
    let one = w.revision(first);
    let shown = w.on(first, "switch_branch", json!({})).unwrap();
    assert_eq!(shown["branch_name"], "Square");

    let heads = w.f.project.heads();
    w.f.project
        .merge_branch_at(BranchId::from_uuid(first), BranchId::main(), heads)
        .unwrap();
    assert_eq!(w.shown(), "31 mm");
    assert_eq!(
        (w.revision(first), w.revision(second)),
        (one.clone(), two.clone())
    );

    // The owner edits the second branch, then takes it back and forth.
    let call = Call::parse("change_parameter", w.width_call(second, 40)).unwrap();
    let work = w.f.work(&mut w.auth, w.channel, call);
    w.owner_sets_width(BranchId::from_uuid(second), 50);
    let done = work.run(change);
    assert_eq!(w.f.finish(&mut w.auth, w.channel, done), Err(Error::Stale));
    let mut before = w.revision(second);
    let scope = w.f.data;
    for redo in [false, true] {
        w.owner(BranchId::from_uuid(second), |f| {
            if redo {
                f.project.redo_in(scope);
            } else {
                f.project.undo_in(scope);
            }
        });
        let now = w.revision(second);
        assert_ne!(now, before);
        before = now;
        assert_eq!(w.width(second), if redo { "50 mm" } else { "20 mm" });
        assert_eq!(w.revision(first), one);
    }

    // Reopening the project ends the approval with all its branches.
    let bytes = w.f.project.to_bytes(&w.f.reg).unwrap();
    w.f.project = Project::from_bytes(&bytes, &w.f.reg).unwrap();
    w.f.cache = cache();
    assert_eq!(w.on(first, "documents", json!({})), Err(Error::Denied));
    assert!(w.auth.get(w.channel).is_none());
}

#[test]
fn revert_takes_back_a_batch_only_on_its_branch() {
    use authority::revert;
    let mut w = Ideas::new();
    let first = w.first;
    let key = w.batch(first, 7.);
    // The second starts with the batch in it.
    let second = w.create("taller", Some(first));
    assert!((w.depth(second) - 7.).abs() < 1e-9);
    let revision = w.revision(second);
    let propose = |w: &Ideas, on: Uuid| {
        let mut copy = w.f.project.fork_replica(project::UserId::new());
        copy.switch_branch(BranchId::from_uuid(on));
        revert::proposal(copy, key, &cache())
    };
    assert!(propose(&w, second).is_err());
    let entries = propose(&w, first).unwrap();
    let deferred = w.f.project.defers_arrivals();
    w.f.project.defer_arrivals(false);
    assert_eq!(
        w.f.project.receive(&entries, &w.f.reg).exposed,
        entries.len()
    );
    w.f.project.defer_arrivals(deferred);
    assert!((w.depth(first) - 5.).abs() < 1e-9);
    assert!((w.depth(second) - 7.).abs() < 1e-9);
    assert_eq!(w.revision(second), revision);
    w.batch(second, 9.);
    assert!((w.depth(second) - 9.).abs() < 1e-9);
}

#[test]
fn a_comparison_lists_what_only_one_side_has() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    w.set_width(first, 31);
    let third = w.create("third", Some(first));
    w.set_width(third, 33);
    w.batch(second, 7.);
    w.owner_sets_width(BranchId::main(), 60);
    let counts = |w: &mut Ideas, on: Uuid, args: Value| {
        let reply = w.on(on, "compare_branches", args).unwrap();
        let result = &reply["result"];
        let side = |name: &str| {
            let rows = result[name]["changes"].as_array().unwrap();
            assert_eq!(result[name]["count"], rows.len());
            rows.clone()
        };
        (
            result["with"].clone(),
            side("only_here"),
            side("only_there"),
        )
    };
    let (with, here, there) = counts(&mut w, first, json!({"with":second}));
    assert_eq!(with, json!(second));
    assert_eq!((here.len(), there.len()), (1, 1));
    assert_eq!(here[0]["documents"], json!([w.f.document]));
    assert_eq!(there[0]["documents"], json!([w.plate.document]));
    assert!(!here[0]["label"].as_str().unwrap().is_empty());
    let (_, here, there) = counts(&mut w, third, json!({"with":first}));
    assert_eq!((here.len(), there.len()), (1, 0));
    // Against the design as it was shared, without the owner's edit since.
    let (with, here, there) = counts(&mut w, third, json!({}));
    assert_eq!(with, "shared");
    assert_eq!((here.len(), there.len()), (2, 0));
    let (_, here, there) = counts(&mut w, third, json!({"with":third}));
    assert_eq!((here.len(), there.len()), (0, 0));

    // Either side changing while it runs discards the comparison.
    for changed in [first, second] {
        let args = json!({"grant":w.auth.get(w.channel).unwrap().id,"branch":first,"with":second});
        let call = Call::parse("compare_branches", args).unwrap();
        let work = w.f.work(&mut w.auth, w.channel, call);
        w.set_width(changed, 70);
        let done = work.run(|_, _| unreachable!());
        assert_eq!(w.f.finish(&mut w.auth, w.channel, done), Err(Error::Stale));
    }
}

#[test]
fn one_connection_never_takes_the_workers_of_another() {
    use std::sync::mpsc::{channel, Sender};
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let other = w.f.admit(&mut w.auth, "B", Role::View);
    let mut release: Vec<Sender<()>> = Vec::new();
    // Each branch runs a job and cancels it. The kernel goes on with both.
    for branch in [first, second] {
        let (revision, request) = (w.revision(branch), Uuid::new_v4());
        let chunk = json!({"revision":revision,"request_id":request,"index":0,
            "operations":w.resize(json!(w.plate.step), 7.)});
        let job = w.on(branch, "stage_chunk", chunk).unwrap()["result"]["job"].clone();
        let args = json!({"grant":w.auth.get(w.channel).unwrap().id,"branch":branch,
            "revision":revision,"request_id":request,"job":job,"chunks":1});
        let call = Call::parse("finalize_batch", args).unwrap();
        let work = w.f.work(&mut w.auth, w.channel, call);
        let (send, wait) = channel::<()>();
        release.push(send);
        // Dropping the receiver is all that Stop and a cancelled job do.
        let _ = work
            .spawn(cache(), LengthUnit::default(), move |_, _, _, _| {
                let _ = wait.recv();
                Err(Error::Cancelled)
            })
            .unwrap();
        w.on(branch, "cancel_job", json!({"job":job})).unwrap();
    }
    for branch in [first, second] {
        let args = json!({"grant":w.auth.get(w.channel).unwrap().id,"branch":branch});
        let call = Call::parse("documents", args).unwrap();
        let refused = w.f.dispatch(&mut w.auth, w.channel, call);
        assert!(matches!(refused, Err(Error::Busy)));
    }
    // What needs no worker still answers, and so does the other connection.
    w.on(first, "switch_branch", json!({})).unwrap();
    assert_eq!(
        w.f.read(&mut w.auth, other)["result"]["branch"],
        json!(Uuid::nil())
    );
    drop(release);
    workspace_kit::background::finish();
    w.on(first, "documents", json!({})).unwrap();
}

/// The rows of `render` for the images of the plate on `branch`.
fn photos(w: &mut Ideas, branch: Uuid) -> Vec<Value> {
    let args = json!({"document":w.plate.document,"view":"top"});
    let reply = w.on(branch, "render", args).unwrap();
    let rows = reply["result"].get("images");
    rows.map_or_default(|rows| rows.as_array().unwrap().clone())
}

#[test]
fn an_image_and_its_place_stay_on_their_branch() {
    use modeling_module::persistent_user_data::UserChange;
    let mut w = Ideas::new();
    let (first, data) = (w.first, w.plate.data);
    let mut step = Uuid::nil();
    w.owner(BranchId::from_uuid(first), |f| {
        let mut cb = ChangeBuilder::from(&f.project);
        let file = cb.add_attachment(photo());
        step = reference_image(&mut cb, data, file);
        f.project.apply_changes(cb, &f.reg).unwrap();
    });
    let without = w.create("round base", None);
    let with = w.create("tall", Some(first));
    let before = photos(&mut w, first);
    assert_eq!((before.len(), &before[0]["step"]), (1, &json!(step)));
    assert_eq!(photos(&mut w, with), before);
    assert!(photos(&mut w, without).is_empty());
    let onto = json!({"document":w.plate.document,"view":{"image":step}});
    is_design(w.on(without, "render", onto), "no reference image");

    let moved = json!([{"op":"part_edit","document":w.plate.document,
        "edit":{"action":"edit_reference_image","step":step,"x_mm":4}}]);
    let place = |w: &mut Ideas, on: Uuid| {
        let args =
            json!({"operations":moved,"revision":w.revision(on),"request_id":Uuid::new_v4()});
        w.on(on, "batch", args)
    };
    let len = w.f.project.log_len();
    assert!(place(&mut w, without).is_err());
    assert_eq!(w.f.project.log_len(), len);
    place(&mut w, with).unwrap();
    assert_ne!(photos(&mut w, with)[0]["image_px"], before[0]["image_px"]);
    assert_eq!(photos(&mut w, first), before);
    assert!(photos(&mut w, without).is_empty());

    // The eye is looked up on the branch of the call, whichever one the person has open.
    w.owner(BranchId::from_uuid(with), |f| {
        let view = f.project.create_view(&f.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        part.apply_persistent_user(UserChange::SetStepVisibility(step, Some(false)), &mut cb);
        f.project.apply_user_state(cb, &f.reg).unwrap();
    });
    for branch in [first, with] {
        let mut copy = w.f.project.fork_replica(w.f.project.user());
        copy.switch_branch(BranchId::from_uuid(branch));
        let view = copy.create_view(&w.f.reg).unwrap();
        let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
        let hidden = part.persistent_user.step_visibility.get(&step) == Some(&false);
        let row = &photos(&mut w, branch)[0];
        assert_eq!(row.get("hidden_by_person").is_some(), hidden);
        assert!(hidden || branch == first, "the person hid it there");
    }
}
