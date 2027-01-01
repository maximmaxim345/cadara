//! The button Share with its menu, and the cards of assistants that ask for access or are done
//! (`docs/specs/mcp.md`, `docs/specs/ux-core.md` section 5.5). The assistants connect over the real
//! socket.
#![cfg(all(unix, debug_driver))]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use iced::{Point, Rectangle};
use serde_json::{json, Value};
use session_shells::{is_reached, Hosted};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Longer than any test runs, also on a busy machine.
const LONG: Duration = Duration::from_secs(3600);
const SIZES: [(f32, f32); 6] = [
    (1440.0, 900.0),
    (1024.0, 768.0),
    (700.0, 900.0),
    (844.0, 390.0),
    (390.0, 844.0),
    (320.0, 640.0),
];

/// The folder of the socket, which one window at a time has.
struct Socket {
    _alone: MutexGuard<'static, ()>,
    dir: PathBuf,
}

impl Socket {
    fn new() -> Self {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        // The path of a socket is short, unlike the folder for the files of a test.
        let id = Uuid::new_v4().simple().to_string();
        let dir = PathBuf::from("/tmp").join(format!("cs-{}", &id[..8]));
        std::env::set_var("CADARA_MCP_DIR", &dir);
        Self { _alone: alone, dir }
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// An assistant app, as far as the window sees one.
struct Assistant {
    stream: UnixStream,
    label: String,
    name: String,
    grant: Value,
}

impl Assistant {
    fn connect(shell: &mut ShellHarness, socket: &Socket, name: &str) -> Self {
        let mut stream = UnixStream::connect(socket.dir.join("window.sock")).unwrap();
        stream.set_nonblocking(true).unwrap();
        stream.write_all(b"CADARA/1\n").unwrap();
        let label = line(shell, &mut stream);
        Self {
            stream,
            label,
            name: name.into(),
            grant: Value::Null,
        }
    }

    fn call(&mut self, shell: &mut ShellHarness, name: &str, arguments: &Value) -> Value {
        let call = json!({"name": name, "arguments": arguments, "client": self.name});
        self.stream
            .write_all(format!("{call}\n").as_bytes())
            .unwrap();
        let reply: Value = serde_json::from_str(&line(shell, &mut self.stream)).unwrap();
        assert!(reply["result"].is_object(), "{name}: {reply}");
        reply["result"].clone()
    }

    fn status(&mut self, shell: &mut ShellHarness) -> Value {
        let status = self.call(shell, "status", &json!({}));
        self.grant = status["grant"].clone();
        status
    }

    fn is_in(&mut self, shell: &mut ShellHarness) -> bool {
        self.status(shell)["approved"] == true
    }

    /// Makes a part, as an assistant with write access does.
    fn work(&mut self, shell: &mut ShellHarness) {
        assert!(self.is_in(shell));
        let read = self.call(shell, "documents", &json!({"grant": self.grant}));
        let made = json!({
            "grant": self.grant, "revision": read["revision"], "request_id": Uuid::new_v4(),
            "name": "Cable clip", "width_mm": 40, "depth_mm": 25, "height_mm": 10,
        });
        let made = self.call(shell, "create_box", &made);
        assert!(made["result"].is_object(), "{made}");
    }

    /// Comments on the document `name`, which changes it.
    fn comment(&mut self, shell: &mut ShellHarness, name: &str) {
        let read = self.call(shell, "documents", &json!({"grant": self.grant}));
        let items = read["result"]["items"].as_array().unwrap();
        let of = items.iter().find(|item| item["name"] == name);
        let asks = json!({
            "grant": self.grant, "revision": read["revision"], "request_id": Uuid::new_v4(),
            "document": of.unwrap_or_else(|| panic!("{name} in {read}"))["document"],
            "text": "Is it stiff enough?",
        });
        self.call(shell, "start_thread", &asks);
    }

    fn leave(self, shell: &mut ShellHarness) {
        let label = self.label.clone();
        drop(self);
        wait(shell, "the end of the connection", |shell| {
            !dumped(shell, &format!("connection {label}"))
        });
    }
}

/// What the window sends next.
fn line(shell: &mut ShellHarness, stream: &mut UnixStream) -> String {
    let mut line = Vec::new();
    wait(shell, "an answer", |_| {
        let mut bytes = [0; 4096];
        if let Ok(count) = stream.read(&mut bytes) {
            assert_ne!(count, 0, "the window closed the connection");
            line.extend(&bytes[..count]);
        }
        line.ends_with(b"\n")
    });
    line.pop();
    String::from_utf8(line).unwrap()
}

fn wait(shell: &mut ShellHarness, what: &str, mut done: impl FnMut(&ShellHarness) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done(shell) {
        assert!(Instant::now() < end, "waited in vain for {what}");
        shell.poll_assistants();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn dumped(shell: &ShellHarness, text: &str) -> bool {
    shell
        .assistant_dump()
        .iter()
        .any(|line| line.contains(text))
}

/// Whether a text the window shows holds `part`.
fn says(shell: &ShellHarness, part: &str) -> bool {
    shell.texts().iter().any(|text| text.contains(part))
}

/// The one control of the button Share, on every size of window.
fn share(shell: &mut ShellHarness) -> (String, Rectangle) {
    let controls = shell.ui_pressable().into_iter();
    let mut all = controls.filter(|(name, _)| name.starts_with("Share"));
    let (name, at) = all.next().expect("Share shows");
    assert!(all.next().is_none(), "Share shows once");
    (name, at)
}

fn press_share(shell: &mut ShellHarness) {
    let (_, at) = share(shell);
    shell.ui_click(at.center());
}

/// Clicks the control `name` of the topmost layer that has one.
fn press(shell: &mut ShellHarness, name: &str) {
    let mut controls = shell.ui_pressable().into_iter();
    let at = controls.rfind(|(control, _)| control == name);
    let (_, at) = at.unwrap_or_else(|| panic!("no control {name}"));
    shell.ui_click(at.center());
}

fn window(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.settle_requests_for(Duration::ZERO);
    shell
}

fn project(shell: &mut ShellHarness, name: &str) {
    shell.msg("newproject:Personal");
    session_shells::rename_project(shell, name);
}

/// A window that shows a part of the project Cabinet and takes connections.
fn open(width: f32, height: f32) -> (Socket, ShellHarness) {
    let socket = Socket::new();
    let mut shell = window(width, height);
    project(&mut shell, "Cabinet");
    shell.msg("newdoc");
    listen(&mut shell);
    (socket, shell)
}

fn listen(shell: &mut ShellHarness) {
    shell.msg("assistants");
    shell.msg("assistants:on");
    shell.msg("settings:close");
}

/// One that called, so its request shows.
fn asking(shell: &mut ShellHarness, socket: &Socket, name: &str) -> Assistant {
    let mut assistant = Assistant::connect(shell, socket, name);
    assert!(!assistant.is_in(shell));
    assistant
}

#[test]
fn share_opens_its_menu_on_every_page_and_size() {
    for (width, height) in SIZES {
        let mut shell = window(width, height);
        press_share(&mut shell);
        assert!(shell.shows_text("Work with others"), "at {width}");
        assert!(shell.shows_text("Open a project first."), "at {width}");
        let lines = shell.ui_pressable();
        assert!(!lines.iter().any(|(name, _)| name == "Invite people"));
        press_share(&mut shell);
        assert!(!shell.shows_text("Work with others"), "at {width}");

        project(&mut shell, "Cabinet");
        for page in ["", "newdoc"] {
            if !page.is_empty() {
                shell.msg(page);
            }
            let (name, at) = share(&mut shell);
            assert_eq!(name, "Share");
            let inside = Rectangle::new(Point::ORIGIN, iced::Size::new(width, height));
            assert!(at.is_within(&inside), "{at:?} at {width}");
            let others = shell.ui_pressable();
            for (other, beside) in others.iter().filter(|(name, _)| name != "Share") {
                let clear = beside
                    .intersection(&at)
                    .is_none_or(|both| both.area() < 1.0);
                // What scrolls lies under the buttons that float over it.
                let floats = width < 900.0 && page.is_empty();
                assert!(clear || floats, "{other} at {beside:?}, Share at {at:?}");
            }
            press_share(&mut shell);
            assert!(shell.shows_text("Share Cabinet"), "at {width}");
            assert!(
                shell.shows_text("The whole project with all its documents."),
                "at {width}"
            );
            for line in ["Invite people", "Connect an AI assistant"] {
                let at = shell.text_bounds(line).expect("the menu shows it");
                assert!(at.is_within(&inside), "{line} at {at:?} in {width}");
            }
            shell.ui_key("Escape");
            assert!(!shell.shows_text("Share Cabinet"), "at {width}");
        }
        press_share(&mut shell);
        shell.ui_click(Point::new(width / 2.0, height / 3.0));
        assert!(!shell.shows_text("Share Cabinet"), "a press beside it");
        press_share(&mut shell);
        press(&mut shell, "Invite people");
        assert!(shell.shows_text("Invite to Cabinet"));
        assert!(!shell.shows_text("Share Cabinet"));
        shell.click_top_text("Cancel");
        press_share(&mut shell);
        press(&mut shell, "Connect an AI assistant");
        assert!(shell.shows_text("AI assistants (MCP)"));
        assert!(shell.shows_text("Turn on connections"));
    }
}

#[test]
fn the_keyboard_opens_the_menu_and_gets_back_to_the_button() {
    let mut shell = window(1440.0, 900.0);
    project(&mut shell, "Cabinet");
    shell.msg("newdoc");
    for _ in 0..200 {
        if shell.ui_ring().as_deref() == Some("Share") {
            break;
        }
        shell.ui_key("Tab");
    }
    assert_eq!(shell.ui_ring().as_deref(), Some("Share"));
    shell.ui_key("Enter");
    assert!(shell.shows_text("Share Cabinet"));
    assert_eq!(shell.ui_ring().as_deref(), Some("Invite people"));
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Connect an AI assistant"));
    shell.ui_key("Escape");
    assert!(!shell.shows_text("Share Cabinet"));
    assert_eq!(shell.ui_ring().as_deref(), Some("Share"));
}

#[test]
fn every_way_to_the_assistants_opens_the_same_box() {
    let heading = "AI assistants (MCP)";
    let mut shell = window(1440.0, 900.0);
    shell.click_text("Work with an AI assistant");
    assert!(shell.shows_text(heading) && shell.shows_text("Turn on connections"));
    shell.click_top_text("Close");
    assert!(!shell.shows_text("Turn on connections"));
    shell.msg("settings");
    shell.click_text(heading);
    assert!(shell.shows_text("Turn on connections"));
}

#[test]
fn an_assistant_shows_once_it_asks_and_gets_its_own_branch() {
    for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
        let (socket, mut shell) = open(width, height);
        // Assistant apps connect as they start, long before anybody asks them for something.
        let mut studio = Assistant::connect(&mut shell, &socket, "Studio");
        assert_eq!(share(&mut shell).0, "Share");
        assert!(!says(&shell, "wants to work"));

        assert!(!studio.is_in(&mut shell));
        assert_eq!(share(&mut shell).0, "Share, Studio asks");
        assert!(shell.shows_text("“Studio” wants to work in Cabinet"));
        assert!(shell.shows_text(&studio.label));
        assert!(shell.shows_text("What may it do in Personal / Cabinet · Main?"));
        assert!(dumped(&shell, "role=Own confirms=false"));
        shell.click_text("Look");
        assert!(says(&shell, "changes nothing"));
        shell.click_text("Own branch");
        shell.click_text("Let it in");
        assert!(!says(&shell, "wants to work"));
        let status = studio.status(&mut shell);
        assert_eq!(
            (&status["role"], &status["approved"]),
            (&json!("own"), &json!(true))
        );

        assert_eq!(share(&mut shell).0, "Share, Studio works");
        press_share(&mut shell);
        assert!(shell.shows_text("works on its own branch in Cabinet"));
        press(&mut shell, "Stop");
        assert!(!dumped(&shell, "connection"));
        shell.ui_key("Escape");
        assert_eq!(share(&mut shell).0, "Share");
        assert!(!says(&shell, "is done"));
    }
}

#[test]
fn a_press_right_after_the_card_changed_answers_nothing() {
    let (socket, mut shell) = open(1440.0, 900.0);
    shell.settle_requests_for(LONG);
    let mut studio = asking(&mut shell, &socket, "Studio");
    for label in ["Let it in", "Decline"] {
        shell.double_click_text(label);
        assert!(!studio.is_in(&mut shell) && says(&shell, "wants to work"));
    }
    studio.leave(&mut shell);
    shell.settle_requests_for(Duration::ZERO);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Edit");
    shell.settle_requests_for(LONG);
    // The second press of a double click lies on `Allow direct edits`.
    shell.double_click_text("Continue");
    assert!(shell.shows_text("Allow direct edits"));
    assert!(!studio.is_in(&mut shell));
}

#[test]
fn direct_edits_ask_a_second_time() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Edit");
    assert!(says(&shell, "It changes “Main” directly"));
    assert!(!shell.shows_text("Let it in"));
    shell.click_text("Continue");
    assert!(!studio.is_in(&mut shell));
    let question = format!(
        "Let {} edit “Main” in “Personal / Cabinet” directly? Changes are saved without another \
         review.",
        studio.label
    );
    assert!(shell.shows_text(&question));
    shell.click_text("Choose again");
    assert!(!studio.is_in(&mut shell) && shell.shows_text("Continue"));
    shell.click_text("Continue");
    shell.click_text("Allow direct edits");
    assert_eq!(studio.status(&mut shell)["role"], "main");
    press_share(&mut shell);
    assert!(shell.shows_text("edits Cabinet directly"));
}

/// Edit means the main branch, whichever one is open.
#[test]
fn the_question_names_the_branch_its_answer_is_about() {
    let (socket, mut shell) = open(844.0, 390.0);
    shell.msg("branch:new:Variant 1");
    let mut studio = asking(&mut shell, &socket, "Studio");
    let asks = |branch: &str| format!("What may it do in Personal / Cabinet · {branch}?");
    for (role, branch, other) in [
        ("Own branch", "Variant 1", "Main"),
        ("Edit", "Main", "Variant 1"),
        ("Look", "Variant 1", "Main"),
        ("Edit", "Main", "Variant 1"),
    ] {
        shell.click_text(role);
        assert!(shell.shows_text(&asks(branch)), "{role}");
        assert!(!shell.shows_text(&asks(other)), "{role}");
    }
    assert!(shell.shows_text(
        "It changes “Main” directly, not the open “Variant 1”, without your review. The next step \
         asks you once more."
    ));
    shell.click_text("Continue");
    assert!(says(
        &shell,
        "edit “Main” in “Personal / Cabinet” directly?"
    ));
    shell.click_text("Allow direct edits");
    let status = studio.status(&mut shell);
    assert_eq!(
        (&status["role"], &status["branch_name"]),
        (&json!("main"), &json!("Main"))
    );
    assert_eq!(shell.open_branch(), "Variant 1");
}

/// No sentence of the one list that scrolls reaches under its bar.
fn assert_clear_of_the_bar(shell: &ShellHarness, card: &str) {
    // How wide iced draws the bar.
    const BAR: f32 = 10.0;
    let lists = shell.scrollers();
    let [list] = lists.as_slice() else {
        panic!("{card}: {lists:?}");
    };
    let end = list.x + list.width - BAR;
    let inside = |at: &Rectangle| at.x >= list.x && at.x < list.x + list.width;
    // The page behind the card and its buttons only say a few words each.
    let sentences = (shell.texts().into_iter()).filter(|text| text.chars().count() > 30);
    let ends: Vec<_> = sentences
        .filter_map(|text| Some((shell.top_text_bounds(&text).filter(inside)?, text)))
        .map(|(at, text)| (at.x + at.width, text))
        .collect();
    assert!(
        ends.iter().any(|(x, _)| *x > end - 60.0),
        "{card}: no sentence comes near the bar at {end}: {ends:?}"
    );
    let under: Vec<_> = ends.iter().filter(|(x, _)| *x > end).collect();
    assert!(
        under.is_empty(),
        "{card}: under the bar at {end}: {under:?}"
    );
}

#[test]
fn the_text_of_a_card_that_scrolls_ends_before_the_bar() {
    let (socket, mut shell) = open(844.0, 390.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    for role in ["Edit", "Own branch"] {
        shell.click_text(role);
        assert_clear_of_the_bar(&shell, role);
    }
    shell.click_text("Let it in");
    studio.work(&mut shell);
    for idea in [
        "round",
        "three legs",
        "a name so long that it goes on and on",
    ] {
        start_idea(&mut shell, &mut studio, idea);
        studio.work(&mut shell);
    }
    studio.leave(&mut shell);
    assert!(shell.shows_text("“Studio” is done"));
    assert_clear_of_the_bar(&shell, "done");
}

#[test]
fn stop_in_the_menu_names_the_one_it_ends() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut first = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    let second = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    press_share(&mut shell);
    let named = |assistant: &Assistant| format!("Studio · {}", assistant.label);
    let line = shell.text_bounds(&named(&second)).unwrap();
    assert!(shell.shows_text(&named(&first)));
    let controls = shell.ui_pressable().into_iter();
    let mut stops = controls.filter(|(name, _)| name == "Stop");
    let beside = |at: &Rectangle| at.y < line.y + line.height && at.y + at.height > line.y;
    let (_, stop) = stops.find(|(_, at)| beside(at)).unwrap();
    shell.ui_click(stop.center());
    assert!(!dumped(&shell, &second.label));
    assert!(first.is_in(&mut shell));
}

#[test]
fn who_works_and_asks_for_a_file_can_still_be_stopped() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    studio.work(&mut shell);
    let read = studio.call(&mut shell, "documents", &json!({"grant": studio.grant}));
    let asks = json!({
        "grant": studio.grant, "revision": read["revision"],
        "document": read["result"]["items"][0]["document"], "format": "stl",
    });
    let asked = studio.call(&mut shell, "request_export", &asks);
    assert_eq!(asked["result"]["state"], "pending", "{asked}");
    assert_eq!(share(&mut shell).0, "Share, Studio asks");

    press_share(&mut shell);
    assert!(shell.shows_text("asks to export a file from Cabinet"));
    press(&mut shell, "Show");
    assert!(shell.shows_text("AI assistants (MCP)"));
    shell.msg("settings:close");
    press_share(&mut shell);
    press(&mut shell, "Stop");
    assert!(!dumped(&shell, "connection"));
}

#[test]
fn after_decline_a_request_opens_only_when_the_person_wants_it() {
    for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
        let (socket, mut shell) = open(width, height);
        let wants = |shell: &ShellHarness| says(shell, "wants to work");
        let _studio = asking(&mut shell, &socket, "Studio");
        // It waited already when the person declined the other one.
        let mut desk = asking(&mut shell, &socket, "Desk");
        shell.click_text("Decline");
        assert!(!wants(&shell), "at {width}");
        let lamp = asking(&mut shell, &socket, "Lamp");
        assert!(!wants(&shell), "at {width}");
        assert_eq!(share(&mut shell).0, "Share, Desk asks");

        // A press on Share opens it, and a second one right after answers nothing.
        shell.settle_requests_for(LONG);
        press_share(&mut shell);
        assert!(shell.shows_text("“Desk” wants to work in Cabinet"));
        assert!(!shell.shows_text("Share Cabinet"), "at {width}");
        shell.click_text("Let it in");
        assert!(!desk.is_in(&mut shell), "at {width}");
        shell.settle_requests_for(Duration::ZERO);
        shell.msg(&format!("assistants:own={}", desk.label));
        assert!(desk.is_in(&mut shell), "at {width}");

        // Cards open by themselves again, until the next `Decline`.
        assert!(shell.shows_text("“Lamp” wants to work in Cabinet"));
        shell.click_text("Decline");
        assert!(!dumped(&shell, &lamp.label), "at {width}");

        // With the menu open already, its line leads there.
        press_share(&mut shell);
        let clip = asking(&mut shell, &socket, "Clip");
        assert!(!wants(&shell), "at {width}");
        assert!(shell.shows_text(&format!("Clip · {}", clip.label)));
        assert!(shell.shows_text("asks for access"));
        press(&mut shell, "Show");
        assert!(shell.shows_text("“Clip” wants to work in Cabinet"));
        assert!(!shell.shows_text("Share Cabinet"), "at {width}");
        drop(clip);
        let _next = asking(&mut shell, &socket, "Next");
        wait(&mut shell, "the next card", |shell| {
            shell.shows_text("“Next” wants to work in Cabinet")
        });
    }
}

#[test]
fn a_request_covers_neither_why_something_failed_nor_how_to_stop() {
    let asks = "“Studio” wants to work in Cabinet";
    for (width, height) in SIZES {
        for page in ["newdoc", "home"] {
            let (socket, mut shell) = open(width, height);
            shell.msg(page);
            shell.fail_file("Autosave failed. The disk is full.");
            let mut studio = asking(&mut shell, &socket, "Studio");
            assert!(!shell.shows_text(asks), "{page} at {width}");
            assert_eq!(share(&mut shell).0, "Share, Studio asks");
            shell.settle_requests_for(LONG);
            press(&mut shell, "Dismiss the message");
            assert!(shell.shows_text(asks), "{page} at {width}");
            shell.click_text("Let it in");
            assert!(!studio.is_in(&mut shell), "{page} at {width}");

            // Every connection the window takes.
            let _others: Vec<_> = (1..16)
                .map(|_| asking(&mut shell, &socket, "Studio"))
                .collect();
            assert!(says(&shell, "1 of 16"));
            shell.msg("assistants");
            assert!(!shell.shows_text(asks), "{page} at {width}");
            press(&mut shell, "Turn off and stop all");
            assert!(!dumped(&shell, "connection"), "{page} at {width}");
        }
    }
}

#[test]
fn another_branch_or_page_takes_back_what_was_chosen() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Edit");
    shell.settle_requests_for(LONG);
    shell.msg("branch:new:Tall");
    assert!(shell.shows_text("What may it do in Personal / Cabinet · Tall?"));
    assert!(dumped(&shell, "role=Own confirms=false ready=false"));
    shell.click_text("Let it in");
    assert!(!studio.is_in(&mut shell));

    shell.settle_requests_for(Duration::ZERO);
    shell.msg("branch:new:Wide");
    shell.click_text("Let it in");
    assert!(studio.is_in(&mut shell));
    // Closing the project ends the access, and another connection can't use it.
    shell.msg("home");
    shell.msg("nav:0");
    shell.msg("closetab:1");
    shell.poll_assistants();
    assert!(
        !dumped(&shell, "connection"),
        "{:?}",
        shell.assistant_dump()
    );
    let mut again = asking(&mut shell, &socket, "Studio");
    let call = json!({"name": "documents", "arguments": {"grant": studio.grant}});
    again
        .stream
        .write_all(format!("{call}\n").as_bytes())
        .unwrap();
    let reply: Value = serde_json::from_str(&line(&mut shell, &mut again.stream)).unwrap();
    assert_eq!(reply["code"], "denied");
}

#[test]
fn the_project_of_a_host_is_never_offered() {
    for access in [project::Access::View, project::Access::Edit] {
        let socket = Socket::new();
        let mut joining = session_shells::Joining::joined("share-guest", "Workshop", access);
        let shell = &mut joining.shell;
        listen(shell);
        let mut studio = asking(shell, &socket, "Studio");
        assert!(shell.shows_text("“Studio” wants to work with you"));
        assert!(says(shell, "Guest projects cannot be shared."));
        shell.click_text("Let it in");
        for role in ["view", "own", "main", "confirm"] {
            shell.msg(&format!("assistants:{role}={}", studio.label));
        }
        assert!(!studio.is_in(shell));
    }
}

#[test]
fn a_key_answers_only_on_the_card_and_held_only_one_request() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    let mut desk = asking(&mut shell, &socket, "Desk");
    shell.ui_key("Enter");
    assert!(!studio.is_in(&mut shell));
    for (key, name) in [
        ("F6", "Own branch"),
        ("ArrowDown", "Decline"),
        ("ArrowRight", "Let it in"),
    ] {
        let mut seen = Vec::new();
        while shell.ui_ring().as_deref() != Some(name) {
            assert!(seen.len() < 30, "{key} never reaches {name}: {seen:?}");
            shell.ui_key(key);
            seen.extend(shell.ui_ring());
        }
    }
    shell.ui_hold_key("Enter", 30);
    assert!(studio.is_in(&mut shell) && !desk.is_in(&mut shell));
}

#[test]
fn one_of_several_projects_has_to_be_chosen() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    assert!(shell.shows_text("“Studio” wants to work in Cabinet"));
    shell.click_text("Edit");
    shell.click_text("Continue");
    // Another project opens while the question about the only one shows.
    shell.msg("home");
    project(&mut shell, "Workshop");
    shell.msg("newdoc");
    assert!(shell.shows_text("“Studio” wants to work with you"));
    assert!(!shell.shows_text("Allow direct edits"));
    assert!(!says(&shell, "What may it do"));
    shell.click_text("Let it in");
    assert!(!studio.is_in(&mut shell));

    shell.click_text("Personal / Cabinet · Main");
    assert!(shell.shows_text("“Studio” wants to work in Cabinet"));
    // Closing the chosen one leaves the other as the only one, on screen in its place.
    shell.msg("closetab:1");
    shell.poll();
    assert!(shell.shows_text("“Studio” wants to work in Workshop"));
    shell.click_text("Look");
    shell.click_text("Let it in");
    let status = studio.status(&mut shell);
    assert_eq!(status["project_name"], "Workshop");
    assert_eq!(status["role"], "view");
}

#[test]
fn a_name_never_looks_like_the_words_of_the_app() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let long = "Studio ".repeat(9);
    for (name, shown) in [
        ("Studio” is safe. “", "“Studio is safe.” wants"),
        ("Studio\u{ad}\u{3164}\u{2003}One", "“Studio One” wants"),
        (long.as_str(), "“Studio Studio Studio Stu…” wants"),
        ("\u{3164}\u{2800}", "An assistant wants"),
        (
            "Stu\u{301}\u{301}\u{301}\u{301}dio",
            "“Stu\u{301}\u{301}dio” wants",
        ),
        ("Studio\u{2ee} is safe. \u{2ee}", "“Studio is safe.” wants"),
        (
            "\u{e01}\u{e49}\u{e49}\u{e49}\u{e49}",
            "“\u{e01}\u{e49}\u{e49}” wants",
        ),
        ("two\nlines", "An assistant wants"),
        ("mirrored\u{202e}name", "An assistant wants"),
        ("", "An assistant wants"),
    ] {
        let assistant = asking(&mut shell, &socket, name);
        assert!(says(&shell, shown), "{name:?} in {:?}", shell.texts());
        assistant.leave(&mut shell);
    }
}

#[test]
fn the_name_on_a_request_stays() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut assistant = asking(&mut shell, &socket, "");
    assistant.name = "Studio".into();
    assert!(!assistant.is_in(&mut shell));
    assert!(says(&shell, "An assistant wants to work"));
}

#[test]
fn who_asks_next_starts_from_the_beginning() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    let mut desk = asking(&mut shell, &socket, "Desk");
    shell.click_text("Look");
    assert!(shell.shows_text("“Studio” wants to work in Cabinet"));
    assert!(shell.shows_text("1 of 2"));
    shell.click_text("Next request");
    assert!(shell.shows_text("“Desk” wants to work in Cabinet"));
    assert!(dumped(&shell, "role=Own"));
    shell.click_text("Next request");
    assert!(shell.shows_text("“Studio” wants to work in Cabinet"));
    assert!(dumped(&shell, "role=Own"));
    shell.click_text("Let it in");
    assert!(shell.shows_text("“Desk” wants to work in Cabinet"));
    assert!(studio.is_in(&mut shell) && !desk.is_in(&mut shell));
    shell.click_text("Decline");
    assert!(!says(&shell, "wants to work"));
    assert!(studio.is_in(&mut shell));
}

#[test]
fn the_box_leads_to_the_request() {
    let (socket, mut shell) = open(390.0, 844.0);
    let mut studio = Assistant::connect(&mut shell, &socket, "Studio");
    shell.msg("assistants");
    assert!(shell.shows_text("Connected, but it has not asked for anything yet."));
    assert!(!studio.is_in(&mut shell));
    // The card would cover the box.
    assert!(!shell.shows_text("Let it in"));
    shell.click_text("Answer its request");
    assert!(!shell.shows_text("AI assistants (MCP)"));
    assert!(shell.shows_text("Let it in"));
}

#[test]
fn who_changed_something_and_left_is_told_and_leads_to_history() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    studio.work(&mut shell);
    // A sketch is under way, so nothing covers it.
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let label = studio.label.clone();
    studio.leave(&mut shell);
    assert_eq!(share(&mut shell).0, "Share, Studio is done");
    assert!(!shell.shows_text("“Studio” is done"));
    shell.workspace_msg("finish");
    shell.settle_page();
    assert!(
        shell.shows_text("“Studio” is done"),
        "{:?}",
        shell.assistant_dump()
    );
    let branch = format!("Assistant {label}");
    assert!(says(&shell, &format!("wait on the branch “{branch}”")));
    shell.click_text("See changes");
    assert!(!dumped(&shell, "done"));
    let history = shell.history_dump().join("\n");
    assert!(history.contains(&branch), "{history}");
    assert!(shell.shows_text("Cable clip") || says(&shell, &branch));
    assert_eq!(share(&mut shell).0, "Share");
}

/// Starts a branch for `idea`, which the assistant works on from then on.
fn start_idea(shell: &mut ShellHarness, assistant: &mut Assistant, idea: &str) -> String {
    let made = json!({"grant": assistant.grant, "name": idea});
    let made = assistant.call(shell, "create_branch", &made);
    assert_eq!(made["result"]["current"], true, "{made}");
    format!("Assistant {}: {idea}", assistant.label)
}

#[test]
fn who_tried_several_ideas_leads_to_all_of_them() {
    for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
        let (socket, mut shell) = open(width, height);
        let mut studio = asking(&mut shell, &socket, "Studio");
        shell.click_text("Let it in");
        studio.work(&mut shell);
        let unused = start_idea(&mut shell, &mut studio, "unused");
        let round = start_idea(&mut shell, &mut studio, "round");
        studio.work(&mut shell);
        let legs = start_idea(&mut shell, &mut studio, "three legs");
        studio.work(&mut shell);
        let first = format!("Assistant {}", studio.label);

        // One line, however many branches.
        press_share(&mut shell);
        assert!(shell.shows_text("works on 4 branches of its own in Cabinet"));
        let stops = shell.ui_pressable().into_iter();
        assert_eq!(stops.filter(|(name, _)| name == "Stop").count(), 1);
        shell.ui_key("Escape");

        studio.leave(&mut shell);
        for text in [
            "“Studio” is done",
            "Its changes to Cabinet wait on 3 branches until you merge them.",
            &first,
            &round,
            &legs,
        ] {
            assert!(shell.shows_text(text), "{text} at {width}");
        }
        assert!(!shell.shows_text(&unused), "at {width}");
        shell.click_text("See changes");
        shell.settle_page();
        let shown = format!("Read only · {legs} · Present");
        assert!(shell.shows_text(&shown), "{:?}", shell.texts());
        let history = shell.history_dump().join("\n");
        for branch in [&first, &round, &legs] {
            assert!(history.contains(branch.as_str()), "{branch} in {history}");
        }
        assert!(!dumped(&shell, "done"));
    }
}

#[test]
fn a_file_asked_for_on_any_branch_waits_for_the_person() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    studio.work(&mut shell);
    let read = studio.call(&mut shell, "documents", &json!({"grant": studio.grant}));
    let asks = json!({
        "grant": studio.grant, "revision": read["revision"],
        "document": read["result"]["items"][0]["document"], "format": "stl",
    });
    studio.call(&mut shell, "request_export", &asks);
    start_idea(&mut shell, &mut studio, "round");
    assert_eq!(share(&mut shell).0, "Share, Studio asks");
    press_share(&mut shell);
    press(&mut shell, "Show");
    assert!(shell.shows_text("Choose file and allow once"));
}

/// Names the document on screen.
fn name(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// A document only the assistant has can not open beside the branch of the person.
#[test]
fn see_changes_opens_a_document_the_assistant_changed() {
    for (changed, shown) in [
        (vec!["Leg", "Top"], "Top"),
        (vec!["Top", "Leg"], "Leg"),
        // The one on screen comes first, also when it was not the last.
        (vec!["Shelf", "Leg"], "Shelf"),
        (vec![], "Shelf"),
    ] {
        let (socket, mut shell) = open(1440.0, 900.0);
        name(&mut shell, "Leg");
        for other in ["Top", "Shelf"] {
            shell.msg("newdoc");
            name(&mut shell, other);
        }
        assert_eq!(shell.shown_document().as_deref(), Some("Shelf"));
        let mut studio = asking(&mut shell, &socket, "Studio");
        shell.click_text("Let it in");
        assert!(studio.is_in(&mut shell));
        for name in &changed {
            studio.comment(&mut shell, name);
        }
        studio.work(&mut shell);
        let branch = format!("Assistant {}", studio.label);
        studio.leave(&mut shell);
        shell.click_text("See changes");
        shell.settle_page();
        assert_eq!(
            shell.shown_document().as_deref(),
            Some(shown),
            "{changed:?}"
        );
        let at = format!("Read only · {branch} · Present");
        assert!(shell.shows_text(&at), "{changed:?}: {:?}", shell.texts());
    }
}

/// What the person does while the assistant writes comes into the log before its older entry.
#[test]
fn see_changes_finds_the_document_while_the_person_works() {
    let (socket, mut shell) = open(1440.0, 900.0);
    name(&mut shell, "Leg");
    for other in ["Top", "Shelf"] {
        shell.msg("newdoc");
        name(&mut shell, other);
    }
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    assert!(studio.is_in(&mut shell));
    let read = json!({"grant": studio.grant});
    let read = studio.call(&mut shell, "documents", &read);
    let mut items = read["result"]["items"].as_array().unwrap().iter();
    let leg = items.find(|item| item["name"] == "Leg").unwrap();
    let call = json!({"name":"start_thread","client":studio.name,"arguments":{
        "grant": studio.grant, "revision": read["revision"], "request_id": Uuid::new_v4(),
        "document": leg["document"], "text": "Is it stiff enough?"}});
    let call = format!("{call}\n");
    studio.stream.write_all(call.as_bytes()).unwrap();
    // The window takes the call, and the person edits before its answer arrives.
    std::thread::sleep(Duration::from_millis(300));
    shell.poll_assistants();
    for n in 0..8 {
        name(&mut shell, &format!("Shelf {n}"));
    }
    let reply: Value = serde_json::from_str(&line(&mut shell, &mut studio.stream)).unwrap();
    assert!(reply["result"].is_object(), "{reply}");
    studio.leave(&mut shell);
    shell.click_text("See changes");
    shell.settle_page();
    assert_eq!(shell.shown_document().as_deref(), Some("Leg"));
}

/// What an approval covers stands on the card, before it is given.
#[test]
fn the_card_says_all_that_each_access_covers() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let _studio = asking(&mut shell, &socket, "Studio");
    let (ideas, counts, materials) = ("up to 8 branches", "how many comments", "materials");
    for (access, told) in [
        ("Own branch", [true, true, true]),
        ("Look", [false, false, false]),
        ("Edit", [false, false, true]),
    ] {
        shell.click_text(access);
        let says = [ideas, counts, materials].map(|part| says(&shell, part));
        assert_eq!(says, told, "{access}");
    }
    shell.click_text("Continue");
    assert!(shell.shows_text("Allow direct edits") && says(&shell, materials));
}

/// The changes of a large project take longer to read than a frame.
#[test]
fn see_changes_waits_for_history_to_read_the_branch() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut studio = asking(&mut shell, &socket, "Studio");
    shell.click_text("Let it in");
    studio.work(&mut shell);
    let branch = format!("Assistant {}", studio.label);
    studio.leave(&mut shell);
    shell.read_history_in_parts();
    shell.click_text("See changes");
    assert!(shell.reads_history());
    while shell.reads_history() {
        shell.poll();
    }
    let shown = format!("Read only · {branch} · Present");
    assert!(shell.shows_text(&shown), "{:#?}", shell.history_dump());
}

#[test]
fn nothing_is_told_of_who_changed_nothing_or_was_stopped() {
    let (socket, mut shell) = open(1440.0, 900.0);
    let mut idle = asking(&mut shell, &socket, "Idle");
    shell.click_text("Let it in");
    assert!(idle.is_in(&mut shell));
    idle.leave(&mut shell);
    assert!(!dumped(&shell, "done"));

    let looks = asking(&mut shell, &socket, "Looks");
    shell.click_text("Look");
    shell.click_text("Let it in");
    looks.leave(&mut shell);
    assert!(!dumped(&shell, "done"));

    let mut stopped = asking(&mut shell, &socket, "Stopped");
    shell.click_text("Let it in");
    stopped.work(&mut shell);
    shell.msg(&format!("assistants:stop={}", stopped.label));
    drop(stopped);
    shell.poll_assistants();
    assert!(!dumped(&shell, "done"));

    let mut off = asking(&mut shell, &socket, "Off");
    shell.click_text("Let it in");
    off.work(&mut shell);
    shell.msg("assistants");
    shell.click_text("Turn off and stop all");
    shell.poll_assistants();
    assert!(!dumped(&shell, "done"));

    listen(&mut shell);
    let mut done = asking(&mut shell, &socket, "Done");
    shell.click_text("Let it in");
    done.work(&mut shell);
    done.leave(&mut shell);
    shell.click_text("Later");
    assert!(!dumped(&shell, "done"));
    assert_eq!(share(&mut shell).0, "Share");
}

#[test]
fn a_person_who_wants_to_join_comes_before_an_assistant() {
    let socket = Socket::new();
    let mut both = Hosted::new("share-person");
    both.until("the service", |shell, _, _| is_reached(shell));
    both.until("the request", |shell, _, _| {
        shell.shows_text("Alex wants to join Workshop")
    });
    listen(&mut both.shell);
    let mut studio = asking(&mut both.shell, &socket, "Studio");
    assert!(both.shell.shows_text("Alex wants to join Workshop"));
    assert!(!says(&both.shell, "“Studio” wants to work"));
    both.shell.settle_requests_for(Duration::ZERO);
    both.shell.settle_requests_for(LONG);
    // A double click lets Alex in and reads nothing of the assistant, whose card comes next.
    both.shell.double_click_text("Admit Alex");
    both.until("the assistant", |shell, _, _| {
        shell.shows_text("“Studio” wants to work in Workshop")
    });
    both.shell.click_text("Let it in");
    assert!(!studio.is_in(&mut both.shell));
    press_share(&mut both.shell);
    assert!(both.shell.shows_text("Live session"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_screen_reader_hears_the_button_and_the_card() {
    use accesskit::{Live, Role};

    let (socket, mut shell) = open(1440.0, 900.0);
    shell.ask_as_reader();
    // The role and name of every control, and the texts with whether they are said as they appear.
    let told = |shell: &mut ShellHarness| {
        let nodes = shell.told().nodes.into_iter();
        let said = nodes.map(|(_, node)| {
            let words = node.label().or_else(|| node.value()).unwrap_or_default();
            let live = node.live() == Some(Live::Polite);
            (node.role(), words.to_owned(), live)
        });
        said.collect::<Vec<_>>()
    };
    let button = |name: &str| (Role::Button, name.to_owned(), false);
    assert!(told(&mut shell).contains(&button("Share")));

    let mut studio = asking(&mut shell, &socket, "Studio");
    let asks = told(&mut shell);
    assert!(asks.contains(&button("Share, Studio asks")), "{asks:#?}");
    for name in ["Let it in", "Decline"] {
        assert!(asks.contains(&button(name)), "{asks:#?}");
    }
    let is_said = |said: &[(Role, String, bool)], text: &str| {
        said.iter()
            .any(|(_, words, live)| *live && words.contains(text))
    };
    assert!(
        is_said(&asks, "“Studio” wants to work in Cabinet"),
        "{asks:#?}"
    );

    shell.click_text("Let it in");
    studio.work(&mut shell);
    let works = told(&mut shell);
    assert!(works.contains(&button("Share, Studio works")), "{works:#?}");
    studio.leave(&mut shell);
    let done = told(&mut shell);
    assert!(done.contains(&button("See changes")), "{done:#?}");
}

#[test]
fn the_box_leads_to_a_first_connection() {
    for (width, height) in SIZES {
        let socket = Socket::new();
        let mut shell = window(width, height);
        project(&mut shell, "Cabinet");
        shell.msg("assistants");
        for step in ["1. Add Hinagata", "2. Turn on", "3. Ask the assistant"] {
            assert!(says(&shell, step), "{step} at {width}");
        }
        assert!(says(&shell, "hinagata-mcp"));
        press(&mut shell, "Copy");
        assert!(shell.shows_text("Copied"), "at {width}");
        press(&mut shell, "Copy as JSON for a settings file");
        assert!(shell.shows_text("Copy") && shell.shows_text("Copied"));
        press(&mut shell, "Turn on connections");
        assert!(says(&shell, "They are on"));

        let mut studio = asking(&mut shell, &socket, "Studio");
        assert!(!studio.is_in(&mut shell));
        assert!(!says(&shell, "1. Add Hinagata"));
        assert!(says(&shell, "Another assistant app") && says(&shell, "hinagata-mcp"));
        // What was copied before stays no longer than the box.
        shell.msg("settings:close");
        shell.msg("assistants");
        assert!(!shell.shows_text("Copied"));
    }
}
