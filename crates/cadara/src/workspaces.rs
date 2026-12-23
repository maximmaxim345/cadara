//! The kinds of document the app opens, and what the shell lends the
//! workspace of the tab on screen.

use crate::project_io::ErrorOn;
use crate::step_import::Place;
use crate::{home, App, Message};
use assembly_workspace::AssemblyWorkspace;
use part_workspace::PartWorkspace;
use project::ModuleId;
use std::path::Path;
use workspace::Request;
use workspace_kit::kinds::{Kind, Kinds, Lend, Show, WorkspaceMessage, WorkspaceState};

/// The Part workspace, modeling one design.
pub const PART: Kind = Kind::of_workspace::<PartWorkspace>();
/// The Assembly workspace, placing and joining parts.
pub const ASSEMBLY: Kind = Kind::of_workspace::<AssemblyWorkspace>();

/// Every kind of document the app opens, in the order its New menus list them.
const APP_KINDS: &[Kind] = &[PART, ASSEMBLY];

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

/// The drafts open in `view`, as the workspaces of the shell keep them.
///
/// # Errors
/// Returns the [`serde_json::Error`] of a draft that fails to serialize.
pub fn shell_drafts(
    view: &project::ProjectView,
) -> Result<Vec<storage::recovery::KeptDraft>, serde_json::Error> {
    workspace_kit::ui::recovery::kept_drafts(&kinds(), view)
}

/// Pointer events of the workspaces, for events the debug driver replays.
#[cfg(debug_driver)]
pub(crate) fn event(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    part_workspace::event(event, status)
        .map(|m| Message::Workspace(WorkspaceMessage::of::<PartWorkspace>(m)))
}

impl App {
    /// Runs `call` on the workspace of the tab on screen, then handles its requests, `None` while no tab is open.
    pub(crate) fn with_workspace<R>(
        &mut self,
        call: impl FnOnce(&mut WorkspaceState, Lend<'_>) -> R,
    ) -> Option<R> {
        let index = self.active_doc?;
        let layout = self.page().layout();
        let stamp = self.export_stamp();
        let mut requests = Vec::new();
        let result = {
            let tab = &mut self.tabs[index];
            let in_place = tab.in_place();
            let (project, view) = match tab.history.as_deref_mut() {
                Some(history) => (&mut history.project, &mut history.view),
                None => (&mut self.project, &mut self.project_view),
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
                thumbnails: self.thumbnails.handles(),
                loading: !self.loading_attachments.is_empty(),
                shown: self.active_tab == home::ActiveTab::Document,
                layout,
                in_place,
                requests: &mut requests,
                read_only: tab.workspace.read_only(),
                export_stamp: stamp.as_deref(),
            };
            call(&mut tab.workspace, lend)
        };
        for request in requests {
            self.handle_request(request);
        }
        Some(result)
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
            thumbnails: self.thumbnails.handles(),
            loading: !self.loading_attachments.is_empty(),
            shown: self.active_doc == Some(index) && self.active_tab == home::ActiveTab::Document,
            layout: self.page().layout(),
            in_place: tab.in_place(),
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

    fn handle_request(&mut self, request: Request) {
        match request {
            Request::OpenTab { document, data } => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.open_data(&path, document, data);
                }
            }
            Request::FileError(error) => {
                let on = self
                    .tab()
                    .map_or(ErrorOn::Shell, |tab| ErrorOn::Tab(tab.data));
                self.report_error_on(error, on);
            }
            Request::Thumbnails => {
                if let Some(path) = self.project_path().map(Path::to_path_buf) {
                    self.refresh_missing_thumbnails_in(&path);
                }
            }
            Request::ForceTouchDensity(forced) => self.force_touch_density(forced),
            Request::Notice(text) => {
                let tab = self.tab().map(|tab| tab.data);
                if matches!(self.file_error, Some((_, _, ErrorOn::Tab(on))) if Some(on) == tab) {
                    self.file_error = None;
                }
                self.show_notice(text);
            }
            Request::ShowDialogInputs if self.sheet.collapsed => {
                self.sheet
                    .update(self.page(), crate::layout::SheetMessage::Set(false));
            }
            Request::ShowView if self.page().small() => self.show_panels(false),
            Request::ShowDialogInputs | Request::ShowView => {}
            Request::HideDialogPopover => self.sheet.chip_open = false,
            Request::ImportFile { data } => {
                self.file_wanted = self.project_path().map(|path| (path.to_path_buf(), data));
            }
            Request::EditInPlace { instance } => self.edit_in_place(instance),
        }
    }
}
