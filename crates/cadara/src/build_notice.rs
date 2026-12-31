//! The notice naming the build of the tab on screen while it runs long, with a way to stop it,
//! then the drawing of the model it made, and the one naming the steps left out since the app
//! closed while it built them.

use crate::{App, Message};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::collections::BTreeSet;
use std::time::Duration;
use uuid::Uuid;

texts::area!(words, "building");

/// How long a build or mesh runs before its notice shows.
const SHOW_AFTER: Duration = Duration::from_millis(300);
/// How long a build or mesh runs before its notice counts its seconds and a build's offers to
/// stop it.
pub const STOP_AFTER: Duration = Duration::from_secs(2);

/// Width beside the text of a notice with a button: the margins of 16, the padding of 12, the
/// gap of 12 and the wider button, Build again.
const BESIDE_TEXT: f32 = 164.0;

impl App {
    /// The notice of the build of the tab on screen once it ran [`SHOW_AFTER`], with no build
    /// running of the mesh its view waits for, else of the steps it leaves out. A `shielded`
    /// notice keeps presses from what lies under it, its Stop takes its own either way.
    pub(crate) fn build_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let tab = self.tab()?;
        let data = tab.data;
        let view = self.shown_view();
        let Some(progress) = self.model_cache.progress_at(view, data, tab.placed()) else {
            let content = self.mesh_running().or_else(|| self.left_out_notice())?;
            return Some(notice(content, shielded));
        };
        let running = progress.since.elapsed();
        if running < SHOW_AFTER {
            return None;
        }
        let step = progress
            .step
            .filter(|_| progress.taken.is_none())
            .and_then(|step| step_name(view, data, step.part, step.step.step));
        let shown = self.shown_history();
        let stops = if shown.is_some_and(|history| history.review().is_some()) {
            words::building_stop_merge()
        } else if shown.is_some() {
            words::building_stop_point()
        } else if step.is_some() {
            words::building_stop_step()
        } else if self.model_cache.first_building(data) {
            words::building_stop_first()
        } else {
            words::building_stop_change()
        };
        let line = match (progress.taken, step) {
            (Some((taken, parts)), _) => [
                String::new(),
                format!("Loading part {taken} of {parts}"),
                String::new(),
            ],
            (None, step) => [
                "Building ".into(),
                step.unwrap_or_else(|| "the model".to_owned()),
                String::new(),
            ],
        };
        let content: iced::Element<'_, Message> = if running < STOP_AFTER {
            body(line.concat()).into()
        } else {
            let [before, name, _] = line;
            iced::widget::column![
                crate::export_notice::line_with_stop(
                    [before, name, format!(", {} s", running.as_secs())],
                    Some(Message::StopBuild),
                ),
                iced::widget::text(stops)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .into()
        };
        Some(notice(content, shielded))
    }

    /// What the notice says while the mesh of a landed model is made, which nothing can stop.
    fn mesh_running(&self) -> Option<iced::Element<'_, Message>> {
        let running = self.tab()?.viewport.state.pending_since()?.elapsed();
        (running >= SHOW_AFTER)
            .then(|| body(counted("Drawing the new model".into(), running)).into())
    }

    /// The notice of the steps the tab on screen leaves out since the app closed while it built
    /// them, which builds them all again with one press.
    fn left_out_notice(&self) -> Option<iced::Element<'_, Message>> {
        let data = self.tab()?.data;
        let view = self.shown_view();
        let names: Vec<String> = self
            .model_cache
            .left_out(view, data)
            .into_iter()
            .filter_map(|(part, step)| step_name(view, data, part, step))
            .collect();
        let (last, others) = names.split_last()?;
        let steps = if others.is_empty() {
            last.clone()
        } else {
            format!("{} and {last}", others.join(", "))
        };
        // An earlier state in History is read only.
        let more = match (others.is_empty(), self.shown_history().is_some()) {
            (true, false) => "It is left out. You can also edit, suppress or delete it.",
            (false, false) => "They are left out. You can also edit, suppress or delete them.",
            (true, true) => "It is left out.",
            (false, true) => "They are left out.",
        };
        Some(self.with_action(
            format!("Hinagata closed while building {steps}."),
            icara::pill_button("Build again", Some(Message::BuildAgain)),
            more,
        ))
    }

    /// Builds the steps [`Self::left_out_notice`] names again, with the thumbnails their parts
    /// and what places them kept without them.
    pub(crate) fn build_again(&mut self) {
        let Some(tab) = self.tab() else {
            return;
        };
        let steps = self.model_cache.left_out(self.shown_view(), tab.data);
        self.model_cache.build_again(&steps);
        let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let parts: BTreeSet<DataId> = steps.into_iter().map(|(part, _)| part).collect();
        for part in parts {
            self.refresh_with_users(&path, part);
        }
    }

    /// `text` beside `button`, over a line saying more. The text wraps before the button, which a
    /// narrow window would squeeze out.
    fn with_action<'a>(
        &self,
        text: String,
        button: icara::Button<'a, Message>,
        more: &'a str,
    ) -> iced::Element<'a, Message> {
        let text = iced::widget::container(body(text))
            .max_width((self.window.width - BESIDE_TEXT).max(120.0));
        iced::widget::column![
            iced::widget::row![text, button]
                .spacing(12)
                .align_y(iced::Alignment::Center),
            iced::widget::text(more)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DIMMED_INK)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(2)
        .into()
    }

    /// Stops the build of the tab on screen, which builds again without the step it walked.
    pub(crate) fn stop_build(&self) {
        if let Some(tab) = self.tab() {
            self.model_cache.stop_shown(self.shown_view(), tab.data);
        }
    }
}

/// `text` with the seconds of `running` from [`STOP_AFTER`] on.
fn counted(text: String, running: Duration) -> String {
    if running < STOP_AFTER {
        text
    } else {
        format!("{text}, {} s", running.as_secs())
    }
}

/// The line of the notice reading `text`.
fn body<'a>(text: String) -> iced::widget::Text<'a> {
    iced::widget::text(text)
        .size(icara::theme::TEXT_BODY)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
}

/// `content` on the panel of a notice, which keeps presses from what lies under it when `shielded`.
fn notice(content: iced::Element<'_, Message>, shielded: bool) -> iced::Element<'_, Message> {
    let notice = iced::widget::container(content)
        .style(icara::theme::panel_style)
        .padding([6, 12]);
    if shielded {
        icara::shield(notice)
    } else {
        notice.into()
    }
}

/// The name of `step` of `part` as the tab of `shown` tells it, with its part unless `shown`
/// is that part. Also of a step only a draft holds.
fn step_name(view: &ProjectView, shown: DataId, part: DataId, step: Uuid) -> Option<String> {
    let design = view.open_data_by_id::<ModelingModule>(part)?;
    let draft = design.session_data.draft.as_ref().map(|draft| &draft.item);
    let name = draft
        .into_iter()
        .chain(design.persistent.steps())
        .find(|s| s.id == step)
        .map(|s| s.name.clone())?;
    Some(if part == shown {
        name
    } else {
        let part = workspace_kit::documents::source_name(view, part);
        format!("{name} in {part}")
    })
}
