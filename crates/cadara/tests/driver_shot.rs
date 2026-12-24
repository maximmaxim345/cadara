//! The debug driver takes a shot of a frame the window just drew, before anything changes it.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// Longer than the driver waits for a frame to begin.
const PAST_THE_LIMIT: Duration = Duration::from_millis(5100);

/// Held while a shell reads the command file's path from the environment.
static ENVIRONMENT: Mutex<()> = Mutex::new(());

/// A shell on a project's page that read a `shot` line and one that leaves the page.
struct Shot {
    shell: ShellHarness,
    folder: PathBuf,
}

impl Shot {
    fn aimed() -> Self {
        let folder = std::env::temp_dir().join(format!("cadara-shot-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let commands = folder.join("cmds");
        let mut shell = {
            let _guard = ENVIRONMENT.lock().unwrap();
            std::env::set_var("CADARA_DEBUG_DRIVER", &commands);
            ShellHarness::new()
        };
        shell.resize(1440.0, 900.0);
        shell.msg("newproject:Personal");
        let mut shot = Self { shell, folder };
        assert!(!shot.later_line_ran());
        let path = shot.folder.join("shot.raw");
        std::fs::write(&commands, format!("shot {}\nmsg nav:0\n", path.display())).unwrap();
        shot.shell.driver_tick();
        shot.shell.driver_tick();
        assert!(!shot.taken(), "taken before the window drew");
        assert!(!shot.later_line_ran(), "a later line ran before the shot");
        shot
    }

    fn taken(&self) -> bool {
        self.folder.join("shot.raw").exists()
    }

    fn later_line_ran(&self) -> bool {
        !self.shell.shows_text("New part")
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_shot_is_taken_with_the_next_frame_and_later_lines_wait_for_it() {
    let mut shot = Shot::aimed();
    shot.shell.draw();
    assert!(shot.taken(), "not taken with the frame");
    shot.shell.driver_tick();
    assert!(shot.later_line_ran(), "the later line runs after it");
}

#[test]
fn a_shot_waits_for_a_frame_that_is_drawn_slowly() {
    let mut shot = Shot::aimed();
    shot.shell.draw_during(|shell| {
        std::thread::sleep(PAST_THE_LIMIT);
        shell.driver_tick();
        assert!(shell.shows_text("New part"), "a later line ran before it");
    });
    assert!(shot.taken(), "given up while the window drew its frame");
    shot.shell.driver_tick();
    assert!(shot.later_line_ran(), "the later line runs after it");
}

#[test]
fn a_shot_is_given_up_where_the_window_draws_no_frame() {
    let mut shot = Shot::aimed();
    std::thread::sleep(PAST_THE_LIMIT);
    shot.shell.driver_tick();
    assert!(shot.later_line_ran(), "the later line still waits");
    shot.shell.draw();
    assert!(!shot.taken(), "taken after the driver gave it up");
}
