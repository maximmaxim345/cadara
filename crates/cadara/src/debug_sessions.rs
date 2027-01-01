//! What the debug driver does and logs of live sessions.

use crate::session_boxes::{BoxMessage, Field, Typed};
use crate::sessions::{Role, SessionMessage};
use crate::{App, Message};
use session::{Code, GuestSession, HostSession, Name, Relay, ServiceAddress, Settings, Stage};
use std::path::PathBuf;

fn role(word: &str) -> Option<Role> {
    Some(match word {
        "view" => Role::ViewOnly,
        "own" => Role::OwnBranch,
        "shared" => Role::SharedBranches,
        _ => return None,
    })
}

fn name(typed: &str) -> Option<Name> {
    Name::try_from(typed.replace('_', " ")).ok()
}

impl App {
    /// The project of the tab on screen, else the one the Projects page shows.
    fn debug_session_project(&self) -> Option<PathBuf> {
        let path = match self.active_tab {
            crate::home::ActiveTab::Document => self.tab().map(|tab| tab.path.as_path()),
            crate::home::ActiveTab::Projects => self.home_view.project_path(),
        };
        path.map(std::path::Path::to_path_buf)
    }

    /// Maps a debug command on live sessions to its message.
    pub(crate) fn debug_session_message(&self, head: &str, arg: &str) -> Option<Message> {
        let settings = self.sessions.settings();
        let shown = || self.debug_session_project();
        let message = match head {
            "share" => return Some(Message::ToggleShare),
            "signaling" => SessionMessage::Settings(Settings {
                service: if arg.is_empty() {
                    None
                } else {
                    Some(ServiceAddress::parse(arg).ok()?)
                },
                ..settings
            }),
            "relay" if arg.is_empty() => SessionMessage::Settings(Settings {
                relay: None,
                ..settings
            }),
            "relay" => {
                // The address has a colon of its own, and one before a port.
                let mut parts = arg.rsplitn(3, ':');
                let (password, user) = (parts.next()?, parts.next()?);
                let relay = Relay::new(parts.next()?, user, password).ok()?;
                SessionMessage::Settings(Settings {
                    relay: Some(relay),
                    ..settings
                })
            }
            "localnetwork" => SessionMessage::Settings(Settings {
                local_network: arg == "on",
                ..settings
            }),
            "invite" if arg.is_empty() => {
                return Some(Message::SessionBox(BoxMessage::Invite(shown()?)));
            }
            "join" if arg.is_empty() => return Some(Message::SessionBox(BoxMessage::Join)),
            "browserboxes" => return Some(Message::SessionBox(BoxMessage::AsInBrowser)),
            "noway" => {
                let host = if arg.is_empty() {
                    None
                } else {
                    Some(name(arg)?)
                };
                return Some(Message::SessionBox(BoxMessage::NoWay(host)));
            }
            "connection" => return Some(Message::SessionBox(BoxMessage::Settings)),
            "boxtype" => {
                let (field, typed) = arg.split_once(':')?;
                let field = match field {
                    "code" => Field::Code,
                    "name" => Field::Name,
                    "hostservice" => Field::HostService,
                    "service" => Field::Service,
                    "relay" => Field::Relay,
                    "relayuser" => Field::RelayUser,
                    "relaypassword" => Field::RelayPassword,
                    _ => return None,
                };
                let typed = Typed(typed.replace('_', " "));
                return Some(Message::SessionBox(BoxMessage::Type(field, typed)));
            }
            "invite" => SessionMessage::Start(shown()?, name(arg)?),
            "endsession" => SessionMessage::End(shown()?),
            "replacecode" => SessionMessage::ReplaceCode(shown()?),
            "join" => {
                let (code, called) = arg.split_once(':')?;
                let code = Code::parse(&code.replace('_', " ")).ok()?;
                SessionMessage::Join(code, name(called)?, None)
            }
            "hidedraft" => {
                let label = self.others_draft_labels().get(arg.parse::<usize>().ok()?)?;
                return Some(Message::ToggleOthersDraft(label.id));
            }
            "canceljoin" => SessionMessage::CancelJoin,
            "admit" => {
                let (n, rest) = arg.split_once(':')?;
                let (word, the_same) = rest
                    .strip_suffix(":same")
                    .map_or((rest, false), |word| (word, true));
                let path = shown()?;
                let caller = self.debug_request(&path, n)?;
                SessionMessage::Admit(path, caller, role(word)?, the_same)
            }
            "decline" => {
                let path = shown()?;
                let caller = self.debug_request(&path, arg)?;
                SessionMessage::Decline(path, caller)
            }
            "access" => {
                let (n, word) = arg.split_once(':')?;
                let path = shown()?;
                let who = self.debug_participant(&path, n)?;
                SessionMessage::SetRole(path, who, role(word)?)
            }
            "removeguest" => {
                let path = shown()?;
                let who = self.debug_participant(&path, arg)?;
                SessionMessage::Remove(path, who)
            }
            "disconnect" => SessionMessage::Disconnect(shown()?),
            "reconnect" => SessionMessage::Connect(shown()?),
            _ => return None,
        };
        Some(Message::Session(message))
    }

    fn debug_request(&self, path: &std::path::Path, n: &str) -> Option<session::Caller> {
        let requests = self.sessions.host(path)?.requests();
        Some(requests.get(n.parse::<usize>().ok()?)?.caller)
    }

    fn debug_participant(&self, path: &std::path::Path, n: &str) -> Option<project::ParticipantId> {
        let people = self.sessions.host(path)?.participants();
        Some(people.get(n.parse::<usize>().ok()?)?.id)
    }

    pub(crate) fn debug_session_invitation(&self) -> Option<String> {
        self.invitation(&self.debug_session_project()?)
    }

    /// The code of the session the shown project hosts. It goes to a file and never to the log.
    pub(crate) fn debug_session_code(&self) -> Option<String> {
        let host = self.sessions.host(&self.debug_session_project()?)?;
        Some(host.code()?.text())
    }

    /// Whether something a guest of the shown project sent was not read yet.
    pub(crate) fn debug_session_has_message(&mut self) -> bool {
        let path = self.debug_session_project();
        path.is_some_and(|path| self.sessions.has_message(&path))
    }

    /// The lines `dump` logs of the sessions of the shown project and the one being joined.
    pub(crate) fn debug_session_dump(&self) -> Vec<String> {
        let mut lines = self.debug_box_dump();
        if let Some(joining) = self.sessions.joining() {
            lines.push(format!("joining {}", guest_line(joining)));
        }
        let path = self.debug_session_project();
        let Some(path) = path else {
            return lines;
        };
        if let Some(host) = self.sessions.host(&path) {
            host_lines(host, &mut lines);
        }
        if let Some(guest) = self.sessions.guest(&path) {
            lines.push(format!("guest {}", guest_line(guest)));
            let (peer, link) = guest.peer();
            if let (Some(link), Some((project, _))) = (link, self.project_of(&path)) {
                let refused = peer.refused_by(link).map_or(0, sync::Keys::count);
                lines.push(format!(
                    "sync waiting={} refused={refused} looks={}",
                    peer.waiting(link, project).len(),
                    self.sessions
                        .keeping
                        .get(&path)
                        .map_or(0, |keeping| keeping.looks)
                ));
            }
        }
        for (n, label) in self.others_draft_labels().iter().enumerate() {
            lines.push(format!(
                "draft {n} {}: {} hidden={}",
                label.by.as_str(),
                label.does.as_ref().map_or("-", Name::as_str),
                label.hidden
            ));
        }
        if let Some(status) = self.sync_status(&path) {
            let tip = status.tip().replace('\n', " | ");
            lines.push(format!("status {:?}: {tip}", status.text()));
        }
        if let Some((project, _)) = self.project_of(&path) {
            if !lines.is_empty() {
                lines.push(format!("access {:?}", project.access()));
            }
        }
        lines
            .into_iter()
            .map(|line| format!("debug dump session: {line}"))
            .collect()
    }
}

fn host_lines(host: &HostSession, lines: &mut Vec<String>) {
    lines.push(format!(
        "hosting runs={} code={} elsewhere={} stored={}",
        host.runs(),
        host.code().is_some(),
        host.is_elsewhere(),
        host.not_stored().is_none()
    ));
    for (service, state) in host.services() {
        lines.push(format!("service {service:?} {state:?}"));
    }
    for (n, request) in host.requests().iter().enumerate() {
        lines.push(format!(
            "request {n} {} code={}",
            request.person.name.as_str(),
            request.code.as_str()
        ));
    }
    for (n, person) in host.participants().iter().enumerate() {
        let access = match person.access {
            project::Access::View => "view",
            project::Access::OwnBranch(_) => "own",
            project::Access::Edit => "shared",
        };
        lines.push(format!(
            "person {n} {} code={} access={access} connected={} removed={} returns={}",
            person.name,
            person
                .code
                .as_ref()
                .map_or("-", session::RequestCode::as_str),
            person.is_connected,
            person.is_removed,
            person.can_return
        ));
    }
}

fn guest_line(guest: &GuestSession) -> String {
    let host = guest.host().map_or("-", Name::as_str);
    let stage = match guest.stage() {
        Stage::Waiting { code, .. } => format!("waiting code={}", code.as_str()),
        stage => format!("{stage:?}"),
    };
    let progress = guest.progress().map_or_else(String::new, |progress| {
        let ((entries, of_entries), (files, of_files)) = (progress.entries, progress.files);
        format!(" entries={entries}/{of_entries} files={files}/{of_files}")
    });
    format!(
        "host={host} arrived={} stage={stage}{progress}",
        guest.has_arrived()
    )
}
