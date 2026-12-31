//! The export that goes on without its dialog: its notice with Stop on every page, and the
//! question before the window closes on it.

use crate::project_io::ErrorOn;
use crate::{home, App, Message};
use iced::keyboard::{key::Named, Key};
use iced::time::{Duration, Instant};
use workspace_kit::export::Job;
use workspace_kit::history::notice_time;

/// What the shell holds of an export its dialog gave away.
#[derive(Debug, Default)]
pub struct ExportState {
    running: Option<Job>,
    /// What the notice says of the last one that ended, until this time.
    ended: Option<(String, Instant)>,
    /// The window asked to close while an export ran.
    closing: Option<iced::window::Id>,
}

impl ExportState {
    /// When the notice of an ended export goes, while it shows.
    pub(crate) const fn ended_until(&mut self) -> Option<&mut Instant> {
        match &mut self.ended {
            Some((_, until)) => Some(until),
            None => None,
        }
    }
}

/// Least time the notice of an ended export shows.
const ENDED_TIME: Duration = Duration::from_millis(3000);

impl App {
    /// Takes over the export of a tab once that runs long, at once from a tab not on screen, and
    /// says how the one it holds ended.
    pub(crate) fn poll_export(&mut self) {
        let shown = self
            .active_doc
            .filter(|_| self.active_tab == home::ActiveTab::Document);
        for index in 0..self.tabs.len() {
            self.keep_export(index, shown != Some(index));
        }
        if let Some(outcome) = self.export.running.as_ref().and_then(Job::outcome) {
            self.export.running = None;
            match outcome {
                Ok(made) => self.say_export_ended(made),
                Err(failed) => self.report_error_on(failed, ErrorOn::Shell),
            }
        }
        if !self.loses_export() {
            self.export.closing = None;
        }
        self.export
            .ended
            .take_if(|(_, until)| Instant::now() >= *until);
    }

    /// Whether the end of the app cuts an export off before its files are done.
    fn loses_export(&self) -> bool {
        (self.export.running.as_ref()).is_some_and(|job| !job.handed())
    }

    /// Takes over the export of the tab at `index` once it runs long, or at once when what runs
    /// it goes `now`.
    pub(crate) fn keep_export(&mut self, index: usize, now: bool) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if let Some(job) = tab.workspace.take_export(now) {
            self.export.running = Some(job);
            self.export.ended = None;
        }
    }

    fn say_export_ended(&mut self, text: String) {
        let until = Instant::now() + notice_time(&text, ENDED_TIME);
        self.export.ended = Some((text, until));
    }

    /// Stop of the notice. An export whose files already take their places ends as usual.
    pub(crate) fn stop_export(&mut self) {
        let Some(job) = self.export.running.take_if(|job| job.stop()) else {
            return;
        };
        let nothing = if cfg!(target_arch = "wasm32") {
            "Nothing was downloaded."
        } else {
            "No file was written."
        };
        self.say_export_ended(format!("The export of {} stopped. {nothing}", job.files()));
    }

    /// Whether the notice of an ended export waits for its time to run out.
    pub(crate) const fn export_ended_shows(&self) -> bool {
        self.export.ended.is_some()
    }

    /// The notice of the export that runs without its dialog or just ended. A `shielded` one keeps
    /// presses from what lies under it. Its Stop is greyed unless it `stops`, since a modal dialog
    /// lets no press through.
    pub(crate) fn export_notice(
        &self,
        shielded: bool,
        stops: bool,
    ) -> Option<iced::Element<'_, Message>> {
        let body = |text: String| {
            iced::widget::text(text)
                .size(icara::theme::TEXT_BODY)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        };
        let content: iced::Element<'_, Message> =
            if let Some(line) = self.export.running.as_ref().and_then(Job::line_parts) {
                let row = line_with_stop(line, stops.then_some(Message::StopExport));
                // A browser asks in its own words before it leaves, so the notice says what is lost.
                let leaving = cfg!(target_arch = "wasm32").then(|| {
                    iced::widget::text("Closing this page stops it.")
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DIMMED_INK)
                });
                iced::widget::column![row].push(leaving).spacing(2).into()
            } else {
                body(self.export.ended.as_ref()?.0.clone()).into()
            };
        let notice = iced::widget::container(content)
            .style(icara::theme::panel_style)
            .padding([6, 12]);
        Some(if shielded {
            icara::shield(notice)
        } else {
            notice.into()
        })
    }

    /// Whether closing `window` waits for an answer, since an export runs that would end with it.
    /// Asking to close again closes. The page behind the question drops what it drags.
    pub(crate) fn asks_before_closing(&mut self, window: iced::window::Id) -> bool {
        for index in 0..self.tabs.len() {
            self.keep_export(index, true);
        }
        self.poll_export();
        if !self.loses_export() || self.export.closing.take().is_some() {
            return false;
        }
        self.export.closing = Some(window);
        self.home.drag = None;
        self.home.project_drag = None;
        self.cancel_tab_drag();
        true
    }

    /// Answers the question before the window closes.
    pub(crate) fn answer_closing(&mut self, close: bool) -> iced::Task<Message> {
        match self.export.closing {
            Some(window) if close => self.close_window(window),
            _ => {
                self.export.closing = None;
                iced::Task::none()
            }
        }
    }

    /// Whether the question shows, which holds the page behind it.
    pub(crate) const fn asks_closing(&self) -> bool {
        self.export.closing.is_some()
    }

    /// Takes a key press while the question shows. In the window none gets here, as the covered
    /// page captures them: it sends Enter as `Close now`, and only the listener of the Projects
    /// page still gets Esc, for `Keep open`. So no second listener acts after the answer.
    pub(crate) fn closing_key(&mut self, key: &Key) -> Option<iced::Task<Message>> {
        self.export.closing?;
        Some(match key {
            Key::Named(Named::Escape) => self.answer_closing(false),
            _ => iced::Task::none(),
        })
    }

    /// The question before the window closes on an export, over the whole page.
    pub(crate) fn closing_question(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, container, row, space, stack, text};
        self.export.closing?;
        let job = self.export.running.as_ref()?;
        let question = if job.places_files() {
            job.files().being_written()
        } else {
            format!(
                "{} Closing Hinagata now stops the export. It writes no file, and a file it would \
                 replace stays as it is.",
                job.files().still_exported()
            )
        };
        let body = column![
            text(question)
                .size(icara::theme::TEXT_BODY)
                .wrapping(text::Wrapping::WordOrGlyph),
            row![
                icara::pill_button("Keep open", Some(Message::AnswerClosing(false))),
                icara::pill_button("Close now", Some(Message::AnswerClosing(true))),
            ]
            .spacing(8),
        ]
        .spacing(12);
        let panel = icara::shield(icara::panel("Export running", body).max_width(420));
        let page = container(space())
            .width(iced::Length::Fill)
            .height(iced::Length::Fill);
        Some(
            stack![
                icara::shield(page),
                self.in_safe_area(Some(
                    container(panel).center(iced::Length::Fill).padding(16)
                )),
            ]
            .into(),
        )
    }
}

/// A line of what runs, the middle of its name cut where a narrow window has no room for it, and
/// its Stop, which always has room.
pub fn line_with_stop<'a>(
    line: [String; 3],
    stop: Option<Message>,
) -> iced::widget::Row<'a, Message> {
    use icara::theme::TEXT_BODY;
    /// Left and right in a pill button, with its outline.
    const PADDING: f32 = 24.0;
    let room = icara::text_width("Stop", TEXT_BODY).ceil() + PADDING;
    iced::widget::row![
        icara::ellipsized_name(line, TEXT_BODY, room),
        icara::pill_button("Stop", stop),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center)
}
