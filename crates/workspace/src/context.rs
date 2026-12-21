//! What the shell lends a workspace for one call.

use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Something a workspace asks of the shell, handled once its call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Opens `data` of `document` in its own tab, or shows that tab when it is open.
    OpenTab { document: DocumentId, data: DataId },
    /// Shows a failed file operation in the shell's error banner.
    FileError(String),
    /// Renders the missing thumbnails of the project.
    Thumbnails,
    /// Turns the touch density setting on or off.
    ForceTouchDensity(bool),
    /// Shows a short notice at the bottom of the document page in place of the file error banner.
    Notice(String),
    /// Opens the dialog's sheet to its short height when it shows only its title row.
    ShowDialogInputs,
    /// Closes the popover of a dialog shown as a chip, so the view takes a pick.
    HideDialogPopover,
    /// Closes the drawer on Compact and Phone, so the view shows.
    ShowView,
    /// Edits the source of `instance` of the tab's assembly in place, inside the tab.
    EditInPlace { instance: uuid::Uuid },
}

/// Write access to the data of a tab, for a workspace handling a message.
pub struct Context<'a, S> {
    /// Project folder holding the data.
    pub path: &'a Path,
    pub document: DocumentId,
    pub data: DataId,
    pub project: &'a mut Project,
    pub view: &'a mut Arc<ProjectView>,
    pub reg: &'a ModuleRegistry,
    pub viewport: &'a mut viewport::Viewport,
    pub shared: &'a mut S,
    /// Stored previews of the data of the project.
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    /// Attachments of the project are still being read, so builds may lack them.
    pub loading: bool,
    /// The tab is on screen rather than behind the Projects page.
    pub shown: bool,
    pub layout: crate::Layout,
    /// The instance of an assembly the data is edited at in place, `None` in its own tab.
    pub in_place: Option<crate::InPlace>,
    pub requests: &'a mut Vec<Request>,
}

impl<S> Context<'_, S> {
    /// Applies `cb` into this data's undo history and refreshes `view`.
    ///
    /// # Panics
    /// Panics when `cb` was not planned against this project or uses an unregistered module.
    pub fn commit(&mut self, cb: ChangeBuilder) {
        self.project
            .apply_changes_in(cb, self.data, self.reg)
            .expect("changes planned against the current view apply");
        self.refresh_view();
    }

    /// Applies `cb`, holding only user state, outside every undo history and refreshes `view`.
    ///
    /// # Panics
    /// Panics when `cb` holds more than user state or uses an unregistered module.
    pub fn commit_user_state(&mut self, cb: ChangeBuilder) {
        self.project
            .apply_user_state(cb, self.reg)
            .expect("user state of a registered module applies");
        self.refresh_view();
    }

    /// Steps this data's undo history back, or forward for `redo`, and refreshes `view`.
    pub fn step_history(&mut self, redo: bool) {
        if redo {
            self.project.redo_in(self.data);
        } else {
            self.project.undo_in(self.data);
        }
        self.refresh_view();
    }

    pub fn request(&mut self, request: Request) {
        self.requests.push(request);
    }

    fn refresh_view(&mut self) {
        *self.view = Arc::new(
            self.project
                .create_view(self.reg)
                .expect("modules of an applied change are registered"),
        );
    }
}

/// Shared access to the data and viewport of a tab, whose plugin state a workspace may still change.
pub struct ViewContext<'a, S> {
    /// Project folder holding the data.
    pub path: &'a Path,
    pub document: DocumentId,
    pub data: DataId,
    pub project: &'a Project,
    pub view: &'a Arc<ProjectView>,
    pub reg: &'a ModuleRegistry,
    pub viewport: &'a viewport::Viewport,
    pub shared: &'a S,
    /// Stored previews of the data of the project.
    pub thumbnails: &'a HashMap<DataId, iced::widget::image::Handle>,
    /// Attachments of the project are still being read, so builds may lack them.
    pub loading: bool,
    /// The tab is on screen rather than behind the Projects page.
    pub shown: bool,
    pub layout: crate::Layout,
    /// The instance of an assembly the data is edited at in place, `None` in its own tab.
    pub in_place: Option<crate::InPlace>,
}

impl<S> Clone for ViewContext<'_, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for ViewContext<'_, S> {}

/// Reading the data through either context, so helpers serve updating and drawing alike.
pub trait Read<S> {
    fn read(&self) -> ViewContext<'_, S>;
}

impl<S> Read<S> for Context<'_, S> {
    fn read(&self) -> ViewContext<'_, S> {
        ViewContext {
            path: self.path,
            document: self.document,
            data: self.data,
            project: self.project,
            view: self.view,
            reg: self.reg,
            viewport: self.viewport,
            shared: self.shared,
            thumbnails: self.thumbnails,
            loading: self.loading,
            shown: self.shown,
            layout: self.layout,
            in_place: self.in_place,
        }
    }
}

impl<S> Read<S> for ViewContext<'_, S> {
    fn read(&self) -> ViewContext<'_, S> {
        *self
    }
}
