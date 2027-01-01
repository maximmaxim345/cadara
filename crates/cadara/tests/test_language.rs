//! The app in the test language, which is longer than English (`docs/specs/texts.md`).
//!
//! The language counts for the whole program, so all of it is one test.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

texts::area!(settings, "settings");
texts::area!(printer, "printer");
texts::area!(sessions, "sessions");

const WINDOWS: [(f32, f32); 2] = [(1440.0, 900.0), (390.0, 844.0)];

/// What the box App settings says of its own.
const SETTINGS: [texts::Text; 17] = [
    settings::settings_app,
    settings::settings_documents,
    settings::settings_length_unit,
    settings::settings_length_unit_hint,
    settings::settings_input,
    settings::settings_scroll_input,
    settings::settings_scroll_automatic,
    settings::settings_scroll_wheel,
    settings::settings_scroll_touchpad,
    settings::settings_scroll_hint,
    settings::settings_touch_sized,
    settings::settings_printing,
    settings::settings_sessions,
    settings::settings_name,
    settings::settings_name_hint,
    printer::printer_printer,
    sessions::sessions_open_connection,
];

/// What the box Connection settings says.
const CONNECTION: [texts::Text; 9] = [
    sessions::sessions_connection,
    sessions::sessions_service,
    sessions::sessions_server_notice,
    sessions::sessions_relay,
    sessions::sessions_relay_hint,
    sessions::sessions_relay_user,
    sessions::sessions_relay_password,
    sessions::sessions_find_nearby,
    texts::common::common_cancel,
];

#[track_caller]
fn all_show(shell: &ShellHarness, said: &[texts::Text], width: f32) {
    for text in said {
        let text = text();
        let at = shell.text_bounds(text);
        let at = at.unwrap_or_else(|| panic!("{text} shows at {width}"));
        assert!(
            at.x >= 0.0 && at.x + at.width <= width,
            "{text} reaches out of the window of {width}: {at:?}"
        );
    }
}

#[test]
fn a_running_app_changes_its_language_and_longer_texts_fit() {
    for (width, height) in WINDOWS {
        let mut shell = ShellHarness::new();
        shell.resize(width, height);
        shell.msg("settings");
        all_show(&shell, &SETTINGS, width);
        assert!(shell.shows_text("Working with others"));

        shell.msg("language:test");
        all_show(&shell, &SETTINGS, width);
        assert!(
            !shell.shows_text("Working with others"),
            "the open box changes with the language"
        );
        assert_eq!(
            shell.shows_text(settings::settings_touch_sized_always()),
            width < 1000.0
        );
        // On a phone the box scrolls with the longer texts, so its link is out of sight.
        shell.msg("connection");
        // Only with a server named does the box say what that server sees.
        shell.msg("boxtype:service:wss://meet.example.com");
        all_show(&shell, &CONNECTION, width);

        shell.msg("language:en");
        all_show(&shell, &CONNECTION, width);
        assert!(shell.shows_text("Connection settings"));
    }
}
