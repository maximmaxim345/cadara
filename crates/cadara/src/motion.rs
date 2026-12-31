//! Whether the user asked their system for less motion: `prefers-reduced-motion` in a browser and
//! Reduce motion on macOS. On Linux and Windows nothing is asked.

use iced::time::{Duration, Instant};

/// How long an answer of the system holds before it is asked again, as the user may change it.
const HOLDS: Duration = Duration::from_secs(1);

/// What the system last said.
#[derive(Debug, Default)]
pub struct Motion {
    asked: Option<(Instant, bool)>,
    /// What the debug driver set in place of the system.
    #[cfg(debug_driver)]
    set: Option<bool>,
}

impl Motion {
    /// Whether the user wants less motion.
    pub fn reduced(&mut self) -> bool {
        #[cfg(debug_driver)]
        if let Some(set) = self.set {
            return set;
        }
        let now = Instant::now();
        match self.asked {
            Some((at, reduced)) if now.saturating_duration_since(at) < HOLDS => reduced,
            _ => {
                let reduced = system_reduces();
                self.asked = Some((now, reduced));
                reduced
            }
        }
    }

    /// `reduced` or `full` in place of what the system says, anything else asks it again.
    #[cfg(debug_driver)]
    pub fn debug_set(&mut self, motion: &str) {
        self.set = match motion {
            "reduced" => Some(true),
            "full" => Some(false),
            _ => None,
        };
    }
}

#[cfg(target_os = "macos")]
fn system_reduces() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(target_arch = "wasm32")]
fn system_reduces() -> bool {
    web_sys::window()
        .and_then(|window| {
            window
                .match_media("(prefers-reduced-motion: reduce)")
                .ok()?
        })
        .is_some_and(|query| query.matches())
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
const fn system_reduces() -> bool {
    false
}
