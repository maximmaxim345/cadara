//! What came with comments, revisions and materials, for an assistant with several branches.
use super::*;
use annotations::{write_change, AnnotationsChange, Comment, Pin};

impl Ideas {
    /// A person's comment on the whole part, on the branch they have open.
    fn asks(&mut self, at: u64, text: &str) -> Uuid {
        let thread = Uuid::new_v4();
        let change = AnnotationsChange::AddThread {
            thread,
            pin: Pin {
                data: self.f.data,
                on: annotations::Target::Whole,
            },
            comment: Comment::new(self.f.project.user(), at, text.into()),
        };
        let f = &mut self.f;
        write_change(&mut f.project, &f.reg, f.document, change).unwrap();
        thread
    }

    fn asks_on(&mut self, branch: Uuid, text: &str) -> Uuid {
        let open = self.f.project.current_branch();
        self.f.project.switch_branch(BranchId::from_uuid(branch));
        let thread = self.asks(1, text);
        self.f.project.switch_branch(open);
        thread
    }

    fn status(&mut self) -> Value {
        let f = &self.f;
        let checked = self.auth.check(self.channel, &f.project, &f.cache, &f.reg);
        checked.unwrap();
        self.auth.status(self.channel).unwrap()
    }

    fn reads_comments(&mut self, branch: Uuid) -> Value {
        let page = json!({"document":self.f.document,"section":"comments"});
        self.on(branch, "inspect", page).unwrap()
    }

    fn edits(&mut self, branch: Uuid, edit: &Value, replies: &Value) -> Result<Value, Error> {
        let revision = self.revision(branch);
        let operations = json!([{"op":"part_edit","document":self.f.document,"edit":edit}]);
        let args = json!({"operations":operations,"replies":replies,"revision":revision,
            "request_id":Uuid::new_v4()});
        self.on(branch, "batch", args)
    }

    fn widen(&self, to: &str) -> Value {
        json!({"action":"edit_parameter","parameter":self.f.parameter,"expression":to})
    }

    fn log_len(&self) -> usize {
        self.f.project.log_len()
    }
}

#[test]
fn each_answer_to_a_thread_names_the_branch_of_its_idea() {
    let mut w = Ideas::new();
    let thread = w.asks(1, "Make it wider.");
    let channel = w.f.admit(&mut w.auth, "B", Role::Own);
    w.channel = channel;
    w.first = w.auth.get(channel).unwrap().target.branch.uuid();
    let round = w.start(channel, "round", None).unwrap()["branch"].clone();
    let round: Uuid = serde_json::from_value(round).unwrap();
    let mut answered = Vec::new();
    for (branch, text) in [(w.first, "30 mm now."), (round, "40 mm now.")] {
        let reply = json!([{"document":w.f.document,"thread":thread,"text":text}]);
        let edit = w.widen(text.strip_suffix(" now.").unwrap());
        w.edits(branch, &edit, &reply).unwrap();
        answered.push((BranchId::from_uuid(branch), text.to_owned()));
    }
    // A third idea goes on from the round one and holds its answer, which stays that of the round.
    let tall = w.start(channel, "round, tall", Some(round)).unwrap()["branch"].clone();
    let tall: Uuid = serde_json::from_value(tall).unwrap();
    let reply = json!([{"document":w.f.document,"thread":thread,"text":"50 mm now."}]);
    let edit = w.widen("50 mm");
    w.edits(tall, &edit, &reply).unwrap();
    answered.push((BranchId::from_uuid(tall), "50 mm now.".into()));

    // The person looks at Main.
    let view = w.f.project.create_view(&w.f.reg).unwrap();
    let elsewhere = annotations::answers_elsewhere(&w.f.project, &w.f.reg, &view, w.f.data);
    let found: Vec<_> = elsewhere[&thread]
        .iter()
        .map(|answer| (answer.branch, answer.comment.text.clone()))
        .collect();
    assert_eq!(found, answered);
}

#[test]
fn comments_are_read_once_for_all_branches_and_told_for_each() {
    let mut w = Ideas::new();
    w.asks(1, "Make it wider.");
    let channel = w.f.admit(&mut w.auth, "B", Role::Own);
    w.channel = channel;
    let first = w.auth.get(channel).unwrap().target.branch.uuid();
    let one = json!({"threads":1,"documents":[w.f.document]});
    assert_eq!(w.status()["unread_comments"], one);
    w.reads_comments(first);
    let second = w.start(channel, "round", None).unwrap()["branch"].clone();
    let second: Uuid = serde_json::from_value(second).unwrap();
    // It read the same words before it made the second.
    let status = w.status();
    assert!(status.get("unread_comments").is_none(), "{status}");
    assert!(status.get("unread_on_other_branches").is_none(), "{status}");

    // A person writes on the branch it does not work on.
    w.asks_on(first, "Not this wide.");
    let status = w.status();
    assert_eq!(status["branch"], json!(second));
    assert!(status.get("unread_comments").is_none(), "{status}");
    let mut there = one.clone();
    there["branch"] = json!(first);
    assert_eq!(status["unread_on_other_branches"], json!([there]));
    assert!(!status.to_string().contains("this wide"));
    // The answer to a write tells of its own branch.
    let edit = w.widen("30 mm");
    let answer = w.edits(second, &edit, &json!([])).unwrap();
    assert!(answer.get("unread_comments").is_none(), "{answer}");
    let answer = w.edits(first, &edit, &json!([])).unwrap();
    assert_eq!(answer["unread_comments"], one);
    w.reads_comments(first);
    let status = w.status();
    assert!(status.get("unread_on_other_branches").is_none(), "{status}");

    // Without a current branch, the others still tell.
    w.asks_on(first, "Thinner?");
    w.owner_deletes(second);
    let status = w.status();
    assert_eq!(status["branch"], Value::Null);
    assert!(status.get("unread_comments").is_none(), "{status}");
    assert_eq!(status["unread_on_other_branches"], json!([there]));
}

#[test]
fn every_branch_counts_the_comments_on_the_shared_design_since_the_approval() {
    let mut w = Ideas::new();
    let first = w.first;
    let main = BranchId::main();
    let count = |w: &mut Ideas, branch: Uuid| {
        w.on(branch, "switch_branch", json!({})).unwrap();
        w.status()["comments_on_start_branch"].clone()
    };
    assert!(count(&mut w, first).is_null());
    w.asks(project::now_wall_clock(), "And taller.");
    std::thread::sleep(std::time::Duration::from_millis(5));
    // Made after that comment, from the design as it was shared, which lacks it.
    let round = w.create("round", None);
    assert_eq!(count(&mut w, round), 1);
    // One that goes on from an own branch tells of the shared design too, not of that branch.
    let tall = w.create("round, tall", Some(round));
    w.asks_on(round, "Nice.");
    for branch in [first, round, tall] {
        assert_eq!(count(&mut w, branch), 1);
    }
    let edit = w.widen("30 mm");
    let answer = w.edits(first, &edit, &json!([])).unwrap();
    assert_eq!(answer["comments_on_start_branch"], 1);

    // A merge brings the comment to one of them, and what starts there has it.
    w.f.project.merge_branch(main, BranchId::from_uuid(round));
    assert!(count(&mut w, round).is_null());
    assert_eq!(count(&mut w, tall), 1);
    let taller = w.create("round, taller", Some(round));
    assert!(count(&mut w, taller).is_null());

    // Without a current branch, the first one left tells.
    w.owner_deletes(taller);
    let status = w.status();
    assert_eq!(status["branch"], Value::Null);
    assert_eq!(status["comments_on_start_branch"], 1);
    w.owner_deletes(first);
    let status = w.status();
    assert!(status["comments_on_start_branch"].is_null(), "{status}");
}

/// The window checks all branches on its own thread, so what is alike for them is looked up once.
#[test]
fn a_check_goes_over_the_log_once_for_each_branch_and_once_for_all() {
    let mut w = Ideas::new();
    for name in ["round", "tall", "flat"] {
        w.create(name, None);
    }
    w.status();
    let replays = |w: &mut Ideas| {
        let before = w.f.project.whole_replays();
        w.status();
        w.f.project.whole_replays() - before
    };
    w.asks(project::now_wall_clock() + 1000, "And taller.");
    let asked = replays(&mut w);
    assert!(asked <= 5, "{asked} for four branches");
    assert_eq!(replays(&mut w), 0);
}

#[test]
fn the_revision_of_a_write_goes_on_only_on_its_branch() {
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let edit = w.widen("30 mm");
    let one = w.edits(first, &edit, &json!([])).unwrap();
    let two = w.edits(second, &edit, &json!([])).unwrap();
    assert_ne!(one["revision"], two["revision"]);
    let on = |w: &mut Ideas, branch: Option<Uuid>, revision: &Value, to: &str| {
        let operations = json!([{"op":"part_edit","document":w.f.document,"edit":w.widen(to)}]);
        let mut args = json!({"grant":w.auth.get(w.channel).unwrap().id,"operations":operations,
            "revision":revision,"request_id":Uuid::new_v4()});
        if let Some(branch) = branch {
            args["branch"] = json!(branch);
        }
        let call = Call::parse("batch", args).unwrap();
        w.f.commit(&mut w.auth, w.channel, call)
    };
    // The revision of the other branch, with and without naming the call's.
    let len = w.log_len();
    for branch in [Some(second), None] {
        let refused = on(&mut w, branch, &one["revision"], "31 mm").unwrap_err();
        assert_eq!(refused.code(), "stale");
        assert_eq!(
            refused.to_string(),
            "This revision is from your branch \"Assistant A\". Name that branch in the call, or \
             read the branch you want to edit and use its revision."
        );
    }
    assert_eq!(w.log_len(), len);
    // Both chains go on without a read, one after the other.
    let one = on(&mut w, Some(first), &one["revision"], "31 mm").unwrap();
    on(&mut w, Some(second), &two["revision"], "41 mm").unwrap();
    on(&mut w, Some(first), &one["revision"], "32 mm").unwrap();
    assert_eq!(
        (w.width(first), w.width(second)),
        ("32 mm".into(), "41 mm".into())
    );

    // Someone else's edit is named with the branch it was on, and expires only that one.
    let (one, two) = (w.revision(first), w.revision(second));
    w.owner_sets_width(BranchId::from_uuid(first), 50);
    on(&mut w, Some(second), &two, "42 mm").unwrap();
    let refused = on(&mut w, Some(first), &one, "33 mm").unwrap_err();
    let words = "The user of the app made the change";
    assert!(refused.to_string().starts_with(words), "{refused}");
}

#[test]
fn materials_go_to_the_branch_of_the_call_alone() {
    use materials::{library, library_id};
    let (mut w, second) = Ideas::two();
    let first = w.first;
    let id = library_id(&w.f.project);
    let names = |w: &Ideas, branch: BranchId| -> Vec<String> {
        let view = w.f.project.create_view_at(&w.f.reg, branch, u64::MAX);
        let view = view.unwrap();
        let held = library(&view, id).cloned().unwrap_or_default();
        held.listed().map(|m| m.name.clone()).collect()
    };
    let add = |name: &str| json!({"action":"add_material","name":name});
    // The second is current, the call names the first.
    w.edits(first, &add("Oak veneer"), &json!([])).unwrap();
    w.edits(second, &add("Smoked glass"), &json!([])).unwrap();
    assert_eq!(names(&w, BranchId::from_uuid(first)), ["Oak veneer"]);
    assert_eq!(names(&w, BranchId::from_uuid(second)), ["Smoked glass"]);
    assert!(names(&w, BranchId::main()).is_empty());

    // The working copy takes a material on its branch and on no other one of the same grant. A
    // tool that has nothing to do with materials brings none along.
    let revision = w.revision(second);
    let args = json!({"grant":w.auth.get(w.channel).unwrap().id,"branch":second,
        "document":w.f.document,"parameter":w.f.parameter,"unit":"mm","value":40,
        "revision":revision,"request_id":Uuid::new_v4()});
    let len = w.log_len();
    for (on, takes) in [
        (BranchId::from_uuid(first), false),
        (BranchId::main(), false),
        (BranchId::from_uuid(second), true),
    ] {
        let call = Call::parse("change_parameter", args.clone()).unwrap();
        let work = w.f.work(&mut w.auth, w.channel, call);
        let done = work.run(move |project, _| {
            let reg = modules::registry();
            project.switch_branch(on);
            let view = project.create_view(&reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let oak = materials::built_in_named("Oak").unwrap().id;
            assert!(materials::plan_use(&view, library_id(project), oak, &mut cb).unwrap());
            assert_eq!(project.apply_changes(cb, &reg).is_ok(), takes);
            Ok(json!({"new":40}))
        });
        assert!(w.f.finish(&mut w.auth, w.channel, done).is_err());
    }
    assert_eq!(w.log_len(), len);
}

#[test]
fn a_branch_whose_grant_fails_never_reaches_the_project() {
    let mut w = Ideas::new();
    let main = w.f.project.current_branch();
    let view = w.f.project.create_view(&w.f.reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Frame".try_into().unwrap();
    let _ = view.create_document::<assembly_module::AssemblyModule>(&mut cb, path);
    w.f.project.apply_changes(cb, &w.f.reg).unwrap();
    let channel = w.f.admit(&mut w.auth, "B", Role::Own);
    // The person takes it back, so only the design as it was shared needs the assembly module.
    w.f.project.undo();
    w.f.reg = ModuleRegistry::new();
    w.f.reg.register::<ModelingModule>();
    assert!(w.f.project.create_view(&w.f.reg).is_ok());

    let len = w.f.project.log_len();
    let first = w.auth.get(channel).unwrap().target.branch;
    assert_eq!(w.start(channel, "round", None), Err(Error::Failed));
    assert_eq!(w.f.project.log_len(), len);
    let names = w.f.project.branches(&w.f.reg).unwrap();
    assert!(!names.iter().any(|branch| branch.name.contains("round")));
    assert_eq!(w.auth.approval(channel).unwrap().branches.len(), 1);
    assert_eq!(w.auth.get(channel).unwrap().target.branch, first);
    assert_eq!(w.f.project.current_branch(), main);
}

/// A part modeled in an Assembly belongs to a branch like a Part document: what one idea makes of
/// it, reads of it and picks on it says nothing on another.
#[test]
fn a_part_modeled_in_an_assembly_is_another_one_on_each_branch() {
    use assembly_module::{assembly::AssemblyTransaction, assembly::InlinePart, AssemblyModule};
    let mut w = Ideas::new();
    let view = w.f.project.create_view(&w.f.reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Lamp".try_into().unwrap();
    let mut lamp = view.create_document::<AssemblyModule>(&mut cb, path);
    let assembly = lamp.id;
    let inside = lamp.create_data::<ModelingModule>().id;
    let part = InlinePart {
        data: inside,
        name: "Foot".into(),
    };
    lamp.primary_data::<AssemblyModule>()
        .apply_persistent(AssemblyTransaction::AddInlinePart(part));
    w.f.project.apply_changes(cb, &w.f.reg).unwrap();
    w.channel = w.f.admit(&mut w.auth, "B", Role::Own);
    let first = w.auth.get(w.channel).unwrap().target.branch.uuid();
    let second = w.start(w.channel, "tall foot", None).unwrap()["branch"].clone();
    let second: Uuid = serde_json::from_value(second).unwrap();

    let op = |op: &str, name: &str, edit: Value| json!({"op":op,"document":assembly,"inline_part":inside,"as":name,"edit":edit});
    let run = |w: &mut Ideas, branch, operations: Value| {
        let revision = w.revision(branch);
        let args = json!({"operations":operations,"revision":revision,"request_id":Uuid::new_v4()});
        w.on(branch, "batch", args)
    };
    let read = |w: &mut Ideas, branch, tool: &str, args: Value| {
        let mut args = args;
        args["document"] = json!(assembly);
        args["inline_part"] = json!(inside);
        w.on(branch, tool, args)
    };
    let mut made = Vec::new();
    // The second is current, each call names its branch.
    for (branch, depth) in [(first, 4), (second, 9)] {
        let pin = json!([
            op(
                "sketch_edit",
                "outline",
                json!({"action":"create","name":"Outline","plane":"xy"})
            ),
            op(
                "sketch_edit",
                "round",
                json!({"action":"round_profile","sketch":{"ref":"outline"},
                "x_mm":0,"y_mm":0,"radius_mm":3})
            ),
            op(
                "part_edit",
                "pin",
                json!({"action":"extrude","name":"Pin",
                "sketch":{"ref":"outline"},"mode":"new_body","depth_mm":depth})
            ),
        ]);
        let answer = run(&mut w, branch, pin).unwrap();
        assert_eq!(answer["branch"], json!(branch));
        made.push(answer["result"]["aliases"].clone());
    }
    assert_ne!(made[0]["pin"]["id"], made[1]["pin"]["id"]);

    // Each read shows the foot of its branch, and Main has none.
    let mut edges = Vec::new();
    for (branch, depth, aliases) in [(first, 4.0, &made[0]), (second, 9.0, &made[1])] {
        let steps = read(&mut w, branch, "inspect", json!({"section":"steps"})).unwrap();
        let steps = steps["result"].to_string();
        assert!(
            steps.contains(aliases["pin"]["id"].as_str().unwrap()),
            "{steps}"
        );
        let sketch = json!({"sketch":aliases["outline"]["id"]});
        read(&mut w, branch, "sketch", sketch).unwrap();
        let bodies = read(&mut w, branch, "geometry", json!({"query":"bodies"})).unwrap();
        let body = json!({"query":"properties","snapshot":bodies["snapshot"],
            "first":bodies["result"]["items"][0]["selection"]});
        let body = read(&mut w, branch, "geometry", body).unwrap();
        let volume = body["result"]["volume_mm3"].as_f64().unwrap();
        let expected = 9.0 * std::f64::consts::PI * depth;
        assert!((volume - expected).abs() < 1e-3, "{body}");
        let page = read(&mut w, branch, "geometry", json!({"query":"edges"})).unwrap();
        edges.push(page["result"]["items"][0]["selection"].clone());
    }
    let other = json!({"sketch":made[0]["outline"]["id"]});
    assert!(read(&mut w, second, "sketch", other).is_err());
    let view = w.f.project.create_view(&w.f.reg).unwrap();
    let on_main = view.open_data_by_id::<ModelingModule>(inside).unwrap();
    assert!(on_main.persistent.steps().is_empty());

    // An edge picked on one branch rounds nothing on another.
    let fillet = |edge: &Value| {
        json!([op(
            "part_edit",
            "rim",
            json!({"action":"fillet","name":"Rim",
        "radius_mm":0.5,"edges":[edge]})
        )])
    };
    let len = w.log_len();
    let refused = run(&mut w, second, fillet(&edges[0])).unwrap_err();
    assert_eq!(refused.code(), "stale");
    assert_eq!(w.log_len(), len);
    run(&mut w, second, fillet(&edges[1])).unwrap();
    let steps = |w: &Ideas, branch| {
        let view =
            w.f.project
                .create_view_at(&w.f.reg, BranchId::from_uuid(branch), u64::MAX);
        let view = view.unwrap();
        let part = view.open_data_by_id::<ModelingModule>(inside).unwrap();
        part.persistent.steps().len()
    };
    assert_eq!((steps(&w, first), steps(&w, second)), (2, 3));
}
