//! The notice naming the build of the tab on screen while it runs long, with a way to stop it,
//! then the drawing of the model it made.

use crate::{App, Message};
use model_cache::PartStep;
use modeling_module::ModelingModule;
use project::ProjectView;
use std::time::Duration;

/// How long a build or mesh runs before its notice shows.
const SHOW_AFTER: Duration = Duration::from_millis(300);
/// How long a build or mesh runs before its notice counts its seconds and a build's offers to
/// stop it.
const STOP_AFTER: Duration = Duration::from_secs(2);

impl App {
    /// The notice of the build of the tab on screen once it ran [`SHOW_AFTER`], or with no build
    /// running of the mesh its view waits for. A `shielded` notice keeps presses from what lies
    /// under it, its Stop takes its own either way.
    pub(crate) fn build_notice(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        let content = self.build_running().or_else(|| self.mesh_running())?;
        let notice = iced::widget::container(content)
            .style(icara::theme::panel_style)
            .padding([6, 12]);
        Some(if shielded {
            icara::shield(notice)
        } else {
            notice.into()
        })
    }

    /// What the notice says while the mesh of a landed model is made, which nothing can stop.
    fn mesh_running(&self) -> Option<iced::Element<'_, Message>> {
        let tab = self.tab()?;
        if self
            .model_cache
            .progress(self.shown_view(), tab.data)
            .is_some()
        {
            return None;
        }
        let running = tab.viewport.state.pending_since()?.elapsed();
        (running >= SHOW_AFTER).then(|| body(counted("Drawing the new model".into(), running)))
    }

    /// What the notice says of the build of the tab on screen.
    fn build_running(&self) -> Option<iced::Element<'_, Message>> {
        let data = self.tab()?.data;
        let view = self.shown_view();
        let progress = self.model_cache.progress(view, data)?;
        let running = progress.since.elapsed();
        if running < SHOW_AFTER {
            return None;
        }
        let step = progress.step.and_then(|step| {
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
        let building = step.map_or_else(
            || "Building the model".to_owned(),
            |name| format!("Building {name}"),
        );
        let building = body(counted(building, running));
        Some(if running < STOP_AFTER {
            building
        } else {
            iced::widget::column![
                iced::widget::row![
                    building,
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
        })
    }

    /// Stops the build of the tab on screen, which builds again without the step it walked.
    pub(crate) fn stop_build(&self) {
        if let Some(tab) = self.tab() {
            self.model_cache.stop(tab.data);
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
fn body(text: String) -> iced::Element<'static, Message> {
    iced::widget::text(text)
        .size(icara::theme::TEXT_BODY)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .into()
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
