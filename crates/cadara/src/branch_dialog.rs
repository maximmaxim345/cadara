//! What History asks before it starts, renames, switches to or deletes a branch
//! (`docs/specs/branches.md` sections 2 to 4). A comment's card asks the same before it switches.

use crate::history_mode::words;
use crate::{App, Message};
use icara::theme::{DIMMED_INK, TEXT_BODY, TEXT_SMALL};
use iced::widget::{column, container, text};
use iced::Length::Fill;
use project::BranchId;
use texts::common::{common_cancel, common_delete, common_rename};
use workspace_kit::ui::library;
use workspace_kit::view_frame::FLOAT_MARGIN;

const NAME_ID: &str = "branch-name";
/// Most width of a confirm.
const WIDTH: f32 = 420.0;

/// The open question.
#[derive(Debug, Clone)]
pub struct BranchDialog {
    asks: Asks,
    /// The project and data of the tab it was opened in.
    tab: (std::path::PathBuf, project::DataId),
    /// Whether that tab was in History.
    in_history: bool,
    /// What the name field holds.
    name: String,
    /// The name was refused.
    refused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    /// The name of a branch starting at the selected point.
    New,
    Rename(BranchId),
    Switch(BranchId),
    Delete(BranchId),
}

/// Messages of the branch dialogs, see `App::update_branch_dialog`.
#[derive(Debug, Clone)]
pub enum DialogMessage {
    /// Asks for the name of a branch from the selected point.
    New,
    Rename(BranchId),
    Switch(BranchId),
    Delete(BranchId),
    /// The name field holds this.
    Name(String),
    Cancel,
    Accept,
}

impl Asks {
    const fn a_name(self) -> bool {
        matches!(self, Self::New | Self::Rename(_))
    }
}

impl App {
    pub(crate) fn update_branch_dialog(&mut self, message: DialogMessage) -> iced::Task<Message> {
        // A review hides the branch buttons and closes before the project leaves its branch.
        let shown = self.shown_history();
        if shown.is_some_and(|history| history.review().is_some()) {
            return iced::Task::none();
        }
        let branches = shown.map(crate::history_mode::HistoryMode::branches);
        let (asks, name) = match message {
            DialogMessage::New | DialogMessage::Rename(_) | DialogMessage::Delete(_)
                if branches.is_none() =>
            {
                return iced::Task::none()
            }
            DialogMessage::New => (Asks::New, free_name(branches.unwrap_or_default())),
            DialogMessage::Rename(branch) => {
                let name = name_of(branches.unwrap_or_default(), branch);
                (Asks::Rename(branch), name)
            }
            DialogMessage::Switch(branch) => (Asks::Switch(branch), String::new()),
            DialogMessage::Delete(branch) => (Asks::Delete(branch), String::new()),
            DialogMessage::Name(name) => {
                if let Some(dialog) = &mut self.branch_dialog {
                    dialog.name = name;
                    dialog.refused = false;
                }
                return iced::Task::none();
            }
            DialogMessage::Cancel => {
                self.branch_dialog = None;
                return iced::Task::none();
            }
            DialogMessage::Accept => {
                self.accept_branch_dialog();
                return iced::Task::none();
            }
        };
        let Some(tab) = self.dialog_tab() else {
            return iced::Task::none();
        };
        self.branch_dialog = Some(BranchDialog {
            asks,
            tab,
            in_history: self.shown_history().is_some(),
            name,
            refused: false,
        });
        self.gallery = None;
        if asks.a_name() {
            icara::system_keyboard::focus(NAME_ID)
                .chain(iced::widget::operation::select_all(NAME_ID))
        } else {
            iced::Task::none()
        }
    }

    /// Whether an open confirm takes every key.
    pub(crate) fn branch_confirm_open(&self) -> bool {
        self.branch_dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.asks.a_name())
    }

    /// Does what the open dialog asks for. A refused name keeps it open.
    fn accept_branch_dialog(&mut self) {
        let Some(mut dialog) = self.branch_dialog.take() else {
            return;
        };
        let Some(path) = self.project_path().map(std::path::Path::to_path_buf) else {
            return;
        };
        let own = match dialog.asks {
            Asks::New => Some(None),
            Asks::Rename(branch) => Some(Some(branch)),
            _ => None,
        };
        let free = own.is_none_or(|own| {
            self.project
                .branch_name_free(&dialog.name, own, &self.reg)
                .unwrap_or(true)
        });
        if !free {
            dialog.refused = true;
            self.branch_dialog = Some(dialog);
            return;
        }
        let done = match dialog.asks {
            Asks::New => {
                let history = self.shown_history();
                let at = history.map(|history| history.fork_point(&self.project));
                self.new_branch(&path, &dialog.name, at)
            }
            Asks::Rename(branch) => self.rename_branch(&path, branch, &dialog.name),
            Asks::Switch(branch) => {
                self.switch_branch_of(&path, branch);
                Ok(())
            }
            Asks::Delete(branch) => self.delete_branch(&path, branch),
        };
        if let Err(e) = done {
            self.report_file_error(e);
        }
    }

    /// The project and data of the tab on screen.
    fn dialog_tab(&self) -> Option<(std::path::PathBuf, project::DataId)> {
        self.tab().map(|tab| (tab.path.clone(), tab.data))
    }

    /// Closes the branch dialog once another tab is on screen or its own entered or left History.
    pub(crate) fn drop_stale_branch_dialog(&mut self) {
        let Some(dialog) = &self.branch_dialog else {
            return;
        };
        let in_history = self.shown_history().is_some();
        if in_history != dialog.in_history || self.dialog_tab().as_ref() != Some(&dialog.tab) {
            self.branch_dialog = None;
        }
    }

    /// The new name typed for a branch in the tab at `index`.
    pub(crate) fn typed_branch_name(&self, index: usize) -> Option<workspace::Typed> {
        let dialog = self.branch_dialog.as_ref()?;
        let tab = &self.tabs[index];
        let Asks::Rename(branch) = dialog.asks else {
            return None;
        };
        if dialog.tab != (tab.path.clone(), tab.data) {
            return None;
        }
        let name = name_of(tab.history.as_ref()?.branches(), branch);
        workspace::Typed::name(name, &dialog.name, move |project, view| {
            !is_deleted(project, view, branch)
        })
    }

    /// Closes the name field of a branch that is deleted.
    pub(crate) fn drop_deleted_branch_name(&mut self) {
        let Some(BranchDialog {
            asks: Asks::Rename(branch),
            tab: (path, _),
            ..
        }) = &self.branch_dialog
        else {
            return;
        };
        let project = self.project_of(path);
        if project.is_some_and(|(project, view)| is_deleted(project, view, *branch)) {
            self.branch_dialog = None;
        }
    }

    /// What a question adds about the drafts of the open branch `open`, nothing while it has none.
    fn drafts_stay_on(&self, open: &str) -> String {
        let drafts = self.project_path().map(|path| self.card_drafts(path));
        if drafts.is_some_and(|drafts| drafts.iter().any(|draft| draft.branch.is_none())) {
            format!(" {}", words::history_drafts(open))
        } else {
            String::new()
        }
    }

    /// The dialog asking for the name of a new branch or of a renamed one.
    pub(crate) fn branch_name_dialog(&self) -> Option<workspace::Dialog<'_, Message>> {
        let dialog = self.branch_dialog.as_ref()?;
        let history = self.shown_history()?;
        let (title, starts, action) = match dialog.asks {
            Asks::New => {
                let project = library::project_name(self.project_path()?);
                let (from, when) = history.fork_start();
                let copy = when.map_or_else(
                    || words::history_copy(&project, &from),
                    |when| words::history_copy_at(&project, &from, when),
                );
                let open = name_of(history.branches(), history.open_branch());
                let drafts = self.drafts_stay_on(&open);
                let starts = format!("{copy}{drafts}");
                (
                    words::history_start().to_owned(),
                    Some(starts),
                    words::history_create(),
                )
            }
            Asks::Rename(branch) => {
                let name = name_of(history.branches(), branch);
                (words::history_rename(name), None, common_rename())
            }
            Asks::Switch(_) | Asks::Delete(_) => return None,
        };
        let input = icara::inline_text(
            NAME_ID,
            &dialog.name,
            |name| Message::BranchDialog(DialogMessage::Name(name)),
            Message::BranchDialog(DialogMessage::Accept),
        )
        .width(Fill);
        let refused = dialog.refused.then(|| {
            text(words::history_name_taken())
                .size(TEXT_SMALL)
                .color(icara::theme::DANGER)
        });
        let field = column![
            text(words::history_name())
                .size(TEXT_SMALL)
                .color(DIMMED_INK),
            icara::system_keyboard(input, &dialog.name),
        ]
        .push(refused)
        .spacing(4);
        let press = |message| Some(Message::BranchDialog(message));
        // The field would keep the first Esc to itself.
        let body = icara::on_escape(
            column![]
                .push(starts.map(|starts| text(starts).size(TEXT_BODY)))
                .push(field)
                .spacing(12),
            Message::BranchDialog(DialogMessage::Cancel),
        );
        let content = icara::Dialog::new(title, body).limit_title().actions(
            (common_cancel(), press(DialogMessage::Cancel)),
            (action, press(DialogMessage::Accept)),
        );
        Some(workspace::Dialog {
            key: icara::dialog::key_of(&NAME_ID),
            ..workspace::Dialog::unmeasured(content)
        })
    }

    /// The confirm of a switch or a deletion in the middle of the window, which takes no press
    /// beside it.
    pub(crate) fn branch_confirm(&self) -> Option<iced::Element<'_, Message>> {
        let dialog = self.branch_dialog.as_ref()?;
        let list = self.project.branch_list_in(&self.project_view);
        let name_of = |id| {
            let name = list.as_ref().and_then(|list| list.name(id));
            name.unwrap_or_else(|| texts::untranslated("Main"))
                .to_owned()
        };
        let (question, explained, action) = match dialog.asks {
            Asks::Switch(branch) => {
                let project = library::project_name(self.project_path()?);
                let to = name_of(branch);
                let open = name_of(self.project.current_branch());
                let drafts = self.drafts_stay_on(&open);
                let explained = format!("{}{drafts}", words::history_switch_effect(&to));
                (
                    words::history_switch_question(project, to),
                    explained,
                    words::history_switch(),
                )
            }
            Asks::Delete(branch) => (
                words::history_delete_question(name_of(branch)),
                words::history_delete_effect().to_owned(),
                common_delete(),
            ),
            Asks::New | Asks::Rename(_) => return None,
        };
        // A heading of more than two lines could leave no room for the rest.
        let long = icara::text_width(&question, icara::theme::TEXT_HEADING) > 1.5 * WIDTH;
        let (heading, question) = if long {
            (action.to_owned(), Some(question))
        } else {
            (question, None)
        };
        let body = column![]
            .push(question.map(|question| text(question).size(TEXT_BODY)))
            .push(text(explained).size(TEXT_BODY))
            .spacing(12);
        let press = |message| Some(Message::BranchDialog(message));
        let footer = icara::dialog_footer(
            (common_cancel(), press(DialogMessage::Cancel)),
            (action, press(DialogMessage::Accept)),
        );
        let panel = icara::shield(icara::dialog::modal(
            icara::footed_panel(heading, icara::scrollable(body).spacing(8.0), footer)
                .max_width(WIDTH),
        ));
        Some(icara::shield(
            container(panel).center(Fill).padding(FLOAT_MARGIN),
        ))
    }
}

/// Whether the branch list of `project` as `view` holds it has `branch` deleted.
fn is_deleted(project: &project::Project, view: &project::ProjectView, branch: BranchId) -> bool {
    let list = project.branch_list_in(view);
    list.is_some_and(|list| list.deleted.contains(&branch))
}

fn name_of(branches: &[project::Branch], id: BranchId) -> String {
    branches.iter().find(|branch| branch.id == id).map_or_else(
        || texts::untranslated("Main").into(),
        |branch| branch.name.clone(),
    )
}

/// The first of "Variant 1", "Variant 2" that no branch has.
fn free_name(branches: &[project::Branch]) -> String {
    (1..=branches.len() + 1)
        .map(|number| format!("{} {number}", texts::untranslated("Variant")))
        .find(|name| {
            let taken = |branch: &project::Branch| branch.name.eq_ignore_ascii_case(name);
            !branches.iter().any(taken)
        })
        .expect("one name more than there are branches")
}
