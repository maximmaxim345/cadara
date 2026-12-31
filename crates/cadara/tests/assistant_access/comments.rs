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
