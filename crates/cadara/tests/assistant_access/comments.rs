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
