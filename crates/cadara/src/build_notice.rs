//! The notice naming the build of the tab on screen while it runs long, with a way to stop it.

use crate::{App, Message};
use model_cache::PartStep;
use modeling_module::ModelingModule;
use project::ProjectView;
use std::time::Duration;

/// How long a build runs before its notice shows.
const SHOW_AFTER: Duration = Duration::from_millis(300);
/// How long a build runs before its notice counts its seconds and offers to stop it.
const STOP_AFTER: Duration = Duration::from_secs(2);

impl App {
    /// The notices of the files being read above that of a long build.
    pub(crate) fn busy_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        match (self.read_notice(shielded), self.build_notice(shielded)) {
            (Some(reading), Some(building)) => Some(
                iced::widget::column![reading, building]
                    .spacing(8)
                    .align_x(iced::Alignment::Center)
                    .into(),
            ),
            (reading, building) => reading.or(building),
        }
    }

    /// The notice of the build of the tab on screen once it ran [`SHOW_AFTER`]. A `shielded`
    /// notice keeps presses from what lies under it, its Stop takes its own either way.
    fn build_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let data = self.tab()?.data;
        let view = self.shown_view();
        let progress = self.model_cache.progress(view, data)?;
        let running = progress.since.elapsed();
        if running < SHOW_AFTER {
            return None;
        }
        let step = progress.step.filter(|_| progress.taken.is_none());
        let step = step.and_then(|step| {
            let name = step_name(view, step)?;
            Some(if step.part == data {
                name
            } else {
                let part = workspace_kit::documents::source_name(view, step.part);
                format!("{name} in {part}")
            })
        });
        let stops = if self.shown_history().is_some() {
            "Stop keeps the point on screen."
        } else if step.is_some() {
            "Stop leaves this step out until it or a step before it changes."
        } else {
            "Stop shows the model from before this change."
        };
        let building = match (progress.taken, step) {
            (Some((taken, parts)), _) => format!("Loading part {taken} of {parts}"),
            (None, Some(name)) => format!("Building {name}"),
            (None, None) => "Building the model".to_owned(),
        };
        let body = |text: String| {
            iced::widget::text(text)
                .size(icara::theme::TEXT_BODY)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        };
        let content: iced::Element<'_, Message> = if running < STOP_AFTER {
            body(building).into()
        } else {
            iced::widget::column![
                iced::widget::row![
                    body(format!("{building}, {} s", running.as_secs())),
                    icara::pill_button("Stop", Some(Message::StopBuild)),
                ]
                .spacing(12)
                .align_y(iced::Alignment::Center),
                iced::widget::text(stops)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .into()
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

    /// Stops the build of the tab on screen, which builds again without the step it walked.
    pub(crate) fn stop_build(&self) {
        if let Some(tab) = self.tab() {
            self.model_cache.stop(tab.data);
        }
    }
}

/// The name of the step `step` names, also of a step only a draft holds.
fn step_name(view: &ProjectView, step: PartStep) -> Option<String> {
    let part = view.open_data_by_id::<ModelingModule>(step.part)?;
    let draft = part.session_data.draft.as_ref().map(|draft| &draft.item);
    draft
        .into_iter()
        .chain(part.persistent.steps())
        .find(|s| s.id == step.step.step)
        .map(|s| s.name.clone())
}
