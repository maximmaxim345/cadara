//! The boxes a host and a guest of a live session see and press.
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use iced::Size;
use project::Access;
use session::{GuestSession, Settings, Stage};
use session_shells::common::{App, Here};
use session_shells::{dumped, is_reached, until, Hosted, Joining};
use std::time::Duration;

texts::area!(words, "sessions");

#[test]
fn receiving_counts_read_the_same_for_one_or_many() {
    for changes in 0_usize..=2 {
        for files in 0_usize..=2 {
            assert_eq!(
                words::sessions_receiving_progress("Shop", 0_usize, changes, 0_usize, files),
                format!("Receiving Shop · Changes 0/{changes} · Files 0/{files}")
            );
        }
    }
}

/// Longer than any test runs, also on a busy machine.
const LONG: Duration = Duration::from_secs(3600);
const PHONE: Size = Size::new(390.0, 760.0);

fn code_of(shell: &ShellHarness) -> session::Code {
    session::Code::parse(&shell.session_code().unwrap()).unwrap()
}

/// `code` as the Join box holds it, without the dash.
fn signs(code: &session::Code) -> String {
    code.text().replace('-', "")
}

/// Whether a text the window shows holds `part`.
fn says(shell: &ShellHarness, part: &str) -> bool {
    shell.texts().iter().any(|text| text.contains(part))
}

/// Clicks `label` in the request box once its buttons take presses.
fn answer(both: &mut Hosted, label: &str) {
    both.until("the buttons", |shell, _, _| {
        dumped(shell, "ready=true") == 1
    });
    both.shell.click_text(label);
}

/// Kim asks to be let in too, after Alex.
fn kim_asks(both: &mut Hosted, test: &str) -> (App, GuestSession) {
    let mut kim = App::new(test, "Kim", Some(&both.service));
    let code = code_of(&both.shell);
    let mut other = kim.join(code);
    until(
        &mut both.shell,
        "both requests",
        || {
            kim.pump_guest(&mut other);
            both.alex.pump_guest(&mut both.guest);
        },
        |shell| shell.shows_text("1 of 2"),
    );
    (kim, other)
}

#[test]
fn a_host_invites_admits_and_removes_somebody_with_clicks() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.msg("invite");
    assert!(shell.shows_text("Invite to Workshop"));
    assert!(says(&shell, "Anyone who asks to join sees your name"));
    assert!(says(
        &shell,
        "Everyone you admit gets a full copy of the project"
    ));
    // Nobody hosts without a name.
    shell.msg("boxtype:name: ");
    shell.click_text("Start session");
    assert_eq!(dumped(&shell, "hosting"), 0);
    shell.msg("boxtype:name:Robin");
    shell.click_text("Start session");
    until(&mut shell, "the service", || (), is_reached);
    let code = shell.session_code().unwrap();
    assert!(shell.shows_text(&code));
    assert!(shell.shows_text("Nobody has joined yet."));
    shell.click_text("Copy both");
    assert!(shell.shows_text("Copied"));

    let mut alex = App::new("boxes-host", "Alex", Some(&service));
    let guest = alex.join(code_of(&shell));
    let mut both = Hosted {
        service,
        shell,
        alex,
        guest,
    };
    both.until("the request", |shell, _, guest| {
        shell.shows_text("Alex wants to join Workshop")
            && matches!(guest.stage(), Stage::Waiting { .. })
    });
    let Stage::Waiting { code, .. } = both.guest.stage() else {
        panic!("no request");
    };
    let code = format!("Request code {}", code.as_str());
    assert!(both.shell.shows_text(&code));
    assert!(says(
        &both.shell,
        "before sharing Workshop. Alex is just a display name"
    ));
    assert!(says(&both.shell, "If you admit this guest"));
    assert_eq!(dumped(&both.shell, "role=ViewOnly"), 1);
    assert!(says(&both.shell, "Alex can orbit"));
    both.shell.click_text("Edit shared branches");
    assert!(says(&both.shell, "Alex can edit and merge"));
    answer(&mut both, "Admit Alex");
    assert!(!both.shell.shows_text("Alex wants to join Workshop"));
    both.until("the project", |_, _, guest| guest.has_arrived());
    assert_eq!(both.alex.project().access(), Access::Edit);

    let connected = "Edit shared branches, connected, request code";
    assert!(says(&both.shell, connected));
    both.shell.click_text("Change access");
    both.shell.click_text("View only");
    both.until("the access", |_, alex, _| {
        alex.project().access() == Access::View
    });
    both.shell.click_text("Remove");
    assert!(says(&both.shell, "Removed, request code"));
    both.shell.click_text("Replace code");
    assert!(both.shell.shows_text(&both.shell.session_code().unwrap()));
    both.shell.click_text("End session");
    assert!(both.shell.shows_text("Start session"));
    assert_eq!(dumped(&both.shell, "hosting runs=true"), 0);
}

#[test]
fn a_known_user_id_is_let_in_only_once_the_host_said_who_it_is() {
    let mut both = Hosted::joined("boxes-again", "view");
    both.shell.msg("removeguest:0");
    both.guest = both.alex.join(code_of(&both.shell));
    let again = "Alex wants to join Workshop";
    both.until("the request", |shell, _, _| shell.shows_text(again));
    assert!(!says(&both.shell, "with the same user id"));
    both.until("the buttons", |shell, _, _| {
        dumped(shell, "ready=true") == 1
    });
    both.shell.settle_requests_for(LONG);
    both.shell.double_click_text("Admit Alex");
    assert!(both.shell.shows_text(again));
    let warning = "Someone named Alex was in this project with the same user ID";
    assert!(says(&both.shell, warning));
    assert_eq!(both.shell.file_banner(), None);
    // A second click right after the first one reads nothing.
    both.shell.click_text("Yes, admit Alex");
    both.shell.click_text("Decline");
    assert!(both.shell.shows_text(again));
    both.shell.settle_requests_for(Duration::ZERO);
    answer(&mut both, "Yes, admit Alex");
    assert!(!both.shell.shows_text(again));
    both.until("the guest", |shell, _, _| {
        dumped(shell, "connected=true removed=false") == 1
    });
}

#[test]
fn requests_show_one_after_the_other_and_block_nothing() {
    let mut both = Hosted::new("boxes-two");
    let _kim = kim_asks(&mut both, "boxes-two");
    both.shell.click_text("Edit own branch");
    both.shell.click_text("Next request");
    assert!(both.shell.shows_text("Kim wants to join Workshop"));
    // What was chosen for one person never holds for the next.
    assert_eq!(dumped(&both.shell, "role=ViewOnly"), 1);
    // The page goes on, and Esc answers nothing.
    let entries = both.shell.log_len();
    both.shell.msg("newdoc");
    assert!(both.shell.log_len() > entries);
    both.shell.key("Escape");
    assert!(both.shell.shows_text("Kim wants to join Workshop"));
    answer(&mut both, "Decline");
    assert!(both.shell.shows_text("Alex wants to join Workshop"));
    assert!(!both.shell.shows_text("1 of 2"));
}

#[test]
fn a_press_meant_for_one_request_never_answers_the_next() {
    let mut both = Hosted::new("boxes-next");
    let _kim = kim_asks(&mut both, "boxes-next");
    both.until("the buttons", |shell, _, _| {
        dumped(shell, "ready=true") == 1
    });
    both.shell.settle_requests_for(LONG);
    both.shell.double_click_text("Admit Alex");
    assert!(both.shell.shows_text("Kim wants to join Workshop"));
    both.shell.click_text("Admit Kim");
    both.shell.click_text("Decline");
    assert!(both.shell.shows_text("Kim wants to join Workshop"));
    assert_eq!(dumped(&both.shell, "session: person "), 1);
}

#[test]
fn a_press_held_until_the_next_request_shows_answers_nothing() {
    let mut both = Hosted::new("boxes-held");
    let (kim, mut other) = kim_asks(&mut both, "boxes-held");
    both.until("the buttons", |shell, _, _| {
        dumped(shell, "ready=true") == 1
    });
    let Hosted {
        service: _service,
        shell,
        alex: _alex,
        guest,
    } = both;
    let mut guest = Some(guest);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    shell_holds(shell, "Admit Alex", |shell| {
        // Alex gives up.
        guest.take();
        other.pump(&kim.device, None);
        shell.poll();
        assert!(std::time::Instant::now() < end, "Alex never went");
        std::thread::sleep(std::time::Duration::from_millis(5));
        !shell.shows_text("Kim wants to join Workshop") || dumped(shell, "ready=true") == 0
    });
}

/// Holds the button on `label` while `goes_on`, after which Kim's request has no answer.
fn shell_holds(
    mut shell: ShellHarness,
    label: &str,
    goes_on: impl FnMut(&mut ShellHarness) -> bool,
) {
    shell.hold_text(label, goes_on);
    assert!(shell.shows_text("Kim wants to join Workshop"));
    assert_eq!(dumped(&shell, "person "), 0);
}

#[test]
fn a_request_folds_to_its_title_line_on_a_phone_until_somebody_else_asks() {
    let mut both = Hosted::new("boxes-fold");
    let title = "Alex wants to join Workshop";
    both.shell.resize(PHONE.width, PHONE.height);
    both.shell.msg("opendoc:0");
    assert!(both.shell.shows_text("Decline"));
    both.shell.click_text(title);
    assert!(!both.shell.shows_text("Decline"));
    fits(&both.shell, "folded");
    // It covers neither the view cube nor what floats at the bottom.
    let line = both.shell.text_bounds(title).unwrap();
    assert!(
        line.x + line.width < PHONE.width - 100.0,
        "beside the cube: {line:?}"
    );
    assert!(line.y + line.height < PHONE.height / 2.0, "{line:?}");
    both.shell.click_text(title);
    assert!(both.shell.shows_text("Decline"));
    both.shell.click_text(title);
    let _kim = kim_asks(&mut both, "boxes-fold");
    assert!(both.shell.shows_text("Decline"));
    // A window with room for it always shows all of it.
    both.shell.click_text(title);
    both.shell.resize(1440.0, 900.0);
    assert!(both.shell.shows_text("Decline"));
}

#[test]
fn a_viewer_finds_what_writes_greyed_on_the_page_of_the_project() {
    let mut both = Joining::joined("boxes-viewer-page", "Shop", Access::View);
    both.shell.click_text("+ New folder");
    both.shell.click_text("+ New document");
    assert!(!both.shell.shows_text("Assembly"));
    both.shell.right_click_text("Plate");
    let texts = both.shell.texts();
    let greyed = texts.iter().filter(|text| *text == "View only access");
    assert!(greyed.count() >= 2, "{texts:?}");
    both.shell.click_text("Delete");
    assert_eq!(both.shell.delete_question(), None);
    both.shell.key("Escape");
    let who = both.host.participants()[0].id;
    both.host.set_access(who, Access::Edit);
    both.until("the access", |shell, _, _| {
        dumped(shell, "access Edit") == 1
    });
    both.shell.right_click_text("Plate");
    assert!(!both.shell.shows_text("View only access"));
    both.shell.click_text("Delete");
    assert!(both.shell.delete_question().is_some());
}

#[test]
fn a_viewer_changes_neither_the_description_nor_the_tags_and_duplicates_nothing() {
    let mut both = Joining::joined("boxes-viewer-info", "Shop", Access::View);
    let entries = both.shell.log_len();
    for label in ["Add description", "+ Add tag"] {
        both.shell.click_text(label);
        assert!(both.shell.shows_text(label), "{label} opened a field");
    }
    for name in ["editdescription", "draft:Pump", "submitdraft"] {
        both.shell.msg(name);
    }
    assert!(!says(&both.shell, "Pump"));
    both.shell.right_click_text("Plate");
    both.shell.click_text("Duplicate");
    assert!(!says(&both.shell, "Plate copy"));
    assert_eq!(both.shell.log_len(), entries);
}

#[cfg(unix)]
fn allow(folder: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(unix)]
#[test]
fn cancel_while_a_session_starts_starts_none() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    let folder = shell.projects_dir().join("Workshop");
    shell.msg("invite");
    shell.msg("boxtype:name:Robin");
    // What the folder holds can't be found out, so it does not start yet.
    allow(&folder, 0o500);
    shell.click_text("Start session");
    let waits = shell.shows_text("Starting\u{2026}");
    shell.click_text("Cancel");
    allow(&folder, 0o700);
    assert!(waits);
    for _ in 0..40 {
        shell.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    shell.msg("invite");
    assert!(shell.shows_text("Start session"));
    assert_eq!(dumped(&shell, "hosting"), 0);
}

#[test]
fn the_box_of_a_project_that_is_gone_closes() {
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg("invite");
    shell.poll();
    assert_eq!(dumped(&shell, "box session"), 1);
    let folder = shell.projects_dir().join("Workshop");
    std::fs::rename(&folder, folder.with_file_name("Garage")).unwrap();
    shell.poll();
    assert_eq!(dumped(&shell, "box"), 0);
}

#[test]
fn settings_that_do_not_read_say_so_until_others_are_saved() {
    let mut shell = Hosted::workshop(&Here::start());
    let file = storage::layout::connection_path(shell.projects_dir());
    std::fs::write(&file, "damaged").unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("connection");
    let unread = "Your saved connection settings could not be read";
    assert!(says(&shell, unread));
    shell.click_text("Save");
    shell.msg("connection");
    assert!(!says(&shell, unread));
}

#[test]
fn unreadable_settings_leave_discovery_off_until_the_user_chooses_again() {
    // Unlike the harness's usual debug sessions this one doesn't force local discovery off.
    let root = std::env::temp_dir().join(format!("cadara-settings-{}", uuid::Uuid::new_v4()));
    let file = storage::layout::connection_path(&root);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "damaged").unwrap();
    let mut shell = ShellHarness::on_projects(&root);
    shell.resize(1440.0, 900.0);
    shell.msg("connection");
    assert!(says(
        &shell,
        "Your saved connection settings could not be read"
    ));
    assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
    shell.click_text("Save");
    assert_eq!(dumped(&shell, "box"), 0);
    let saved = Settings::stored(&root).unwrap();
    assert!(saved.service.is_none() && saved.relay.is_none());
    assert!(!saved.local_network);
}

#[cfg(unix)]
#[test]
fn a_project_that_can_not_be_stored_says_so_in_the_join_box() {
    let mut both = Joining::new("boxes-no-room");
    both.shell.msg("join");
    let root = both.shell.projects_dir().to_path_buf();
    allow(&root, 0o500);
    both.admit("Shop", Access::View);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(40);
    while !says(&both.shell, "Joining Shop failed.") && std::time::Instant::now() < end {
        both.robin.pump_host(&mut both.host);
        both.shell.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let said = says(&both.shell, "Joining Shop failed.");
    allow(&root, 0o700);
    assert!(said, "{:?}", both.shell.file_banner());
    assert_eq!(dumped(&both.shell, "box join"), 1);
}

#[test]
fn an_open_box_keeps_keys_from_the_page_and_esc_closes_it() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.msg("opendoc:0");
    shell.workspace_msg("addparam:width=10");
    let changed = shell.log_len();
    let tab = shell.tab_kind();
    for open in ["invite", "join", "connection"] {
        shell.msg(open);
        let entries = shell.log_len();
        shell.command_key("z");
        assert_eq!(shell.log_len(), entries, "{open}");
        assert_eq!(dumped(&shell, "box "), 1, "{open}");
        shell.key("Escape");
        assert_eq!(dumped(&shell, "box "), 0, "{open}");
        assert_eq!(shell.tab_kind(), tab, "{open}");
    }
    assert_eq!(shell.log_len(), changed);
    shell.command_key("z");
    assert_ne!(shell.log_len(), changed, "the key works without a box");
    // The settings go back to the box they were opened from.
    shell.msg("invite");
    shell.click_text("Connection settings\u{2026}");
    assert_eq!(dumped(&shell, "box settings"), 1);
    shell.key("Escape");
    assert_eq!(dumped(&shell, "box session"), 1);
}

#[test]
fn esc_in_a_box_leaves_the_filter_behind_it() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.resize(1440.0, 900.0);
    shell.msg("newdoc");
    shell.msg("home");
    shell.msg("filter:nothing");
    let filtered = shell.texts();
    for open in ["invite", "join"] {
        shell.msg(open);
        shell.ui_key("Escape");
        assert_eq!(dumped(&shell, "box "), 0, "{open}");
        assert_eq!(shell.texts(), filtered, "{open}");
    }
    shell.ui_key("Escape");
    assert_ne!(shell.texts(), filtered, "Esc clears the filter");
}

#[test]
fn tab_stays_in_an_open_box() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.resize(1440.0, 900.0);
    shell.msg("opendoc:0");
    for open in ["invite", "join", "connection"] {
        shell.msg(open);
        let mut rings = Vec::new();
        for _ in 0..12 {
            shell.ui_key("Tab");
            rings.extend(shell.ui_ring());
        }
        assert!(!rings.is_empty(), "{open} shows no ring");
        for page in ["Undo", "Redo", "Sketch", "Extrude", "Invite"] {
            assert!(!rings.iter().any(|ring| ring == page), "{open}: {rings:?}");
        }
        assert_eq!(dumped(&shell, "box "), 1, "{open}");
        shell.key("Escape");
        assert_eq!(dumped(&shell, "box "), 0, "{open}");
    }
}

#[test]
fn the_privacy_notice_is_only_for_the_hinagata_signaling_service() {
    let mut shell = ShellHarness::new();
    shell.resize(PHONE.width, PHONE.height);
    shell.msg("connection");
    shell.msg("boxtype:service:wss://SIGNAL.hinagata.app:443/");
    assert!(says(&shell, "so both see your IP address"));
    assert!(says(&shell, "Cloudflare may log"));
    assert!(says(&shell, "doesn't keep connection history"));
    assert!(says(&shell, "never receives your project"));
    assert!(says(&shell, "encrypted edit IDs and delivery receipts"));
    fits(&shell, "Connection settings");
    shell.msg("boxtype:service:wss://signal.hinagata.app/#example");
    assert!(says(&shell, "Cloudflare may log"));
    // Without a server nobody sees the code.
    shell.msg("boxtype:service:");
    assert!(!says(&shell, "session code"));
    assert!(!says(&shell, "delivery receipts"));
    for address in [
        "ws://127.0.0.1",
        "ws://signal.hinagata.app",
        "wss://signal.hinagata.app.example.com",
        "wss://signal.hinagata.app:8443",
        "wss://signal.hinagata.app/other",
        "wss://signal.hinagata.app?other",
        "wss://meet.example.com/#wss://signal.hinagata.app",
    ] {
        shell.msg(&format!("boxtype:service:{address}"));
        assert!(!says(&shell, "Cloudflare"), "{address}");
        assert!(says(&shell, "the first half of the session code"));
        assert!(says(&shell, "encrypted edit IDs and delivery receipts"));
    }
}

/// What the Join box says of Hinagata's server, which passes no project on.
const SAME_NETWORK: &str = "Usually only works when both devices are on the same network.";
/// The same in the Invite box.
const GUESTS_NETWORK: &str = "Guests usually need to be on the same network as you.";

/// Neither for another service nor with a relay, which carries what can't go directly.
#[test]
fn only_hinagatas_server_without_a_relay_needs_everybody_on_one_network() {
    let explained = "To stay free, Hinagata's server only helps your devices find each other";
    let mut shell = Hosted::workshop(&Here::start());
    shell.resize(PHONE.width, PHONE.height);
    for (service, relay, says_so) in [
        (HINAGATAS, "", true),
        (HINAGATAS, "turn:relay.example.com:me:secret", false),
        ("wss://meet.example.com", "", false),
        ("", "", false),
    ] {
        shell.msg(&format!("signaling:{service}"));
        shell.msg(&format!("relay:{relay}"));
        for (open, text) in [("invite", GUESTS_NETWORK), ("join", SAME_NETWORK)] {
            shell.msg(open);
            assert_eq!(shell.shows_text(text), says_so, "{open} {service} {relay}");
            fits(&shell, open);
            shell.key("Escape");
        }
        shell.msg("connection");
        assert_eq!(says(&shell, explained), says_so, "{service} {relay}");
        fits(&shell, "Connection settings");
        shell.key("Escape");
    }

    // The boxes follow the address in their fields.
    shell.msg("connection");
    shell.msg("boxtype:service:wss://signal.hinagata.app");
    assert!(says(&shell, explained));
    shell.msg("boxtype:relay:turn:relay.example.com");
    assert!(!says(&shell, explained));
    shell.key("Escape");
    shell.msg("join");
    shell.msg("boxtype:code:4K7P_WQ2M,_signaling_service_wss://signal.hinagata.app/");
    assert!(shell.shows_text(SAME_NETWORK));
}

const HINAGATAS: &str = "wss://signal.hinagata.app/";
const OTHERS_SEE: &str = "What others can see";
/// The start of what only shows below the link, in the box of a guest and of a host.
const REST: [(&str, &str); 2] = [
    (
        "join",
        "Asking to join shares your display name and user ID",
    ),
    ("invite", "Everyone you admit gets every branch"),
];
const SIZES: [(f32, f32); 2] = [(1440.0, 900.0), (390.0, 844.0)];

#[test]
fn what_others_can_see_opens_and_closes_by_mouse_touch_and_keyboard() {
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg(&format!("signaling:{HINAGATAS}"));
    for (width, height) in SIZES {
        shell.resize(width, height);
        for (open, rest) in REST {
            let at = format!("{open} at {width}x{height}");
            shell.msg(open);
            assert!(!says(&shell, rest), "{at} starts closed");
            for shows in [true, false] {
                shell.click_text(OTHERS_SEE);
                assert_eq!(says(&shell, rest), shows, "{at} by mouse");
            }
            for shows in [true, false] {
                shell.tap_at(shell.text_bounds(OTHERS_SEE).unwrap().center());
                assert_eq!(says(&shell, rest), shows, "{at} by touch");
            }
            let reached = (0..12).any(|_| {
                shell.ui_key("Tab");
                shell.ui_ring().as_deref() == Some(OTHERS_SEE)
            });
            assert!(reached, "{at}: Tab never reaches the link");
            for (key, shows) in [("Enter", true), ("Space", false), ("Space", true)] {
                shell.ui_key(key);
                assert_eq!(says(&shell, rest), shows, "{at} by {key}");
                assert_eq!(shell.ui_ring().as_deref(), Some(OTHERS_SEE), "{at}");
            }
            assert_eq!(dumped(&shell, "box "), 1, "{at}");
            // The next time it is closed again.
            shell.key("Escape");
            shell.msg(open);
            assert!(!says(&shell, rest), "{at} opens closed again");
            shell.key("Escape");
        }
    }
}

#[test]
fn the_closed_boxes_need_no_scrolling_on_a_phone() {
    let mut shell = Hosted::workshop(&Here::start());
    for (width, height) in SIZES {
        shell.resize(width, height);
        for service in [HINAGATAS, "wss://meet.example.com", ""] {
            for nearby in ["off", "on"] {
                shell.msg(&format!("signaling:{service}"));
                shell.msg(&format!("localnetwork:{nearby}"));
                for (open, _) in REST {
                    let at = format!("{open} over {service}, nearby {nearby}, {width}x{height}");
                    shell.msg(open);
                    let link = shell.text_bounds(OTHERS_SEE).unwrap().center();
                    let scrolls = shell.scrollers();
                    let scrolls = scrolls.iter().any(|scrolls| scrolls.contains(link));
                    assert!(!scrolls, "{at}");
                    fits_at(&shell, &at, width);
                    shell.key("Escape");
                }
            }
        }
    }
}

#[test]
fn the_boxes_say_in_sight_who_gets_the_name_and_the_ip_address() {
    let mut shell = Hosted::workshop(&Here::start());
    for (service, sees) in [
        (
            HINAGATAS,
            "Hinagata's server and Cloudflare see your IP address, and",
        ),
        (
            "wss://meet.example.com",
            "The session server sees your IP address, and",
        ),
        ("", ""),
    ] {
        shell.msg(&format!("signaling:{service}"));
        for (open, name, admitted) in [
            ("join", "The host sees your name", "once you're admitted."),
            ("invite", "sees your name.", "once you admit them."),
        ] {
            shell.msg(open);
            assert!(says(&shell, name), "{open} {service}");
            let texts = shell.texts();
            let mut lines = texts.iter().filter(|text| text.ends_with(admitted));
            let line = lines.next().expect("the box says it");
            assert!(line.starts_with(sees), "{open} {service}: {line}");
            assert_eq!(line.contains("server"), !service.is_empty(), "{line}");
            shell.key("Escape");
        }
    }
}

#[test]
fn what_left_the_sight_of_the_boxes_is_behind_the_link() {
    let mut shell = Hosted::workshop(&Here::start());
    let of_hinagata = [
        "so both see your IP address",
        "Cloudflare may log connection details",
        "first half of the session code",
        "doesn't keep connection history",
        "never receives your project",
        "encrypted edit IDs and delivery receipts",
    ];
    let of_others = [
        "The session server sees your IP address and the first half of the session code",
        "encrypted edit IDs and delivery receipts",
    ];
    let of_guests = [
        "your display name and user ID with the host",
        "shows you their name",
        "every branch, full history, and all available attachments",
        "the host chooses what you can edit",
        "Everyone sees your name and open drafts",
        "history keeps your name on your changes",
        "you and the host may see each other's IP addresses",
    ];
    let of_hosts = [
        "every branch, full history, and all available attachments",
        "sees your open drafts",
        "Even viewers can keep their copy after you remove them or end the session",
    ];
    for (service, of_server) in [
        (HINAGATAS, &of_hinagata[..]),
        ("wss://meet.example.com", &of_others[..]),
        ("", &[]),
    ] {
        shell.msg(&format!("signaling:{service}"));
        for (open, of_people) in [("join", &of_guests[..]), ("invite", &of_hosts[..])] {
            shell.msg(open);
            shell.click_text(OTHERS_SEE);
            for fact in of_server.iter().chain(of_people) {
                assert!(says(&shell, fact), "{open} over {service}: {fact}");
            }
            assert_eq!(says(&shell, "first half"), !service.is_empty());
            assert_eq!(says(&shell, "Cloudflare"), service == HINAGATAS);
            shell.key("Escape");
        }
    }
}

#[test]
fn devices_that_could_not_connect_read_what_helps_in_place_of_the_network_hint() {
    let mut shell = Hosted::workshop(&Here::start());
    let free = "Your devices are probably on different networks. Use the same network, or set up a relay in Connection settings.";
    let other = "Try another network, or set up a relay in Connection settings.";
    for (width, height) in SIZES {
        shell.resize(width, height);
        for (service, help) in [(HINAGATAS, free), ("wss://meet.example.com", other)] {
            shell.msg(&format!("signaling:{service}"));
            for (host, called) in [(":Robin", "Robin"), ("", "the host")] {
                shell.msg("join");
                assert_eq!(shell.shows_text(SAME_NETWORK), service == HINAGATAS);
                shell.msg(&format!("noway{host}"));
                let why = format!("Couldn't connect to {called}. {help}");
                assert!(shell.shows_text(&why), "{:#?}", shell.texts());
                assert!(!shell.shows_text(SAME_NETWORK));
                fits_at(&shell, "the error", width);
                // What it names is one press away.
                shell.click_text("Connection settings\u{2026}");
                assert_eq!(dumped(&shell, "box settings"), 1);
                shell.key("Escape");
                shell.key("Escape");
            }
        }
    }
    shell.msg("relay:turn:relay.example.com:me:secret");
    shell.msg("join");
    shell.msg("noway:Robin");
    assert!(says(
        &shell,
        "Couldn't connect to Robin, even through the relay."
    ));
}

#[test]
fn the_join_box_follows_the_service_of_the_host() {
    let mut shell = ShellHarness::new();
    shell.resize(PHONE.width, PHONE.height);
    shell.msg("signaling:");
    shell.msg("join");
    assert!(!says(&shell, "Cloudflare"));
    shell.msg("boxtype:code:4K7P_WQ2M,_signaling_service_wss://signal.hinagata.app/#example");
    assert!(says(&shell, "Hinagata's server and Cloudflare"));
    assert!(says(
        &shell,
        "This address applies only to this session. Your saved settings won't change."
    ));
    fits(&shell, "Join");
    shell.key("Escape");
    shell.msg("signaling:wss://signal.hinagata.app");
    shell.msg("join");
    assert!(says(&shell, "Hinagata's server and Cloudflare"));
    assert!(!says(&shell, "signaling"));
    assert!(!says(&shell, "Connection settings"));
    assert!(!shell.shows_text(HOSTS_SERVICE));
    shell.click_text("Advanced");
    assert!(shell.shows_text(HOSTS_SERVICE));
    assert!(says(&shell, "Connection settings"));
    assert!(says(&shell, "Hinagata's server and Cloudflare"));
    for other in ["wss://meet.example.com", "invalid"] {
        shell.msg(&format!("boxtype:hostservice:{other}"));
        assert!(!says(&shell, "Cloudflare"), "{other}");
        assert!(!shell.shows_text(SAME_NETWORK), "{other}");
        assert!(says(&shell, "The session server sees your IP address"));
    }
    shell.msg("boxtype:hostservice:");
    assert!(says(&shell, "Hinagata's server and Cloudflare"));
}

#[test]
fn the_connection_settings_are_checked_and_kept() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    let root = shell.projects_dir().to_path_buf();
    shell.msg("connection");
    shell.msg("boxtype:service:example.com");
    shell.click_text("Save");
    assert!(shell.shows_text(
        "Use a server address like wss://meet.example.com without a username or password."
    ));
    shell.msg("boxtype:service:wss://meet.example.com");
    shell.msg("boxtype:relay:relay.example.com");
    shell.click_text("Save");
    assert!(shell.shows_text("Use your relay's address, like turn:relay.example.com:3478 or turns:relay.example.com:5349. Enter the username and password separately."));
    shell.msg("boxtype:relay:turn:relay.example.com:3478");
    shell.msg("boxtype:relayuser:me");
    shell.msg("boxtype:relaypassword:hidden words");
    assert!(!says(&shell, "hidden words"));
    shell.click_text("Save");
    assert_eq!(dumped(&shell, "box"), 0);
    let kept = Settings::stored(&root).unwrap();
    let address = kept.service.unwrap();
    assert_eq!(address.as_str(), "wss://meet.example.com/");
    let relay = kept.relay.unwrap();
    assert_eq!(relay.address(), "turn:relay.example.com:3478");
    assert_eq!((relay.user(), relay.password()), ("me", "hidden words"));
    // An empty address is none.
    shell.msg("connection");
    shell.msg("boxtype:service:");
    shell.msg("boxtype:relay:");
    shell.click_text("Save");
    let kept = Settings::stored(&root).unwrap();
    assert_eq!((kept.service, kept.relay), (None, None));
    shell.msg("invite");
    assert!(says(
        &shell,
        "enter a server address in Connection settings"
    ));
}

/// A service on this device that nobody runs.
const NOBODY: &str = "ws://127.0.0.1:9";

#[test]
fn a_host_nobody_nearby_finds_does_not_read_that_they_can_join() {
    // Without the local network, as in a browser.
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg(&format!("signaling:{NOBODY}"));
    shell.msg("invite");
    shell.msg("boxtype:name:Robin");
    shell.click_text("Start session");
    until(
        &mut shell,
        "the answer",
        || (),
        |shell| dumped(shell, "service Internet Unreachable") == 1,
    );
    assert!(says(&shell, "Nobody can join or reconnect while we retry."));
    assert!(!says(&shell, "local network"), "{:#?}", shell.texts());
}

#[test]
fn the_browser_explains_when_to_enter_a_relay_password_again() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("connection");
    assert!(!says(&shell, "keeps the password in memory"));
    shell.msg("browserboxes");
    assert!(says(&shell, "Enter it here again after a reload"));
    shell.msg("boxtype:relay:turn:relay.example");
    shell.msg("boxtype:relayuser:alex");
    shell.msg("boxtype:relaypassword:fictional");
    assert!(!says(&shell, "fictional"));
    shell.click_text("Save");
    assert_eq!(dumped(&shell, "box"), 0);
    shell.msg("connection");
    shell.msg("boxtype:relay:turn:another.example");
    shell.click_text("Save");
    assert!(says(&shell, "Enter the relay password or clear"));
    shell.msg("boxtype:relay:");
    shell.click_text("Save");
    assert_eq!(dumped(&shell, "box"), 0);
}

#[test]
fn a_browser_offers_no_way_over_the_local_network() {
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg("signaling:");
    // No session runs or is looked for here, so nothing is announced.
    shell.msg("localnetwork:on");
    shell.msg("join");
    assert!(says(&shell, "On your local network, IP addresses may"));
    shell.key("Escape");
    shell.msg("invite");
    assert!(says(
        &shell,
        "Only people on your local network can connect"
    ));
    shell.msg("browserboxes");
    assert!(says(&shell, "Use the same address on both devices."));
    shell.msg("connection");
    assert!(!says(&shell, "local network"), "{:#?}", shell.texts());
}

#[test]
fn a_host_in_a_browser_reads_to_keep_the_page_open() {
    let keep = "Keep this page open.";
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.msg("invite");
    assert!(!says(&shell, keep), "the desktop app has no page");
    shell.msg("browserboxes");
    assert!(says(&shell, keep));
    shell.msg("boxtype:name:Robin");
    shell.click_text("Start session");
    until(&mut shell, "the service", || (), is_reached);
    assert!(shell.shows_text("Session for Workshop") && says(&shell, keep));
}

#[test]
fn a_code_goes_with_the_signaling_service_of_its_host() {
    let service = Here::start();
    let address = service.address();
    let address = address.as_str().trim_end_matches('/');
    let mut host = Hosted::workshop(&service);
    host.msg("invite");
    host.msg("boxtype:name:Kim");
    host.click_text("Start session");
    until(&mut host, "the service", || (), is_reached);
    assert!(host.shows_text("Session server") && host.shows_text(address));
    let code = host.session_code().unwrap();
    assert!(host.shows_text(&code), "the code stands alone");
    let invitation = host.session_invitation().unwrap();
    assert_eq!(invitation, format!("{code}, signaling service {address}"));
    host.click_text("Copy both");
    assert!(host.shows_text("Copied"));
}

#[test]
fn a_guest_joins_over_the_service_of_the_host_and_keeps_their_own() {
    let mut both = Joining::new("boxes-own-service");
    let address = both.service.address();
    let address = address.as_str().trim_end_matches('/');
    let own = format!("signaling:{NOBODY}");
    both.shell.msg(&own);
    pastes(&mut both);
    assert!(both.shell.shows_text(HOSTS_SERVICE));
    let code = signs(both.host.code().unwrap());
    assert_eq!(both.shell.join_fields(), (code, Some(address.to_owned())));
    asks_robin(&mut both);
    both.shell.click_text("Cancel");
    both.shell.click_text("Connection settings\u{2026}");
    both.shell.click_text("Save");
    let kept = Settings::stored(both.shell.projects_dir()).unwrap();
    assert_eq!(kept.service.unwrap().as_str(), format!("{NOBODY}/"));
}

#[test]
fn a_guest_types_the_signs_of_a_code_one_by_one() {
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg(&format!("signaling:{NOBODY}"));
    shell.msg("join");
    shell.msg("boxtype:name:Alex");
    let types = |shell: &mut ShellHarness, keys: &str| {
        for key in keys.chars() {
            shell.key_in_field("session-code", &key.to_string());
        }
    };
    let holds = |shell: &ShellHarness, code: &str| shell.join_fields().0 == code;
    types(&mut shell, "4k7");
    assert!(holds(&shell, "4K7"));
    for key in ["o", "0", "i", "1"] {
        types(&mut shell, key);
        shell.key_in_field("session-code", "Space");
        assert!(holds(&shell, "4K7"), "{key}");
        types(&mut shell, "p");
        assert!(holds(&shell, "4K7P"));
        shell.key_in_field("session-code", "Backspace");
        assert!(holds(&shell, "4K7"));
    }
    types(&mut shell, "pwq2");

    // Only Enter answers before the code is whole.
    let short = "Enter all 8 characters";
    shell.click_text("Request to join");
    assert!(!says(&shell, short));
    shell.key_in_field("session-code", "Enter");
    assert!(says(&shell, short));
    types(&mut shell, "ma");
    assert!(holds(&shell, "4K7PWQ2M") && !says(&shell, short));
    shell.msg("boxtype:name:");
    shell.click_text("Request to join");
    assert!(shell.shows_text("Session code"), "asked without a name");
    shell.msg("boxtype:name:Alex");
    shell.click_text("Request to join");
    assert!(!shell.shows_text("Session code"));
}

const HOSTS_SERVICE: &str = "Host's server address";

#[test]
fn a_host_with_the_service_of_the_build_names_none() {
    let mut shell = Hosted::workshop(&Here::start());
    shell.msg("signaling:");
    shell.msg("invite");
    shell.msg("boxtype:name:Robin");
    shell.click_text("Start session");
    assert!(shell.shows_text("Copy code"), "{:#?}", shell.texts());
    assert!(!shell.shows_text("Session server"));
    assert_eq!(shell.session_invitation(), shell.session_code());
    shell.click_text("Copy code");
    let first = shell.delay_code_copy();
    shell.click_text("Replace code");
    first(&mut shell, true);
    assert!(shell.shows_text("Copy code"));
    assert!(!shell.shows_text("Copied"));
    shell.click_text("Copy code");
    let current = shell.delay_code_copy();
    current(&mut shell, true);
    assert!(shell.shows_text("Copied"));
}

#[test]
fn a_guest_types_the_service_of_a_host_who_reads_it_out() {
    let mut both = Joining::new("boxes-typed-service");
    let address = both.service.address();
    let address = address.as_str().trim_end_matches('/').to_owned();
    let code = signs(both.host.code().unwrap());
    both.shell.msg("canceljoin");
    both.shell.msg("signaling:");
    both.shell.msg("join");
    both.shell.msg(&format!("boxtype:code:{code}"));
    assert!(!both.shell.shows_text(HOSTS_SERVICE));
    assert!(says(
        &both.shell,
        "enter a server address in Connection settings"
    ));
    both.shell.click_text("Use a different server");
    assert!(both.shell.shows_text(HOSTS_SERVICE));
    assert!(!both.shell.shows_text("Use a different server"));
    assert_eq!(both.shell.join_fields(), (code, Some(String::new())));

    both.shell.msg("boxtype:hostservice:meet.example");
    both.shell.click_text("Request to join");
    assert!(says(
        &both.shell,
        "Use a server address like wss://meet.example.com"
    ));
    both.shell.msg(&format!("boxtype:hostservice:{address}"));
    assert!(!says(
        &both.shell,
        "enter a server address in Connection settings"
    ));
    asks_robin(&mut both);

    // The next session is one of another host.
    both.shell.msg("canceljoin");
    both.shell.msg("join");
    assert_eq!(both.shell.join_fields(), (String::new(), None));
}

#[test]
fn a_service_of_the_host_that_cannot_be_reached_is_named() {
    let mut both = Joining::new("boxes-lost-service");
    both.shell.msg("canceljoin");
    both.shell.msg("join");
    both.shell.msg(&format!(
        "boxtype:code:4K7P_WQ2M,_signaling_service_{NOBODY}"
    ));
    assert_eq!(both.shell.join_fields().0, "4K7PWQ2M", "a space is fine");
    both.shell.click_text("Request to join");
    let why = format!("Can't reach the host's server ({NOBODY}).");
    both.until("the answer", |shell, _, _| says(shell, &why));
}

/// Presses `Request to join` until Robin is asked, again when a busy machine breaks a join.
fn asks_robin<S>(both: &mut Joining<S>) {
    let (press, waits) = ("Request to join", "Waiting for Robin to let you in");
    for _ in 0..5 {
        both.shell.click_text(press);
        both.until("the request", |shell, _, _| {
            shell.shows_text(waits) || shell.shows_text(press)
        });
        if both.shell.shows_text(waits) {
            return;
        }
    }
    panic!("no request: {:#?}", both.shell.texts());
}

/// Opens the Join box again with what Robin copied for a guest, and returns that.
fn pastes(both: &mut Joining) -> String {
    let address = both.service.address();
    let address = address.as_str().trim_end_matches('/');
    let code = both.host.code().unwrap().text();
    let invitation = format!("{code}, signaling service {address}");
    both.shell.msg("canceljoin");
    both.shell.msg("join");
    let typed = invitation.replace(' ', "_");
    both.shell.msg(&format!("boxtype:code:{typed}"));
    invitation
}

fn join_nearby(mut both: Joining<()>) {
    assert_eq!(both.robin.device.settings.service, None);
    assert_eq!(both.shell.session_device().settings.service, None);
    let code = signs(both.host.code().unwrap());
    both.shell.msg("join");
    both.shell.msg(&format!("boxtype:code:{code}"));
    both.shell.msg("boxtype:name:Alex");
    assert_eq!(both.shell.join_fields(), (code, None));
    asks_robin(&mut both);
    both.admit("Workshop", Access::Edit);
    both.until("the project", |shell, _, _| {
        dumped(shell, "arrived=true") == 1
    });
    both.shell.msg("opendoc:0");
    assert_eq!(both.shell.shown_document().as_deref(), Some("Plate"));
}

#[test]
fn a_guest_on_the_local_network_joins_without_the_service_of_the_host() {
    let mut both = Joining::nearby("boxes-nearby");
    both.shell
        .session_device()
        .discover_for_test(&both.robin.device);
    join_nearby(both);
}

#[test]
fn a_guest_finds_the_host_by_multicast_and_opens_the_project() {
    // The machines of GitHub may have no multicast.
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        eprintln!("Skipped, since it needs multicast.");
        return;
    }
    join_nearby(Joining::nearby("boxes-multicast"));
}

#[test]
fn a_window_that_lost_the_session_says_so_and_takes_it_back() {
    let mut both = Hosted::joined("boxes-lost", "shared");
    let file = both.shell.projects_dir().join("Workshop/host.state");
    // As another window writes it that took the session over.
    let mut stored = std::fs::read(&file).unwrap();
    stored.push(b'\n');
    std::fs::write(&file, stored).unwrap();
    both.shell.msg("replacecode");
    both.until("the loss", |shell, _, _| {
        dumped(shell, "elsewhere=true") == 1
    });
    let banner = both.shell.file_banner().unwrap_or_default();
    assert!(
        banner.contains("Another Hinagata window took over the session for"),
        "{banner}"
    );
    both.shell.msg("invite");
    assert!(says(&both.shell, "took over this session"));
    both.shell.click_text("Move session here");
    both.until("the guest", |shell, _, _| {
        dumped(shell, "connected=true") == 1
    });
    assert!(both.shell.shows_text(&both.shell.session_code().unwrap()));
}

#[test]
fn a_guest_joins_with_clicks_and_reads_what_they_may_do() {
    for (access, text) in [
        (
            Access::View,
            "You can view Shop. Robin decides who can edit.",
        ),
        (
            Access::Edit,
            "You can edit every shared branch of Shop, including the main branch.",
        ),
    ] {
        let mut both = Joining::new("boxes-guest");
        both.shell.msg("canceljoin");
        let code = both.host.code().unwrap().text();
        both.shell.click_text("Join with a code");
        assert!(says(&both.shell, "chooses what you can edit."));
        assert!(says(&both.shell, "the host may too once you're admitted"));
        both.shell.msg(&format!("boxtype:code:{code}"));
        both.shell.msg("boxtype:name:Alex");
        both.shell.click_text("Request to join");
        both.until("the request", |shell, _, host| {
            shell.shows_text("Waiting for Robin to let you in") && host.requests().len() == 1
        });
        let request = both.host.requests()[0].code.as_str().to_owned();
        assert!(both.shell.shows_text(&format!("Request code {request}")));
        assert!(says(&both.shell, "Once admitted, you and the host"));
        both.admit("Shop", access);
        both.until("the project", |shell, _, _| dumped(shell, "box") == 0);
        assert_eq!(both.shell.file_banner(), Some(text));

        let who = both.host.participants()[0].id;
        let other = if access == Access::View {
            Access::Edit
        } else {
            Access::View
        };
        both.host.set_access(who, other);
        both.until("the notice", |shell, _, _| {
            shell.file_banner().is_some_and(|banner| banner != text)
        });
        both.shell.msg("invite");
        assert!(both.shell.shows_text("Connected to Robin."));
        both.shell.click_text("Disconnect");
        assert!(says(&both.shell, "You are not connected to Robin."));
        both.shell.click_text("Connect");
        both.until("the host", |shell, _, _| {
            shell.shows_text("Connected to Robin.")
        });
        let host = &mut both.host;
        both.robin.lend(|_, local| host.end(local.unwrap()));
        let over = "Robin ended the session of Shop. Your copy stays on this device.";
        both.until("the end", |shell, _, _| shell.file_banner() == Some(over));
    }
}

#[test]
fn a_guest_who_is_not_let_in_reads_why() {
    let mut both = Joining::new("boxes-refused");
    // In the background a notice says it.
    let caller = both.host.requests()[0].caller;
    both.host.decline(caller);
    let declined = "Robin declined your request.";
    both.until("the answer", |shell, _, _| {
        shell.file_banner() == Some(declined)
    });
    both.shell.msg("join");
    assert!(both.shell.shows_text(declined));
    // Closing the box forgets it.
    both.shell.click_text("Cancel");
    both.shell.msg("join");
    both.shell.dismiss_file_banner();
    assert!(!both.shell.shows_text(declined));

    let code = both.host.code().unwrap().text();
    both.host.replace_code();
    let host = &mut both.host;
    both.robin.until_found(host);
    both.shell.msg(&format!("boxtype:code:{code}"));
    both.shell.click_text("Request to join");
    let ended = "No open session matches that code. Check the code and ask the host if the session is still open.";
    both.until("the refusal", |shell, _, _| shell.shows_text(ended));
    assert!(both.host.requests().is_empty());
    assert_eq!(both.shell.file_banner(), None);
}

/// Every text of the window lies in it.
fn fits(shell: &ShellHarness, what: &str) {
    fits_at(shell, what, PHONE.width);
}

fn fits_at(shell: &ShellHarness, what: &str, width: f32) {
    for text in shell.texts() {
        let Some(bounds) = shell.text_bounds(&text) else {
            continue;
        };
        assert!(
            bounds.x >= 0.0 && bounds.x + bounds.width <= width,
            "{what}: {text} at {bounds:?}"
        );
    }
}

#[test]
fn the_menus_of_a_project_and_a_document_open_its_session() {
    let service = Here::start();
    let mut shell = Hosted::workshop(&service);
    shell.msg("opendoc:0");
    shell.msg("title_menu");
    shell.click_text("Invite\u{2026}");
    shell.msg("boxtype:name:Robin");
    shell.click_text("Start session");
    until(&mut shell, "the service", || (), is_reached);
    shell.key("Escape");
    shell.msg("home");
    shell.click_text("Hinagata");
    shell.right_click_text("Workshop");
    shell.click_text("Session\u{2026}");
    assert!(shell.shows_text("Session for Workshop"));
}

#[test]
fn the_boxes_fit_a_phone() {
    let mut page = session_shells::shell(&Here::start());
    page.resize(PHONE.width, PHONE.height);
    assert!(page.shows_text("Join with a code"));
    fits(&page, "Projects page");
    let mut both = Hosted::new("boxes-phone");
    both.shell.msg("home");
    both.shell.resize(PHONE.width, PHONE.height);
    fits(&both.shell, "request");
    answer(&mut both, "Admit Alex");
    both.until("the project", |_, _, guest| guest.has_arrived());
    both.shell.msg("invite");
    both.shell.click_text("Change access");
    fits(&both.shell, "session");
    both.shell.key("Escape");
    for open in ["join", "connection"] {
        both.shell.msg(open);
        fits(&both.shell, open);
        both.shell.key("Escape");
    }
}

#[test]
fn replacing_a_protected_relay_without_a_password_needs_a_choice_for_that_relay() {
    let mut shell = ShellHarness::new();
    shell.resize(PHONE.width, PHONE.height);
    shell.msg("relay:turn:old.example:alex:fictional");
    shell.msg("browserboxes");
    shell.msg("connection");
    let choice = "Use this relay without a password";
    assert!(!says(&shell, choice));
    shell.msg("boxtype:relay:turn:open.example");
    assert!(says(&shell, choice));
    fits(&shell, "passwordless relay");
    shell.click_text(choice);
    shell.msg("boxtype:relay:turn:other.example");
    shell.click_text("Save");
    assert!(says(&shell, "Enter the relay password"));
    shell.click_text(choice);
    shell.msg("boxtype:relaypassword:fictional");
    shell.msg("boxtype:relaypassword:");
    shell.click_text("Save");
    assert!(says(&shell, "Enter the relay password"));
    shell.click_text(choice);
    shell.click_text("Save");
    assert_eq!(dumped(&shell, "box"), 0);
    let relay = Settings::stored(shell.projects_dir())
        .unwrap()
        .relay
        .unwrap();
    assert_eq!(relay.address(), "turn:other.example");
    assert!(relay.password().is_empty());
}

#[test]
fn desktop_still_accepts_an_empty_relay_password() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("relay:turn:old.example:alex:fictional");
    shell.msg("connection");
    shell.msg("boxtype:relaypassword:");
    assert!(!says(&shell, "Use this relay without a password"));
    shell.click_text("Save");
    let relay = Settings::stored(shell.projects_dir())
        .unwrap()
        .relay
        .unwrap();
    assert!(relay.password().is_empty());
}
