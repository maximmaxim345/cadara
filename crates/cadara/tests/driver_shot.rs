//! The debug driver takes a shot of a frame the window just drew, before anything changes it.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_shot_is_taken_with_the_next_frame_and_later_lines_wait_for_it() {
    let folder = std::env::temp_dir().join(format!("cadara-shot-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    let (commands, shot) = (folder.join("cmds"), folder.join("shot.raw"));
    std::env::set_var("CADARA_DEBUG_DRIVER", &commands);
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let on_project_page = |shell: &ShellHarness| shell.shows_text("New part");
    assert!(on_project_page(&shell));

    std::fs::write(&commands, format!("shot {}\nmsg nav:0\n", shot.display())).unwrap();
    shell.driver_tick();
    shell.driver_tick();
    assert!(!shot.exists(), "taken before the window drew");
    assert!(on_project_page(&shell), "a later line ran before the shot");

    shell.draw();
    assert!(shot.exists(), "not taken with the frame");
    shell.driver_tick();
    assert!(!on_project_page(&shell), "the later line runs after it");
    std::fs::remove_dir_all(&folder).unwrap();
}
