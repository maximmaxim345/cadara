//! The kinds of document the app opens, and what the shell lends the
//! workspace of the tab on screen.

use crate::branch_dialog::DialogMessage;
use crate::project_io::ErrorOn;
use crate::step_import::Place;
use crate::tabs::Tab;
use crate::{home, App, Message};
use assembly_workspace::AssemblyWorkspace;
use drawing_workspace::DrawingWorkspace;
use part_workspace::PartWorkspace;
use project::ModuleId;
use std::path::Path;
use workspace::Request;
use workspace_kit::kinds::{Kind, Kinds, Lend, Show, WorkspaceMessage, WorkspaceState};

/// The Part workspace, modeling one design.
pub const PART: Kind = Kind::of_workspace::<PartWorkspace>();
/// The Assembly workspace, placing and joining parts.
pub const ASSEMBLY: Kind = Kind::of_workspace::<AssemblyWorkspace>();
/// The Drawing workspace, laying views of parts and assemblies out on sheets.
pub const DRAWING: Kind = Kind::of_workspace::<DrawingWorkspace>();

/// Every kind of document the app opens, in the order its New menus list them.
const APP_KINDS: &[Kind] = &[PART, ASSEMBLY, DRAWING];

/// The kinds of document the app opens.
#[must_use]
pub const fn kinds() -> Kinds {
    Kinds::new(APP_KINDS)
}

/// The app's kind of data of `module`, `None` for modules no workspace edits.
#[must_use]
pub fn kind_of(module: ModuleId) -> Option<Kind> {
    kinds().of(module)
}

/// The drafts open in `view` of `branch`, as the workspaces of the shell keep them.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn shell_drafts(
    view: &project::ProjectView,
    branch: project::BranchId,
) -> Result<Vec<storage::recovery::OpenDraft>, serde_json::Error> {
    workspace_kit::ui::recovery::kept_drafts(&kinds(), view, branch)
}

/// Pointer events of the workspaces, for events the debug driver replays.
#[cfg(debug_driver)]
pub(crate) fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    part_workspace::event(event, status)
        .map(|m| Message::Workspace(WorkspaceMessage::of::<PartWorkspace>(m)))
}

impl App {
    /// History retains the previous model when the selected revision has no such document.
    /// Its workspace receives messages, but the page hides its panels.
    fn workspace_layout(&self) -> workspace::Layout {
        let mut layout = self.shown_page().layout();
        layout.panels_shown &= !self.view_absent();
        layout
    }

    /// Runs `call` on the workspace of the tab on screen, then handles its requests, `None` while no tab is open.
    pub(crate) fn with_workspace<R>(
        &mut self,
        call: impl FnOnce(&mut WorkspaceState, Lend<'_>) -> R,
    ) -> Option<R> {
        self.with_workspace_at(self.active_doc?, call)
    }

    /// Runs `call` on the workspace of the tab at `index`, on screen or not, then handles its requests.
    fn with_workspace_at<R>(
        &mut self,
        index: usize,
        call: impl FnOnce(&mut WorkspaceState, Lend<'_>) -> R,
    ) -> Option<R> {
        let layout = self.workspace_layout();
        let on_top = self.active_doc == Some(index);
        let stamp = self.export_stamp().filter(|_| on_top);
        let mut requests = Vec::new();
        let result = {
            let tab = self.tabs.get_mut(index)?;
            let in_place = tab.in_place();
            let edited = self.autosave.as_ref().map(storage::files::Autosave::path);
            let (project, view) = if let Some(history) = tab.history.as_deref_mut() {
                (&mut history.project, &mut history.view)
            } else if on_top || edited == Some(tab.path.as_path()) {
                (&mut self.project, &mut self.project_view)
            } else {
                let mut open = self.open_projects.iter_mut();
                let open = open.find(|open| open.autosave.path() == tab.path)?;
                (&mut open.project, &mut open.view)
            };
            let lend = Lend {
                path: &tab.path,
                document: tab.document,
                data: tab.data,
                project,
                view,
                reg: &self.reg,
                viewport: &mut tab.viewport,
                shared: &mut **self
                    .shared
                    .get_mut(&tab.workspace.kind().module())
                    .expect("every kind of an open tab has its shared state"),
                thumbnails: self.thumbnails.handles(&tab.path),
                loading: !self.loading_attachments.is_empty(),
                shown: on_top && self.active_tab == home::ActiveTab::Document,
                layout,
                in_place,
                requests: &mut requests,
                read_only: tab.workspace.read_only().cloned(),
                export_stamp: stamp.as_deref(),
            };
            call(&mut tab.workspace, lend)
        };
        for request in requests {
            self.handle_request(request);
        }
        Some(result)
    }

    /// Lets the workspace of the tab at `index` write what closing it would lose, and redraws the
    /// thumbnails that changes.
    pub(crate) fn close_workspace(&mut self, index: usize) {
        let Some((path, data)) = self.tabs.get(index).map(|t| (t.path.clone(), t.data)) else {
            return;
        };
        let before = self.project_view_of(&path).cloned();
        self.with_workspace_at(index, WorkspaceState::close);
        if let Some((before, now)) = before.zip(self.project_view_of(&path).cloned()) {
            self.refresh_recolored_in(&path, &before, &now, Some(data));
        }
    }

    /// Whether a modal dialog on screen, like Export, lets only Undo and Redo through.
    pub(crate) fn history_only(&self) -> bool {
        self.shown_workspace().is_some_and(|(workspace, show)| {
            workspace
                .panels(show)
                .dialog
                .is_some_and(|dialog| dialog.modal)
        })
    }

    /// The workspace of the tab on screen with what the shell lends it to draw, `None` while no tab is open.
    pub(crate) fn shown_workspace(&self) -> Option<(&WorkspaceState, Show<'_>)> {
        self.tab_workspace(self.active_doc?)
    }

    /// The workspace of the tab at `index` with what the shell lends it to draw.
    pub(crate) fn tab_workspace(&self, index: usize) -> Option<(&WorkspaceState, Show<'_>)> {
        self.tab_workspace_in(index, true)
    }

    /// The workspace of the tab at `index` with the project as it is now, also in History.
    pub(crate) fn tab_workspace_now(&self, index: usize) -> Option<(&WorkspaceState, Show<'_>)> {
        self.tab_workspace_in(index, false)
    }

    fn tab_workspace_in(&self, index: usize, history: bool) -> Option<(&WorkspaceState, Show<'_>)> {
        let tab = self.tabs.get(index)?;
        let (project, view) = match tab.history.as_deref().filter(|_| history) {
            Some(history) => (&history.project, &history.view),
            None => self.project_of(&tab.path)?,
        };
        let show = Show {
            path: &tab.path,
            document: tab.document,
            data: tab.data,
            project,
            view,
            reg: &self.reg,
            viewport: &tab.viewport,
            shared: &**self
                .shared
                .get(&tab.workspace.kind().module())
                .expect("every kind of an open tab has its shared state"),
            thumbnails: self.thumbnails.handles(&tab.path),
            loading: !self.loading_attachments.is_empty(),
            shown: self.active_doc == Some(index) && self.active_tab == home::ActiveTab::Document,
            layout: self.workspace_layout(),
            in_place: tab.host.as_ref().map(|host| &host.at),
            read_only: tab.workspace.read_only(),
        };
        Some((&tab.workspace, show))
    }

    /// Routes a workspace message to the workspace of the tab on screen.
    pub(crate) fn update_workspace(&mut self, message: WorkspaceMessage) -> iced::Task<Message> {
        let task = self
            .with_workspace(|workspace, lend| workspace.update(lend, message))
            .map_or_else(iced::Task::none, |task| task.map(Message::Workspace));
        let Some((path, data)) = self.file_wanted.take() else {
            return task;
        };
        iced::Task::batch([task, self.pick_step(&path, Place::Document(data))])
    }

    /// Ends the file error of the tab on screen.
    fn end_tab_error(&mut self) {
        let tab = self.tab().map(Tab::shown);
        if matches!(&self.file_error, Some((_, _, ErrorOn::Tab(on))) if Some(on) == tab.as_ref()) {
            self.file_error = None;
        }
    }

    fn handle_request(&mut self, request: Request) {
        match request {
            Request::OpenTab {
                document,
                data,
                select,
            } => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.open_data(&path, document, data);
                    if let Some(select) = select {
                        self.select_once_open(data, select);
                    }
                }
            }
            Request::OpenComments(data) => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.open_comments(&path, data);
                }
            }
            Request::OpenBranch(branch) => {
                // The question of the branch menu. It has no field to focus.
                drop(self.update_branch_dialog(DialogMessage::Switch(branch)));
            }
            Request::FileError(error) => {
                let on = self
                    .tab()
                    .map_or(ErrorOn::Shell, |tab| ErrorOn::Tab(tab.shown()));
                self.report_error_on(error, on);
            }
            Request::Thumbnails => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.refresh_missing_thumbnails_in(&path);
                }
            }
            Request::FileOpened => self.end_tab_error(),
            Request::Notice(text) => {
                self.end_tab_error();
                self.show_notice(text);
            }
            Request::Refusal(text) => {
                self.handle_request(Request::Notice(text));
                self.shows_refusal = true;
            }
            Request::Changed => {
                if self.shows_refusal {
                    self.shell_notice = None;
                }
            }
            Request::ShowDialogInputs if !self.sheet.collapsed => {}
            Request::ShowDialogInputs | Request::ShortenDialog => {
                self.sheet
                    .update(self.page(), crate::layout::SheetMessage::Set(false));
            }
            Request::ShowView if self.page().small() => self.show_panels(false),
            Request::ShowPanels => self.show_panels(true),
            Request::ShowView => {}
            Request::HideDialogPopover => self.sheet.chip_open = false,
            Request::ImportFile { data } => {
                self.file_wanted = self.project_path().map(|path| (path.to_path_buf(), data));
            }
            Request::EditInPlace { way } => self.edit_in_place(&way),
        }
    }
}
