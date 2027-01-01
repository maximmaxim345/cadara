//! Answers saved with the work they belong to, and what others wrote since the last look.
use super::*;
use annotations::{write_change, AnnotationsChange, Comment, Pin};

impl Fixture {
    /// A person's comment on the whole part, on the open branch.
    fn asks(&mut self, text: &str) -> Uuid {
        let thread = Uuid::new_v4();
        let change = AnnotationsChange::AddThread {
            thread,
            pin: Pin {
                data: self.data,
                on: annotations::Target::Whole,
            },
            comment: Comment::new(self.project.user(), 1, text.into()),
        };
        write_change(&mut self.project, &self.reg, self.document, change).unwrap();
        thread
    }

    fn adds(&mut self, thread: Uuid, text: &str) {
        let comment = Comment::new(self.project.user(), 2, text.into());
        let change = AnnotationsChange::Answer { thread, comment };
        write_change(&mut self.project, &self.reg, self.document, change).unwrap();
    }

    fn texts(&self, thread: Uuid) -> Vec<String> {
        let view = self.project.create_view(&self.reg).unwrap();
        let comments = annotations::annotations(&view, self.document).unwrap();
        let thread = comments.thread(thread).unwrap();
        thread.comments.iter().map(|c| c.text.clone()).collect()
    }

    fn widen(&self, to: &str, replies: &Value) -> Value {
        json!({"operations":[{"op":"part_edit","document":self.document.uuid(),
            "edit":{"action":"edit_parameter","parameter":self.parameter,"expression":to}}],
            "replies":replies})
    }

    fn comments(&mut self, auth: &mut Authority, channel: Uuid) -> Value {
        let page = json!({"document":self.document.uuid(),"section":"comments"});
        self.invoke(auth, channel, "inspect", page).unwrap()
    }
}

#[test]
fn a_reply_is_saved_with_the_batch_that_does_the_work_or_not_at_all() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let thread = f.asks("Make it wider.");
    let done = "The width is 30 mm now, it was 20 mm.";
    let reply = json!([{"document":f.document.uuid(),"thread":thread,"text":done}]);

    // A trial writes neither.
    let mut trial = f.widen("30 mm", &reply);
    trial["preview"] = json!(true);
    f.write(&mut auth, main, "batch", trial).unwrap();
    assert_eq!(f.texts(thread), ["Make it wider."]);
    // An edit that fails leaves the comment unanswered.
    let failing = f.widen("30 mm + nothing", &reply);
    f.write(&mut auth, main, "batch", failing).unwrap_err();
    assert_eq!(f.texts(thread), ["Make it wider."]);
    // A reply that cannot be saved holds the edit back.
    let lost = json!([{"document":f.document.uuid(),"thread":Uuid::new_v4(),"text":done}]);
    let error = f.write(&mut auth, main, "batch", f.widen("30 mm", &lost));
    assert_eq!(
        error.unwrap_err().to_string(),
        "Thread missing or resolved. Inspect comments for an open thread."
    );
    assert_eq!(width(&f.project), "20 mm");

    let saved = f.write(&mut auth, main, "batch", f.widen("30 mm", &reply));
    let saved = saved.unwrap();
    assert_eq!(saved["result"]["replies"], json!([thread]));
    assert_eq!(width(&f.project), "30 mm");
    assert_eq!(f.texts(thread), ["Make it wider.", done]);

    // It is signed by the assistant, which knows it as its own.
    let rows = f.comments(&mut auth, main);
    let own = |row: usize| rows["result"]["items"][row]["by_this_assistant"].clone();
    assert_eq!((own(0), own(1)), (json!(false), json!(true)));
    let view = f.project.create_view(&f.reg).unwrap();
    let comments = annotations::annotations(&view, f.document).unwrap();
    let thread_now = comments.thread(thread).unwrap();
    assert!(!thread_now.is_resolved());
    let names = f.project.user_names();
    assert_eq!(names[&thread_now.comments[1].by], "Assistant Codex");

    // The answer carries the revision of the state with both.
    let mut next = f.widen("31 mm", &json!([]));
    next["revision"] = saved["revision"].clone();
    next["request_id"] = json!(Uuid::new_v4());
    f.invoke(&mut auth, main, "batch", next).unwrap();
    assert_eq!(width(&f.project), "31 mm");
}

#[test]
fn revert_takes_a_batch_back_and_leaves_its_reply() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let thread = f.asks("Make it wider.");
    let reply = json!([{"document":f.document.uuid(),"thread":thread,"text":"Done."}]);
    let batch = f.widen("30 mm", &reply);
    f.write(&mut auth, main, "batch", batch).unwrap();
    let batch = f
        .project
        .log()
        .iter()
        .find_map(|entry| match entry.payload() {
            project::LogPayload::NewSession { user, .. } if authority::revert::is_batch(*user) => {
                Some(entry.key().session)
            }
            _ => None,
        })
        .unwrap();
    let mut edits = f.project.log().iter().filter(|entry| {
        entry.key().session == batch && matches!(entry.payload(), project::LogPayload::Changes(_))
    });
    let key = edits.next().unwrap().key();
    assert!(edits.next().is_none());
    let trial = f.project.fork_replica(project::UserId::new());
    let entries = authority::revert::proposal(trial, key, &cache()).unwrap();
    f.project.defer_arrivals(false);
    f.project.receive(&entries, &f.reg);
    assert_eq!(width(&f.project), "20 mm");
    assert_eq!(f.texts(thread), ["Make it wider.", "Done."]);
}

#[test]
fn status_and_writes_say_how_many_open_threads_hold_something_unread() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let first = f.asks("Make it wider.");
    let second = f.asks("Is it strong enough?");
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let unread = |auth: &mut Authority, f: &Fixture| {
        auth.check(main, &f.project, &f.cache, &f.reg).unwrap();
        auth.status(main).unwrap()["unread_comments"].clone()
    };
    let document = f.document.uuid();
    let both = json!({"threads":2,"documents":[document]});
    assert_eq!(unread(&mut auth, &f), both);
    let answer = f.write(&mut auth, main, "batch", f.widen("30 mm", &json!([])));
    assert_eq!(answer.unwrap()["unread_comments"], both);

    f.comments(&mut auth, main);
    assert!(unread(&mut auth, &f).is_null());
    // Its own words are no news to it, those of a person are.
    let own = json!({"document":document,"thread":first,"text":"The width is 30 mm."});
    let answer = f.write(&mut auth, main, "reply", own).unwrap();
    assert!(answer["unread_comments"].is_null());
    f.adds(first, "Thanks. A bit more?");
    let one = json!({"threads":1,"documents":[document]});
    assert_eq!(unread(&mut auth, &f), one);
    assert!(!one.to_string().contains("bit more"));
    f.comments(&mut auth, main);
    assert!(unread(&mut auth, &f).is_null());

    // A resolved thread asks for nothing.
    f.adds(second, "Never mind.");
    assert_eq!(unread(&mut auth, &f), one);
    let view = f.project.create_view(&f.reg).unwrap();
    let comments = annotations::annotations(&view, f.document).unwrap();
    let resolve = comments.thread(second).unwrap().resolve();
    write_change(&mut f.project, &f.reg, f.document, resolve).unwrap();
    assert!(unread(&mut auth, &f).is_null());
}

#[test]
fn an_answer_on_an_own_branch_is_found_from_main_and_a_later_comment_stays_there() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let thread = f.asks("Make it wider.");
    let own = f.admit(&mut auth, "Codex", Role::Own);
    let reply = json!([{"document":f.document.uuid(),"thread":thread,"text":"Done."}]);
    f.write(&mut auth, own, "batch", f.widen("30 mm", &reply))
        .unwrap();
    assert_eq!(f.texts(thread), ["Make it wider."]);
    let view = f.project.create_view(&f.reg).unwrap();
    let branch = auth.get(own).unwrap().target.branch;
    let answers = annotations::answers_elsewhere(&f.project, &f.reg, &view, f.data);
    let [answer] = answers[&thread].as_slice() else {
        panic!("one answer, not {answers:?}");
    };
    assert_eq!(
        (answer.branch, answer.comment.text.as_str()),
        (branch, "Done.")
    );
    // What is written on Main later is no part of the branch, and the count says nothing of it.
    f.comments(&mut auth, own);
    f.asks("And taller.");
    auth.check(own, &f.project, &f.cache, &f.reg).unwrap();
    assert!(auth.status(own).unwrap()["unread_comments"].is_null());
}

#[test]
fn an_own_branch_learns_only_how_many_comments_people_add_where_it_started() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.project.current_branch();
    let thread = f.asks("Make it wider.");
    let own = f.admit(&mut auth, "Codex", Role::Own);
    let other = f.admit(&mut auth, "Studio", Role::Main);
    let count = |auth: &mut Authority, f: &Fixture, channel| {
        auth.check(channel, &f.project, &f.cache, &f.reg).unwrap();
        auth.status(channel).unwrap()["comments_on_start_branch"].clone()
    };
    let say = |f: &mut Fixture, document, thread, at, text: &str| {
        let comment = Comment::new(f.project.user(), at, text.into());
        let id = comment.id;
        let change = AnnotationsChange::Answer { thread, comment };
        write_change(&mut f.project, &f.reg, document, change).unwrap();
        id
    };
    let now = project::now_wall_clock() + 1000;
    let document = f.document;
    assert!(count(&mut auth, &f, own).is_null());

    // The comment of an assistant, one dated before the start and one on another branch.
    let reply = json!({"document":document.uuid(),"thread":thread,"text":"Done."});
    f.write(&mut auth, other, "reply", reply).unwrap();
    say(&mut f, document, thread, 1, "Written before");
    let second = project::BranchId::new();
    f.project.create_branch(second, "Second", &f.reg).unwrap();
    say(&mut f, document, thread, now, "On the second branch");
    f.project.switch_branch(main);
    assert!(count(&mut auth, &f, own).is_null());

    // A document that the own branch does not hold.
    let view = f.project.create_view(&f.reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Later".try_into().unwrap();
    let later = view.create_document::<ModelingModule>(&mut cb, path);
    let (later, data) = (later.id, later.primary);
    f.project.apply_changes(cb, &f.reg).unwrap();
    let change = AnnotationsChange::AddThread {
        thread: Uuid::new_v4(),
        pin: Pin {
            data,
            on: annotations::Target::Whole,
        },
        comment: Comment::new(f.project.user(), now, "On the later part".into()),
    };
    write_change(&mut f.project, &f.reg, later, change).unwrap();
    assert!(count(&mut auth, &f, own).is_null());

    // Two of a person count, and only the assistant on the own branch is told.
    let taller = say(&mut f, document, thread, now, "And taller.");
    say(&mut f, document, thread, now, "In oak.");
    assert_eq!(count(&mut auth, &f, own), 2);
    assert!(count(&mut auth, &f, other).is_null());
    let status = auth.status(own).unwrap();
    assert!(status["unread_comments"]["threads"] == 1, "{status}");
    let ids = [main.uuid(), second.uuid(), later.uuid()].map(|id| id.to_string());
    let texts = ["taller", "oak", "Second", "Later"].map(str::to_owned);
    for secret in ids.iter().chain(&texts) {
        assert!(!status.to_string().contains(secret), "{status}");
    }
    // It is told with the answer to a write too, and an edit there expires no revision.
    let read = f.invoke(&mut auth, own, "documents", json!({})).unwrap();
    say(&mut f, document, thread, now, "Or in ash.");
    let mut batch = f.widen("30 mm", &json!([]));
    batch["revision"] = read["revision"].clone();
    batch["request_id"] = json!(Uuid::new_v4());
    let written = f.invoke(&mut auth, own, "batch", batch).unwrap();
    assert_eq!(written["comments_on_start_branch"], 3);

    let delete = AnnotationsChange::DeleteComment {
        thread,
        comment: taller,
    };
    write_change(&mut f.project, &f.reg, document, delete).unwrap();
    assert_eq!(count(&mut auth, &f, own), 2);
    // A merge brings them to the own branch, where it reads them.
    let branch = auth.get(own).unwrap().target.branch;
    f.project.merge_branch(main, branch);
    assert!(count(&mut auth, &f, own).is_null());
    let read = f.comments(&mut auth, own).to_string();
    assert!(read.contains("In oak."), "{read}");
}

#[test]
fn comments_on_a_part_the_assistant_made_count_once_it_is_merged() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.project.current_branch();
    let own = f.admit(&mut auth, "Codex", Role::Own);
    let read = f.invoke(&mut auth, own, "documents", json!({})).unwrap();
    let create = json!({"revision":read["revision"],"request_id":Uuid::new_v4(),
        "name":"Lid","kind":"part"});
    f.invoke(&mut auth, own, "create_document", create).unwrap();
    let branch = auth.get(own).unwrap().target.branch;
    f.project.merge_branch(branch, main);

    let view = f.project.create_view(&f.reg).unwrap();
    let made = view
        .documents()
        .find(|d| d.name() == "Lid")
        .expect("it is merged");
    let (document, data) = (made.id, made.primary());
    let mut comments = Vec::new();
    for text in ["Make it thicker.", "Is it steel?"] {
        let at = project::now_wall_clock() + 1000;
        let comment = Comment::new(f.project.user(), at, text.into());
        let thread = Uuid::new_v4();
        comments.push((thread, comment.id));
        let on = annotations::Target::Whole;
        let pin = Pin { data, on };
        let change = AnnotationsChange::AddThread {
            thread,
            pin,
            comment,
        };
        write_change(&mut f.project, &f.reg, document, change).unwrap();
    }
    let count = |auth: &mut Authority, f: &Fixture| {
        auth.check(own, &f.project, &f.cache, &f.reg).unwrap();
        auth.status(own).unwrap()["comments_on_start_branch"].clone()
    };
    assert_eq!(count(&mut auth, &f), 2);

    // One that a merge brought to the own branch stays known there when it is deleted.
    f.project.merge_branch(main, branch);
    assert!(count(&mut auth, &f).is_null());
    f.project.switch_branch(branch);
    let (thread, comment) = comments[0];
    let delete = AnnotationsChange::DeleteComment { thread, comment };
    write_change(&mut f.project, &f.reg, document, delete).unwrap();
    f.project.switch_branch(main);
    assert!(count(&mut auth, &f).is_null());
}

#[test]
fn nothing_is_counted_on_a_resolved_thread_or_a_deleted_branch() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.project.current_branch();
    let start = project::BranchId::new();
    f.project.create_branch(start, "Start", &f.reg).unwrap();
    let thread = f.asks("Make it wider.");
    let own = f.admit(&mut auth, "Codex", Role::Own);
    let count = |auth: &mut Authority, f: &Fixture| {
        auth.check(own, &f.project, &f.cache, &f.reg).unwrap();
        auth.status(own).unwrap()["comments_on_start_branch"].clone()
    };
    let answer = |f: &mut Fixture| {
        let at = project::now_wall_clock() + 1000;
        let comment = Comment::new(f.project.user(), at, "And taller.".into());
        let change = AnnotationsChange::Answer { thread, comment };
        write_change(&mut f.project, &f.reg, f.document, change).unwrap();
    };
    answer(&mut f);
    assert_eq!(count(&mut auth, &f), 1);
    let view = f.project.create_view(&f.reg).unwrap();
    let comments = annotations::annotations(&view, f.document).unwrap();
    let resolve = comments.thread(thread).unwrap().resolve();
    write_change(&mut f.project, &f.reg, f.document, resolve).unwrap();
    assert!(count(&mut auth, &f).is_null());
    answer(&mut f);
    assert_eq!(count(&mut auth, &f), 2);
    f.project.switch_branch(main);
    f.project.delete_branch(start, &f.reg).unwrap();
    assert!(count(&mut auth, &f).is_null());
}

/// Stages `batch` and returns the call that finalizes it.
fn staged(f: &mut Fixture, auth: &mut Authority, channel: Uuid, batch: &Value) -> Value {
    let read = f.invoke(auth, channel, "documents", json!({})).unwrap();
    let common = json!({"revision":read["revision"],"request_id":Uuid::new_v4(),
        "preview":batch["preview"] == true});
    let mut finalize = common.clone();
    let operations = batch["operations"].as_array().unwrap();
    for (index, op) in operations.iter().enumerate() {
        let mut chunk = common.clone();
        chunk["index"] = json!(index);
        chunk["operations"] = json!([op]);
        let reply = f.invoke(auth, channel, "stage_chunk", chunk).unwrap();
        finalize["job"] = reply["result"]["job"].clone();
    }
    finalize["chunks"] = json!(operations.len());
    if let Some(replies) = batch.get("replies") {
        finalize["replies"] = replies.clone();
    }
    finalize
}

#[test]
fn the_answer_to_a_batch_shows_a_deletion_and_the_words_it_posts() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    // A thread on a document no operation touches.
    let part = (f.document, f.data);
    let view = f.project.create_view(&f.reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let path = "/Lid".try_into().unwrap();
    let other = view.create_document::<ModelingModule>(&mut cb, path);
    let other = (other.id, other.primary);
    f.project.apply_changes(cb, &f.reg).unwrap();
    (f.document, f.data) = other;
    let thread = f.asks("Why walnut?");
    (f.document, f.data) = part;
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let document = f.document.uuid();
    let op = |edit: Value| json!({"op":"part_edit","document":document,"edit":edit});
    let add = op(json!({"action":"add_material","name":"Walnut"}));
    let added = f.write(&mut auth, main, "batch", json!({"operations":[add]}));
    let added = added.unwrap()["result"]["operations"][0].clone();
    assert_eq!(added["request"]["edit"]["action"], "add_material");

    let delete = op(json!({"action":"delete_material","material":added["object"]}));
    let widen = f.widen("30 mm", &json!([]))["operations"][0].clone();
    let words = json!({"document":other.0.uuid(),"thread":thread,"text":"It is gone now."});
    let mut batch = json!({"operations":[delete,widen],"replies":[words],"preview":true});
    let direct = f.write(&mut auth, main, "batch", batch.clone()).unwrap();
    let finalize = staged(&mut f, &mut auth, main, &batch);
    let job = serde_json::from_value(finalize["job"].clone()).unwrap();
    let staged = f.invoke(&mut auth, main, "finalize_batch", finalize);
    auth.complete(main, job, staged.clone());
    for shown in [direct, staged.unwrap()] {
        let result = &shown["result"];
        // A trial repeats the values, for whoever decides on it.
        assert_eq!(result["operations"][0]["request"], delete);
        assert_eq!(result["operations"][1]["request"], widen);
        assert_eq!(result["replies"], json!([thread]));
        assert_eq!(result["reply_texts"], json!([words]));
    }
    // What was saved goes by its action and target.
    batch["preview"] = json!(false);
    let saved = f.write(&mut auth, main, "batch", batch).unwrap();
    let request = &saved["result"]["operations"][0]["request"];
    assert_eq!(request["edit"], json!({"action":"delete_material"}));
    assert_eq!(request["document"], json!(document));
    assert_eq!(saved["result"]["reply_texts"], json!([words]));
}

#[test]
fn a_preview_of_many_values_names_its_actions_alone() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let document = f.document.uuid();
    let long = "1 mm".to_owned() + &" + 1 mm".repeat(140);
    let ops: Vec<Value> = (0..70)
        .map(|n| {
            json!({"op":"part_edit","document":document,
                "edit":{"action":"add_parameter","name":format!("p{n}"),"expression":long}})
        })
        .collect();
    let sizes: usize = ops.iter().map(|op| op.to_string().len()).sum();
    assert!(sizes > 64 * 1024, "{sizes}");
    let batch = json!({"operations":ops,"preview":true});
    let shown = f.write(&mut auth, main, "batch", batch).unwrap();
    assert_eq!(shown["result"]["values_left_out"], true);
    let request = &shown["result"]["operations"][69]["request"];
    assert_eq!(request["edit"], json!({"action":"add_parameter"}));
}

#[test]
fn a_long_comment_is_unread_until_its_last_part_was_shown() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    // 3 pages of parts, with letters of several bytes across every cut.
    let long = "Größe ".repeat(16 * 1024) + "Leave the lid alone.";
    let thread = f.asks(&long);
    let own = f.admit(&mut auth, "Codex", Role::Own);
    let first = auth.get(own).unwrap().target.branch.uuid();
    let create = json!({"grant":auth.get(own).unwrap().id,"name":"second"});
    let call = Call::parse("create_branch", create).unwrap();
    let open = Open {
        project: &mut f.project,
        cache: &f.cache,
        reg: &f.reg,
    };
    auth.create_branch(own, open, &call, || true).unwrap();
    let second = auth.get(own).unwrap().target.branch.uuid();
    let unread = |auth: &mut Authority, f: &Fixture| {
        auth.check(own, &f.project, &f.cache, &f.reg).unwrap();
        let status = auth.status(own).unwrap();
        let elsewhere = status["unread_on_other_branches"].as_array().cloned();
        (
            !status["unread_comments"].is_null(),
            elsewhere.is_some_and(|rows| !rows.is_empty()),
        )
    };
    // Reads the comments on `branch` from `offset` and returns the next one.
    let page = |auth: &mut Authority, f: &mut Fixture, branch: Uuid, offset: u64| {
        let args = json!({"document":f.document.uuid(),"section":"comments","offset":offset,
            "branch":branch});
        let page = f.invoke(auth, own, "inspect", args).unwrap();
        let rows = page["result"]["items"].as_array().unwrap().clone();
        (rows, page["result"]["next_offset"].as_u64())
    };
    let (mut rows, mut next) = page(&mut auth, &mut f, second, 0);
    assert_eq!(unread(&mut auth, &f), (true, true));
    // The rest is read on the other branch, which holds the same words.
    while let Some(offset) = next {
        assert_eq!(unread(&mut auth, &f), (true, true));
        let (more, after) = page(&mut auth, &mut f, first, offset);
        rows.extend(more);
        next = after;
    }
    assert_eq!(unread(&mut auth, &f), (false, false));
    let shown: String = rows.iter().map(|r| r["text"].as_str().unwrap()).collect();
    assert_eq!(shown, long);
    assert_eq!(rows.last().unwrap()["part"], json!(rows.len()));
    assert_eq!(rows[0]["parts"], json!(rows.len()));

    // An edit at the end is news again, and a look at the start does not read it.
    f.project.switch_branch(BranchId::from_uuid(second));
    let view = f.project.create_view(&f.reg).unwrap();
    let comments = annotations::annotations(&view, f.document).unwrap();
    let edited = AnnotationsChange::EditText {
        thread,
        comment: comments.thread(thread).unwrap().comments[0].id,
        text: long + " Really.",
    };
    write_change(&mut f.project, &f.reg, f.document, edited).unwrap();
    page(&mut auth, &mut f, second, 0);
    assert_eq!(unread(&mut auth, &f), (true, false));
    let last = (rows.len() / 32 * 32) as u64;
    for offset in (32..=last).step_by(32) {
        page(&mut auth, &mut f, second, offset);
    }
    assert_eq!(unread(&mut auth, &f), (false, false));
}

#[test]
fn a_finalized_batch_takes_no_other_replies() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let thread = f.asks("Make it wider.");
    let reply = |text: &str| json!([{"document":f.document.uuid(),"thread":thread,"text":text}]);
    let (done, other) = (reply("It is 30 mm."), reply("It is as strong as before."));
    let batch = f.widen("30 mm", &done);
    let mut args = staged(&mut f, &mut auth, main, &batch);
    args["grant"] = json!(auth.get(main).unwrap().id);
    let call = Call::parse("finalize_batch", args.clone()).unwrap();
    let work = f.work(&mut auth, main, call);

    // While it is built, the same call says so and other words are refused.
    let again = f.invoke(&mut auth, main, "finalize_batch", args.clone());
    assert_eq!(again.unwrap()["result"]["state"], "running");
    let mut changed = args.clone();
    changed["replies"] = other;
    let refused = f.invoke(&mut auth, main, "finalize_batch", changed.clone());
    assert_eq!(refused, Err(Error::Reused));

    let built = work.run(|p, t| design::execute(p, t, &cache(), LengthUnit::default()));
    let saved = f.finish(&mut auth, main, built).unwrap();
    assert_eq!(f.texts(thread), ["Make it wider.", "It is 30 mm."]);
    let again = f.invoke(&mut auth, main, "finalize_batch", args);
    assert_eq!(again.unwrap(), saved);
    let refused = f.invoke(&mut auth, main, "finalize_batch", changed);
    assert_eq!(refused, Err(Error::Reused));
}

#[test]
fn a_staged_batch_that_never_fits_together_frees_its_place() {
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let named = |f: &Fixture, names: [&str; 2]| {
        let op = |name: &str| {
            json!({"op":"part_edit","document":f.document.uuid(),"as":name,
                "edit":{"action":"add_parameter","name":name,"expression":"1 mm"}})
        };
        let mut batch = json!({"operations":names.map(op),"replies":[]});
        batch["operations"][1]["edit"]["name"] = json!("other");
        batch
    };
    let twice = named(&f, ["gap", "gap"]);
    let args = staged(&mut f, &mut auth, main, &twice);
    // A wrong count is no reason to stage everything again.
    let mut short = args.clone();
    short["chunks"] = json!(1);
    let refused = f.invoke(&mut auth, main, "finalize_batch", short);
    assert_eq!(refused, Err(Error::Reused));
    let refused = f.invoke(&mut auth, main, "finalize_batch", args.clone());
    let refused = refused.unwrap_err();
    assert_eq!(refused.code(), "invalid");

    // The job says why it ended, and the corrected batch needs no wait.
    let job = json!({"job":args["job"]});
    let status = f.invoke(&mut auth, main, "job_status", job).unwrap();
    let status = &status["result"];
    assert_eq!(status["state"], "failed");
    assert_eq!(status["error"], json!(refused.to_string()));
    assert_eq!(status["operation_index"], 1);
    let better = named(&f, ["gap", "rim"]);
    let args = staged(&mut f, &mut auth, main, &better);
    f.invoke(&mut auth, main, "finalize_batch", args).unwrap();
}

/// It answers like one that was quick, in the words of its call.
#[test]
fn a_slow_batch_names_what_it_did_and_what_it_posts_through_its_job() {
    use std::time::{Duration, Instant};
    let mut auth = Authority::default();
    let mut f = Fixture::new();
    let main = f.admit(&mut auth, "Codex", Role::Main);
    let thread = f.asks("Make it wider.");
    let words = json!([{"document":f.document.uuid(),"thread":thread,"text":"It is 30 mm."}]);
    for preview in [true, false] {
        let read = f.invoke(&mut auth, main, "documents", json!({})).unwrap();
        let mut batch = f.widen("30 mm", &words);
        for (key, value) in [
            ("grant", json!(auth.get(main).unwrap().id)),
            ("revision", read["revision"].clone()),
            ("request_id", json!(Uuid::new_v4())),
            ("preview", json!(preview)),
        ] {
            batch[key] = value;
        }
        let widen = batch["operations"][0].clone();
        let work = f.work(&mut auth, main, Call::parse("batch", batch).unwrap());
        let worker = work
            .spawn(cache(), LengthUnit::default(), design::execute)
            .unwrap();
        let late = Instant::now() + Duration::from_secs(50);
        let (id, _) = auth.overdue(main, &worker, late).unwrap();
        let done = worker.recv().unwrap().of_job(id);
        let result = f.finish(&mut auth, main, done);
        auth.complete(main, id, result);

        let job = json!({"job":id});
        let told = f.invoke(&mut auth, main, "job_result", job).unwrap();
        let told = &told["result"];
        let request = &told["operations"][0]["request"];
        if preview {
            assert_eq!(*request, widen);
        } else {
            assert_eq!(request["edit"], json!({"action":widen["edit"]["action"]}));
        }
        assert_eq!(told["reply_texts"], words);
    }
    assert_eq!(f.texts(thread), ["Make it wider.", "It is 30 mm."]);
    workspace_kit::background::finish();
}
