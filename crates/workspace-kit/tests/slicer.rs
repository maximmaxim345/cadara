//! Which program gets a printed file, decided the same way on every system.
#![cfg(not(target_arch = "wasm32"))]

use workspace_kit::export::slicer::{has_file, opener, Opener};

#[test]
fn a_slicer_is_found_by_every_name_of_its_type() {
    let prusa = "com.prusa3d.PrusaSlicer.desktop";
    assert_eq!(opener(&[prusa, ""], &["", ""]), Opener::Slicer);
    // The file itself would open in an archive program, so the slicer is started by its name.
    assert_eq!(
        opener(&["", "org.kde.ark.desktop"], &[prusa, ""]),
        Opener::Named(prusa.into())
    );
    assert_eq!(
        opener(&["", ""], &["", "OrcaSlicer.desktop"]),
        Opener::Named("OrcaSlicer.desktop".into())
    );
}

#[test]
fn an_archive_program_or_browser_is_no_slicer_and_no_answer_is_no_refusal() {
    for program in [
        "org.kde.ark.desktop",
        "org.gnome.FileRoller.desktop",
        "org.gnome.Nautilus.desktop",
        "org.mozilla.firefox.desktop",
        "firefox.desktop",
    ] {
        assert_eq!(opener(&[program], &[""]), Opener::Archive, "{program}");
        assert_eq!(opener(&[""], &[program]), Opener::Archive, "{program}");
    }
    assert_eq!(opener(&["", ""], &["", ""]), Opener::Nobody);
}

#[test]
fn only_the_systems_program_on_windows_may_end_with_an_error() {
    for os in ["windows", "macos", "linux"] {
        assert!(has_file(true, true, os) && has_file(true, false, os));
        assert!(
            !has_file(false, false, os),
            "a chosen slicer failed on {os}"
        );
        assert_eq!(has_file(false, true, os), os == "windows");
    }
}
