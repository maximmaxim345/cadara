//! What a screen reader says by itself: each notice and error once, as it appears.

use super::walk::Seen;
use iced::keyboard::{self, key::Named, Key};
use iced::{advanced::input_method, mouse, touch, Event};

/// The notices and errors on the page.
#[derive(Default)]
pub struct Announcer {
    alerts: Vec<Alert>,
    /// A button or a finger is down.
    held: bool,
    /// The last key typed text, if a field had the caret.
    typed: bool,
}

struct Alert {
    text: String,
    said: Said,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    /// It waits for the end of a drag or of typing.
    Not,
    /// It has been on the page since it was said.
    Now,
    /// It was out of sight since, so telling it again must not say it again.
    Before,
}

impl Announcer {
    /// Follows whether `event` drags or types. Returns whether something waited for the end of it.
    pub fn hear(&mut self, event: &Event) -> bool {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                self.held = true;
                self.typed = false;
            }
            Event::Mouse(mouse::Event::ButtonReleased(_))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
                self.held = false;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => match key {
                Key::Character(_) | Key::Named(Named::Space | Named::Backspace | Named::Delete) => {
                    self.typed = true;
                }
                Key::Named(Named::Shift | Named::Control | Named::Alt | Named::Super)
                | Key::Unidentified => return false,
                Key::Named(_) => self.typed = false,
            },
            Event::InputMethod(
                input_method::Event::Preedit(..) | input_method::Event::Commit(_),
            ) => {
                self.typed = true;
            }
            _ => return false,
        }
        !self.held && !self.typed && self.alerts.iter().any(|alert| alert.said == Said::Not)
    }

    /// Takes from `page` what isn't to be said yet, and marks as alerts only what is said now.
    /// `alerts` are those on the page, also under a dialog that covers it.
    pub fn sort(&mut self, alerts: &[&str], page: &mut Vec<Seen>) {
        self.alerts
            .retain(|alert| alerts.contains(&alert.text.as_str()));
        for text in alerts {
            if self.alerts.iter().all(|alert| alert.text != *text) {
                self.alerts.push(Alert {
                    text: (*text).to_owned(),
                    said: Said::Not,
                });
            }
        }
        let typing = self.typed && page.iter().any(|seen| seen.focused && seen.is_field());
        let busy = self.held || typing;
        for alert in &mut self.alerts {
            let shown = page
                .iter()
                .any(|seen| seen.alert && seen.name == alert.text);
            alert.said = match alert.said {
                Said::Not if shown && !busy => Said::Now,
                Said::Now if !shown => Said::Before,
                said => said,
            };
        }
        let mut told: Vec<String> = Vec::new();
        page.retain_mut(|seen| {
            if !seen.alert {
                return true;
            }
            let said = self.alerts.iter().find(|alert| alert.text == seen.name);
            let said = said.map_or(Said::Before, |alert| alert.said);
            // The same words in two places are said once.
            seen.alert = said == Said::Now && !told.contains(&seen.name);
            told.push(seen.name.clone());
            said != Said::Not
        });
    }

    /// No screen reader is there.
    pub fn forget(&mut self) {
        self.alerts.clear();
    }
}
