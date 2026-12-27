//! A named view saved in a wide window shows the same content inside the free area of a
//! tablet and a phone (`docs/specs/named-views.md` section 1).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The corners of a plate 80 x 50 x 8 mm on the origin, the content the views are compared by.
const PLATE: [[f64; 3]; 8] = [
    [-40.0, -25.0, 0.0],
    [40.0, -25.0, 0.0],
    [-40.0, 25.0, 0.0],
    [40.0, 25.0, 0.0],
    [-40.0, -25.0, 8.0],
    [40.0, -25.0, 8.0],
    [-40.0, 25.0, 8.0],
    [40.0, 25.0, 8.0],
];

/// Lays the window out, then lets the shell run until the view stands still.
fn settle(shell: &mut ShellHarness) {
    shell.lay_out();
    shell.settle();
}

/// The box around the plate's corners on screen.
fn projected(shell: &ShellHarness) -> iced::Rectangle {
    let points: Vec<iced::Point> = PLATE
        .iter()
        .map(|corner| shell.on_screen(*corner))
        .collect();
    let (left, right) = points
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, r), p| (l.min(p.x), r.max(p.x)));
    let (top, bottom) = points
        .iter()
        .fold((f32::MAX, f32::MIN), |(t, b), p| (t.min(p.y), b.max(p.y)));
    iced::Rectangle {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// Where the plate's corners lie on screen.
fn picture(shell: &ShellHarness) -> Vec<iced::Point> {
    PLATE
        .iter()
        .map(|corner| shell.on_screen(*corner))
        .collect()
}

/// How much of the free area the plate spans across and down, and whether it lies inside it.
fn share(shell: &ShellHarness) -> (f32, f32, bool) {
    let plate = projected(shell);
    let free = shell.free_area().expect("the window was laid out");
    let inside = plate.x >= free.x
        && plate.y >= free.y
        && plate.x + plate.width <= free.x + free.width
        && plate.y + plate.height <= free.y + free.height;
    (plate.width / free.width, plate.height / free.height, inside)
}

/// A document made by `kind` in a 1440 x 900 window with the view `Desk` saved from the front at
/// an angle.
fn saved_on_a_desktop(kind: &str) -> (ShellHarness, (f32, f32, bool)) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg(kind);
    settle(&mut shell);
    shell.workspace_msg("view:iso");
    settle(&mut shell);
    let saved = share(&shell);
    shell.workspace_msg("saveview");
    shell.workspace_msg("renameview:View 1=Desk");
    (shell, saved)
}

#[test]
fn a_view_saved_on_a_desktop_shows_its_content_inside_the_free_area_of_a_tablet_and_a_phone() {
    for kind in ["newdoc", "newassembly"] {
        let (mut shell, saved) = saved_on_a_desktop(kind);
        assert!(
            saved.2,
            "{kind}: the plate shows whole when saved: {saved:?}"
        );
        for (width, height) in [(820.0, 1180.0), (390.0, 844.0)] {
            shell.resize(width, height);
            shell.workspace_msg("view:top");
            settle(&mut shell);
            shell.workspace_msg("recallview:Desk");
            settle(&mut shell);
            let now = share(&shell);
            assert!(
                now.2,
                "{kind}, {width} x {height}: the plate lies inside the free area: {now:?}"
            );
            let kept = (now.0 / saved.0).max(now.1 / saved.1);
            assert!(
                (0.8..=1.2).contains(&kept),
                "{kind}, {width} x {height}: the plate keeps its size in the free area, saved {saved:?}, now {now:?}"
            );
        }
    }
}

#[test]
fn a_view_saved_after_dialogs_panned_the_picture_shows_the_whole_model_in_every_window() {
    for kind in ["newdoc", "newassembly"] {
        for orthographic in [false, true] {
            let what = format!("{kind}, orthographic {orthographic}");
            let mut shell = ShellHarness::new();
            shell.resize(1440.0, 900.0);
            shell.msg("newproject:Personal");
            shell.msg(kind);
            settle(&mut shell);
            shell.workspace_msg("view:iso");
            settle(&mut shell);
            if orthographic {
                shell.workspace_msg("projection");
            }
            // The plate stays where it is while the camera looks at a point far right of it.
            shell.shift_lens(0.45, 0.0);
            shell.pan_camera(0.45, 0.0);
            settle(&mut shell);
            assert!(share(&shell).2, "{what}: the plate shows whole when saved");
            let saved = picture(&shell);
            shell.workspace_msg("saveview");
            shell.workspace_msg("renameview:View 1=Desk");
            for (width, height) in [(390.0, 844.0), (820.0, 1180.0), (1000.0, 700.0)] {
                shell.resize(width, height);
                shell.workspace_msg("view:top");
                settle(&mut shell);
                shell.workspace_msg("recallview:Desk");
                settle(&mut shell);
                assert!(
                    share(&shell).2,
                    "{what}, {width} x {height}: the plate lies at {:?} in {:?}",
                    projected(&shell),
                    shell.free_area()
                );
            }
            shell.resize(1440.0, 900.0);
            shell.workspace_msg("view:top");
            settle(&mut shell);
            shell.workspace_msg("recallview:Desk");
            settle(&mut shell);
            let again = picture(&shell);
            assert!(
                saved.iter().zip(&again).all(|(s, a)| s.distance(*a) < 1.0),
                "{what}: saved {saved:?}, recalled {again:?}"
            );
        }
    }
}

#[test]
fn a_view_recalled_in_the_window_it_was_saved_in_shows_the_same_picture() {
    for kind in ["newdoc", "newassembly"] {
        for projection in [false, true] {
            let what = format!("{kind}, other projection {projection}");
            let mut shell = ShellHarness::new();
            shell.resize(1440.0, 900.0);
            shell.msg("newproject:Personal");
            shell.msg(kind);
            settle(&mut shell);
            shell.workspace_msg("view:iso");
            settle(&mut shell);
            if projection {
                shell.workspace_msg("projection");
            }
            shell.shift_lens(0.1, -0.4);
            settle(&mut shell);
            let before = picture(&shell);
            shell.workspace_msg("saveview");
            shell.workspace_msg("renameview:View 1=Desk");
            settle(&mut shell);
            shell.resize(390.0, 844.0);
            shell.workspace_msg("recallview:Desk");
            settle(&mut shell);
            shell.resize(1440.0, 900.0);
            shell.workspace_msg("view:top");
            settle(&mut shell);
            shell.workspace_msg("recallview:Desk");
            settle(&mut shell);
            let after = picture(&shell);
            for (b, a) in before.iter().zip(&after) {
                assert!(
                    b.distance(*a) < 1.0,
                    "{what}: saved {before:?}, recalled {after:?}"
                );
            }
        }
    }
}

/// The name being typed in the Views panel, as `dump` logs it.
fn renaming(shell: &ShellHarness) -> Option<String> {
    let dump = shell.dump();
    let line = dump.iter().find(|l| l.contains("debug dump views:"));
    let (_, typed) = line
        .expect("the workspace dumps its views")
        .split_once("renaming=")?;
    Some(
        typed
            .strip_prefix("Some(\"")?
            .strip_suffix("\")")?
            .to_owned(),
    )
}

#[test]
fn on_a_phone_saving_opens_the_drawer_at_the_name_and_recalling_closes_it() {
    for kind in ["newdoc", "newassembly"] {
        let mut shell = ShellHarness::new();
        shell.resize(390.0, 844.0);
        shell.msg("newproject:Personal");
        shell.msg(kind);
        settle(&mut shell);
        assert!(!shell.panels_shown());

        shell.workspace_msg("saveview");
        assert!(shell.panels_shown(), "{kind}: the name field shows");
        assert_eq!(renaming(&shell).as_deref(), Some("View 1"));
        shell.key("Escape");
        assert_eq!(renaming(&shell), None, "{kind}: Esc closes the field first");
        assert!(shell.panels_shown(), "{kind}: and leaves the drawer open");

        shell.workspace_msg("recallview:View 1");
        assert!(!shell.panels_shown(), "{kind}: the recalled view shows");
    }
}

/// The names of the views of the document on screen, as `dump` logs them.
fn view_names(shell: &ShellHarness) -> Vec<String> {
    shell
        .dump()
        .iter()
        .filter_map(|line| line.split_once("debug dump view: ")?.1.split_once(" id="))
        .map(|(name, _)| name.to_owned())
        .collect()
}

const VIEW_ONLY: Option<&str> = Some("You have view only access to this project.");

/// Starts the app of `shell` again and opens its document.
fn reopen(shell: &mut ShellHarness) {
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    settle(shell);
}

/// Opens the project of `shell` again with view only access and returns its stored log.
fn reopen_to_view(shell: &mut ShellHarness) -> Vec<u8> {
    shell.msg("save");
    shell.quit();
    let folder = shell.projects_dir().join("New project");
    let log = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    let reg = modules::registry();
    let mut project = storage::files::deserialize_project(&log, &reg).unwrap();
    project.set_access(project::Access::View);
    storage::beside::write(&folder, &project, &reg).unwrap();
    reopen(shell);
    log
}

#[test]
fn with_view_only_access_views_recall_and_nothing_saves_or_changes_one() {
    for kind in ["newdoc", "newassembly"] {
        let mut shell = ShellHarness::new();
        shell.resize(1440.0, 900.0);
        shell.msg("newproject:Personal");
        shell.msg(kind);
        reopen_to_view(&mut shell);
        shell.workspace_msg("saveview");
        assert_eq!(
            shell.notice().as_deref(),
            VIEW_ONLY,
            "{kind}: the first view"
        );
        assert_eq!(renaming(&shell), None, "{kind}: no name to type");
        assert_eq!(view_names(&shell), [""; 0], "{kind}");
    }

    let (mut shell, _) = saved_on_a_desktop("newdoc");
    let log = reopen_to_view(&mut shell);
    shell.workspace_msg("view:top");
    settle(&mut shell);
    let top = shell.camera().unwrap();
    shell.workspace_msg("recallview:Desk");
    settle(&mut shell);
    assert!((shell.camera().unwrap().pitch - top.pitch).abs() > 0.1);
    assert_eq!(
        shell.file_banner(),
        None,
        "a recall changes only the user's own view"
    );
    for change in [
        "updateview:Desk",
        "renameview:Desk=Table",
        "deleteview:Desk",
        "saveview",
    ] {
        shell.workspace_msg(change);
        assert_eq!(shell.notice().as_deref(), VIEW_ONLY, "{change}");
        assert_eq!(view_names(&shell), ["Desk"], "{change}");
    }
    shell.quit();
    let folder = shell.projects_dir().join("New project");
    assert!(std::fs::read(storage::layout::log_path(&folder)).unwrap() == log);
}

/// What the view named `view` holds of its kind, as `dump` logs it.
fn stored(shell: &ShellHarness, view: &str) -> serde_json::Value {
    let dump = shell.dump();
    let start = format!("debug dump view: {view} id=");
    let line = dump.iter().find_map(|line| line.split_once(&start));
    let (_, content) = line
        .expect("the document has the view")
        .1
        .split_once(" content=")
        .unwrap();
    serde_json::from_str::<serde_json::Value>(content).unwrap()["shown"].clone()
}

/// The planes and offsets of the sections that cut the view on screen.
fn cuts(shell: &ShellHarness) -> Vec<(serde_json::Value, f64)> {
    let dump = shell.dump();
    let line = dump.iter().find(|l| l.contains("debug dump view user:"));
    let (_, shown) = line.unwrap().split_once(" shown=").unwrap();
    let user: serde_json::Value = serde_json::from_str(shown).unwrap();
    planes(&user)
}

fn planes(state: &serde_json::Value) -> Vec<(serde_json::Value, f64)> {
    let sections = state["sections"].as_array().unwrap();
    sections
        .iter()
        .map(|s| (s["plane"]["World"].clone(), s["offset"].as_f64().unwrap()))
        .collect()
}

#[test]
fn a_view_saved_or_updated_before_accept_keeps_the_cut_the_open_section_panel_shows() {
    for (kind, version) in [
        (
            "newdoc",
            <modeling_module::ModelingModule as module::Module>::version(),
        ),
        (
            "newassembly",
            <assembly_module::AssemblyModule as module::Module>::version(),
        ),
    ] {
        let mut shell = ShellHarness::new();
        shell.resize(1440.0, 900.0);
        shell.msg("newproject:Personal");
        shell.msg(kind);
        settle(&mut shell);

        shell.workspace_msg("section:xz");
        shell.workspace_msg("saveview");
        shell.workspace_msg("renameview:View 1=Cut");
        let saved = stored(&shell, "Cut");
        assert_eq!(
            planes(&saved["state"]),
            [("XZ".into(), 0.0)],
            "{kind}: saved"
        );
        shell.workspace_msg("section:cancel");
        assert_eq!(cuts(&shell), [], "{kind}: Cancel drops the draft");
        shell.workspace_msg("recallview:Cut");
        assert_eq!(cuts(&shell), [("XZ".into(), 0.0)], "{kind}: recalled");

        shell.workspace_msg("section:edit:0");
        shell.workspace_msg("value:offset=20");
        shell.workspace_msg("updateview:Cut");
        let updated = stored(&shell, "Cut");
        assert_eq!(
            planes(&updated["state"]),
            [("XZ".into(), 20.0)],
            "{kind}: updated"
        );
        for field in ["id", "name"] {
            assert_eq!(
                updated["state"]["sections"][0][field], saved["state"]["sections"][0][field],
                "{kind}: the copy is stored as the section it copies"
            );
        }
        shell.workspace_msg("section:ok");
        shell.workspace_msg("recallview:Cut");
        assert_eq!(
            cuts(&shell),
            [("XZ".into(), 20.0)],
            "{kind}: the new offset stays"
        );

        shell.workspace_msg("section:eye:0");
        assert_eq!(cuts(&shell), []);
        shell.msg("save");
        shell.quit();
        reopen(&mut shell);
        assert_eq!(stored(&shell, "Cut")["version"], version, "{kind}");
        shell.workspace_msg("recallview:Cut");
        assert_eq!(
            cuts(&shell),
            [("XZ".into(), 20.0)],
            "{kind}: after a restart"
        );
    }
}

#[test]
fn holding_another_view_keeps_the_name_when_the_menu_is_dismissed() {
    use iced::touch::{Event, Finger};

    for kind in ["newdoc", "newassembly"] {
        let mut shell = ShellHarness::new();
        shell.resize(390.0, 844.0);
        shell.msg("newproject:Personal");
        shell.msg(kind);
        settle(&mut shell);
        shell.workspace_msg("saveview");
        shell.page_key("Enter");
        shell.workspace_msg("saveview");
        shell.page_type("Survive");
        assert_eq!(renaming(&shell).as_deref(), Some("Survive"));
        let position = shell
            .text_bounds("View 1")
            .expect("the other view")
            .center();
        let id = Finger(1);
        shell.page_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
        std::thread::sleep(icara::pointer::LONG_PRESS);
        shell.page_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
        shell.page_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
        shell.settle_page();
        assert!(shell.shows_text("Rename"), "{kind}: {:?}", shell.texts());
        shell.page_tap(iced::Point::new(98.0, 713.0));
        assert!(!shell.shows_text("Rename"));
        assert_eq!(view_names(&shell), ["View 1", "Survive"], "{kind}");
    }
}
