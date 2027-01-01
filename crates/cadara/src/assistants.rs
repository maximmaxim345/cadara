//! Local desktop assistants. The window owns the listener and every project grant.

mod authority;
pub use authority::revert::{is_batch, takes_back};
mod chooser;
mod design;
#[cfg(debug_driver)]
pub use design::inspection;
#[path = "assistants/authority/host.rs"]
mod host;
mod request;
mod setup;
pub use request::{News, Question};

use crate::{session_boxes, settings::SettingsMessage, App, Message};
use authority::{branches::Approval, Authority, Connection, Target};
use desktop_mcp::{
    policy::{ExportFormat, Role},
    transport::Listener,
};
use icara::theme::{DIMMED_INK, TEXT_ROW, TEXT_SMALL};
use iced::widget::{column, row, text};
use iced::Element;
use std::time::Duration;
use uuid::Uuid;

texts::area!(pub(crate) words, "assistants");

#[derive(Default)]
pub struct Assistants {
    listener: Option<Listener>,
    auth: Authority,
    chooser: chooser::Chooser,
    revert: Option<authority::revert::Revert>,
    pub shown: bool,
    error: Option<&'static str>,
    /// What went to the clipboard since the box opened.
    copied: Option<setup::Copied>,
    asked: Option<request::Asked>,
    /// The request shows only its title line on a small window.
    folded: bool,
    /// After `Decline` no request opens by itself until the person opened one.
    quiet: bool,
    /// Those who changed something and disconnected on their own, until the person saw it.
    done: Vec<request::Done>,
}

#[derive(Clone, Debug)]
pub enum Action {
    Open,
    Enable,
    Disable,
    /// Copies a line of the setup.
    Copy(setup::Copied),
    /// The project, unless it stays as it is, and the access chosen on the request.
    Choose(Question, Option<Target>, Role),
    /// Goes back from the question about direct changes.
    Back,
    /// Does what the button at the bottom right of the request does.
    LetIn(Question),
    Decline(Question),
    NextRequest,
    /// Folds the request to its title line on a small window, or opens it.
    Fold(bool),
    /// Closes the box and the menu Share and shows the request of this connection.
    Answer(Uuid),
    /// Hides the card of who is done.
    Later(Uuid),
    SeeChanges(Uuid),
    /// What the debug driver answers on a request, the last question for `None`.
    #[cfg(debug_driver)]
    Drive(Uuid, Option<Role>),
    #[cfg(debug_driver)]
    DriveChoice(Uuid, request::Driven),
    Stop(Uuid),
    Export(Uuid, Uuid),
    CancelExport(Uuid, Uuid),
    #[cfg(debug_driver)]
    ExportTo(Uuid, Uuid, std::path::PathBuf),
    Tick,
}

const fn send(action: Action) -> Message {
    Message::Assistant(action)
}

impl Assistants {
    pub const fn enabled(&self) -> bool {
        self.listener.is_some()
    }

    pub fn close(&mut self) {
        self.shown = false;
        self.chooser.cancel();
        self.error = None;
        self.copied = None;
    }

    pub fn stop_all(&mut self) {
        self.listener = None;
        self.chooser.cancel();
        self.auth.clear();
        self.asked = None;
    }

    /// Ends the connection `id`, which the person wants.
    fn stop(&mut self, id: Uuid) {
        if let Some(listener) = &mut self.listener {
            listener.stop(id);
        }
        self.auth.stop(id);
    }

    /// How often to look for calls, `None` while there is nothing to look for. Calls come one
    /// after another, so the next one is taken sooner. An answer wakes the app by itself.
    pub fn polling(&self) -> Option<Duration> {
        (self.enabled() || self.revert.is_some())
            .then(|| Duration::from_millis(if self.auth.called_lately() { 20 } else { 100 }))
    }
}

impl App {
    pub(crate) fn update_assistants(&mut self, action: Action) -> iced::Task<Message> {
        let mut task = iced::Task::none();
        let mut state = std::mem::take(&mut self.assistants);
        if !matches!(action, Action::Tick) {
            state.error = None;
        }
        match action {
            Action::Open => {
                if self.settings.is_none() {
                    self.update_settings(SettingsMessage::Open);
                }
                state.shown = true;
                self.share_open = false;
            }
            Action::Enable if state.shown && !state.enabled() => match Listener::start() {
                Ok(listener) => state.listener = Some(listener),
                Err(_) => state.error = Some(words::assistants_unavailable()),
            },
            Action::Disable => state.stop_all(),
            Action::Copy(what) => task = state.copy(what),
            Action::Tick => {
                if let Some(revert) = state.revert.take() {
                    if let Some(result) = revert.poll() {
                        if self.finish_revert(&revert, result).is_err() {
                            self.report_file_error(words::assistants_conflict().to_owned());
                        }
                    } else {
                        state.revert = Some(revert);
                    }
                }
                state.note_done();
                if let Some(listener) = &mut state.listener {
                    self.poll_assistants(&mut state.auth, listener);
                }
                if let Some((id, handle, path)) = state.chooser.poll(&state.auth) {
                    self.allow_export(&mut state, id, handle, &path);
                }
            }
            Action::CancelExport(id, handle) => state.auth.dismiss_export(id, handle),
            Action::Export(id, handle) if state.shown => {
                task = state
                    .chooser
                    .choose(&state.auth, id, handle, |ext| {
                        // Start the sheet on the window thread on macOS.
                        rfd::AsyncFileDialog::new()
                            .add_filter(ext.to_ascii_uppercase(), &[ext])
                            .set_file_name(format!("export.{ext}"))
                            .save_file()
                    })
                    .map(|()| send(Action::Tick));
            }
            #[cfg(debug_driver)]
            Action::ExportTo(id, handle, path) if state.shown => {
                self.allow_export(&mut state, id, handle, &path);
            }
            Action::Stop(id) => state.stop(id),
            Action::Decline(question) => {
                if let Some(id) = state.answered(&question) {
                    state.quiet = true;
                    state.stop(id);
                }
            }
            Action::Choose(question, project, role) => state.choose(&question, project, role),
            Action::Back => state.back(self.boxes.settle_time()),
            Action::LetIn(question) => self.let_assistant_in(&mut state, &question),
            Action::NextRequest => state.next_request(self.boxes.settle_time()),
            Action::Fold(folded) => state.folded = folded,
            Action::Answer(id) => {
                state.close();
                self.share_open = false;
                self.close_settings();
                state.show_request(id, self.boxes.settle_time());
            }
            Action::Later(id) => state.dismiss(id),
            Action::SeeChanges(id) => {
                self.share_open = false;
                self.assistants = state;
                self.see_assistant_changes(id);
                return task;
            }
            #[cfg(debug_driver)]
            Action::Drive(id, role) => self.drive_request(&mut state, id, role),
            #[cfg(debug_driver)]
            Action::DriveChoice(id, choice) => self.drive_choice(&mut state, id, choice),
            _ => {}
        }
        self.assistants = state;
        task
    }

    fn allow_export(&self, state: &mut Assistants, id: Uuid, handle: Uuid, path: &std::path::Path) {
        if !state
            .listener
            .as_ref()
            .is_some_and(|listener| listener.is_live(id))
            || self.check_assistant(&mut state.auth, id).is_err()
            || state.auth.approve_export(id, handle, path).is_err()
        {
            state.error = Some(words::assistants_export_failed());
        }
    }

    pub(crate) fn prune_connections(&mut self) {
        if self.assistants.enabled() {
            let mut state = std::mem::take(&mut self.assistants);
            if let Some(listener) = &mut state.listener {
                self.prune_assistants(&mut state.auth, listener);
            }
            state.chooser.prune(&state.auth);
            self.sync_assistant_request(&mut state);
            self.assistants = state;
        }
    }

    fn assistant_project_name(&self, target: &Target) -> String {
        self.home_listing.project(&target.path).map_or_else(
            || target.name.clone(),
            |card| format!("{} / {}", card.collection, target.name),
        )
    }

    pub(crate) fn assistants_box(&self) -> Element<'_, Message> {
        let state = &self.assistants;
        let mut body = column![].spacing(16);
        let mut connections = state.auth.connections().peekable();
        if connections.peek().is_none() {
            body = body.push(state.steps());
        } else {
            for connection in connections {
                body = body.push(self.connection_card(connection));
            }
            body = body
                .push(hint(words::assistants_another()))
                .push(state.launch_lines());
        }
        body = body.push(hint(words::assistants_privacy()));
        if let Some(reason) = state.error {
            body = body.push(icara::status_block([icara::StatusLine::error(reason)]));
        }
        let close = Message::Settings(SettingsMessage::Close);
        let mut footer = row![icara::pill_button(
            texts::common::common_close(),
            Some(close.clone())
        )]
        .spacing(8);
        if state.enabled() {
            footer = footer.push(icara::link_button(
                words::assistants_disable(),
                Some(send(Action::Disable)),
            ));
        }
        session_boxes::modal(
            words::assistants_title().to_owned(),
            body,
            icara::lone_footer(footer.wrap()),
            close,
        )
    }

    fn connection_card(&self, connection: &Connection) -> Element<'static, Message> {
        let id = connection.id;
        let mut body = column![
            row![
                text(connection.label.clone())
                    .size(TEXT_ROW)
                    .font(icara::fonts::SERIF_SEMIBOLD)
                    .width(iced::Fill),
                button(words::assistants_stop(), Action::Stop(id))
            ]
            .align_y(iced::Center),
            hint(request::reported(connection.client.as_ref())),
        ]
        .spacing(8);
        if let Some(approval) = self.assistants.auth.approval(id) {
            body = self.granted(id, approval, body);
        } else if connection.asks() {
            body = body.push(button(words::assistants_answer(), Action::Answer(id)));
        } else {
            body = body.push(hint(words::assistants_quiet()));
        }
        column![body, iced::widget::rule::horizontal(1)]
            .spacing(10)
            .into()
    }

    /// What the person approved, and the branches it made with the one it works on.
    fn granted(
        &self,
        id: Uuid,
        approval: &Approval,
        mut body: iced::widget::Column<'static, Message>,
    ) -> iced::widget::Column<'static, Message> {
        let grant = &approval.branches[0];
        let role = match grant.role {
            Role::View => words::assistants_view(),
            Role::Own => words::assistants_own(),
            Role::Main => words::assistants_direct(),
        };
        let project = self.assistant_project_name(&grant.target);
        let several = approval.several();
        if several {
            body = body.push(text(words::assistants_shared(role, project)).size(TEXT_ROW));
        } else {
            let line = words::assistants_access(role, project, &grant.target.branch_name);
            body = body.push(text(line).size(TEXT_ROW));
        }
        for grant in &approval.branches {
            let name = &grant.target.branch_name;
            let current = approval.current().is_some_and(|c| std::ptr::eq(c, grant));
            if several && current {
                body = body.push(text(words::assistants_works_on(name)).size(TEXT_SMALL));
            } else if several {
                body = body.push(hint(name));
            }
            if let Some(card) = export_card(grant, id, self.assistants.chooser.is_open()) {
                body = body.push(card);
            }
        }
        if grant.role == Role::Own {
            body = body.push(hint(if grant.target.has_documents && several {
                words::assistants_review_several()
            } else if grant.target.has_documents {
                words::assistants_review()
            } else {
                words::assistants_first_document()
            }));
        }
        body
    }
}

fn export_card(
    grant: &authority::Grant,
    id: Uuid,
    choosing: bool,
) -> Option<Element<'static, Message>> {
    let export = grant.export.as_ref()?;

    let question = match export.format {
        ExportFormat::Step => words::assistants_step(&export.name),
        ExportFormat::Pdf => words::assistants_pdf(&export.name),
        ExportFormat::Stl => words::assistants_stl(&export.name),
        ExportFormat::ThreeMf => words::assistants_three_mf(&export.name),
        ExportFormat::Obj => words::assistants_obj(&export.name),
    };
    let mut body = column![text(question).size(TEXT_ROW)].spacing(8);
    let mut actions = row![].spacing(6);
    if let Some(path) = export.destination() {
        body = body.push(hint(words::assistants_approved_file(path.display())));
    } else {
        body = body.push(hint(words::assistants_export_once()));
        actions = actions.push(icara::pill_button(
            words::assistants_destination(),
            (!choosing).then_some(send(Action::Export(id, export.handle))),
        ));
    }
    body = body.push(
        actions
            .push(button(
                words::assistants_cancel_export(),
                Action::CancelExport(id, export.handle),
            ))
            .wrap(),
    );
    Some(body.into())
}

fn hint<'a>(words: impl Into<String>) -> iced::widget::Text<'a> {
    text(words.into()).size(TEXT_SMALL).color(DIMMED_INK)
}

fn button(label: impl Into<String>, action: Action) -> Element<'static, Message> {
    icara::pill_button(label.into(), Some(send(action))).into()
}

#[cfg(debug_driver)]
impl App {
    pub(crate) fn debug_assistant(&self, arg: &str) -> Option<Message> {
        let mut args = arg.splitn(3, '=');
        let action = args.next()?;
        let label = args.next().unwrap_or_default().replace('_', " ");
        let channel = || {
            self.assistants
                .auth
                .connections()
                .find(|c| c.label == label)
                .map(|c| c.id)
        };
        Some(send(match action {
            "" => Action::Open,
            "on" => Action::Enable,
            "off" => Action::Disable,
            "select" => {
                let at = args.next()?.parse::<usize>().ok()?.checked_sub(1)?;
                let target = self.assistant_targets().into_iter().nth(at)?;
                Action::DriveChoice(channel()?, request::Driven::Project(target))
            }
            "choose" => {
                let role = match args.next()? {
                    "view" => Role::View,
                    "own" => Role::Own,
                    "main" => Role::Main,
                    _ => return None,
                };
                Action::DriveChoice(channel()?, request::Driven::Role(role))
            }
            "view" => Action::Drive(channel()?, Some(Role::View)),
            "own" => Action::Drive(channel()?, Some(Role::Own)),
            "main" => Action::Drive(channel()?, Some(Role::Main)),
            "confirm" => Action::Drive(channel()?, None),
            "answer" => Action::Answer(channel()?),
            "back" => Action::Back,
            "next" => Action::NextRequest,
            "fold" => Action::Fold(!self.assistants.folded),
            "later" => Action::Later(self.assistants.done.first()?.id),
            "changes" => Action::SeeChanges(self.assistants.done.first()?.id),
            "stop" => Action::Stop(channel()?),
            "export" => {
                let id = channel()?;
                let handle = self.assistants.auth.export(id)?.1.handle;
                Action::ExportTo(id, handle, args.next()?.into())
            }
            _ => return None,
        }))
    }
}
