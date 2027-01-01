//! What the shell lends a workspace for one call.

use project::{
    ApplyError, Change, ChangeBuilder, DataId, DocumentId, LogKey, LogPayload, ModuleRegistry,
    Project, ProjectView,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Something a workspace asks of the shell, handled once its call returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Opens `data` of `document` in its own tab, or shows that tab when it is open, and selects
    /// the instance or copy `select` of an assembly there.
    OpenTab {
        document: DocumentId,
        data: DataId,
        select: Option<uuid::Uuid>,
    },
    /// Opens the tab of this data, or shows it, with the comments of everyone listed.
    OpenComments(DataId),
    /// Asks whether to switch the project to this branch, as History does.
    OpenBranch(project::BranchId),
    /// Shows a failed file operation in the shell's error banner.
    FileError(String),
    /// Ends the tab's file error, since a file opened after it.
    FileOpened,
    /// Renders the missing thumbnails of the project.
    Thumbnails,
    /// Shows a short notice at the bottom of the document page in place of the file error banner.
    Notice(String),
    /// Shows why an action did nothing, like a notice, until a later change of the project.
    Refusal(String),
    /// A change went into the project, which ends the refusal of an action before it.
    Changed,
    /// Opens the dialog's sheet to its short height when it shows only its title row.
    ShowDialogInputs,
    /// Brings the dialog's bottom sheet back to its short height, so the view shows what to pick.
    ShortenDialog,
    /// Closes the popover of a dialog shown as a chip, so the view takes a pick.
    HideDialogPopover,
    /// Closes the drawer on Compact and Phone, so the view shows.
    ShowView,
    /// Asks for a file and imports it into `data`: as a step of a Part, or as documents placed in
    /// an Assembly.
    ImportFile { data: DataId },
    /// Edits the part the instances of `way` lead to from the tab's assembly in place, inside the
    /// tab.
    EditInPlace { way: Vec<uuid::Uuid> },
    /// Shows the side panels, in the drawer on Compact and Phone, so a field in them shows.
    ShowPanels,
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
    /// Why the tab only reads: changes and undo only show it as a notice. User state stays in the
    /// copy a tab in History shows, and with a viewer of somebody else's project.
    pub read_only: Option<ReadOnly>,
    /// The date and time of the earlier state on screen, which an export adds to its file name.
    pub export_stamp: Option<&'a str>,
}

/// Why nothing that writes works in a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadOnly {
    /// Shown as a notice and on hover over a greyed tool.
    pub text: Cow<'static, str>,
    /// Short enough for the line under a menu entry.
    pub short: &'static str,
}

impl ReadOnly {
    /// The tab shows an earlier state in History.
    pub const HISTORY: Self = Self {
        text: Cow::Borrowed("Leave History to edit this document."),
        short: "Read only in History",
    };
}

impl<S> Context<'_, S> {
    /// Whether a message `reads_only` says writes is refused because the tab is
    /// [`Context::read_only`], showing why as a notice when it is.
    ///
    /// The shell asks this of every message, and a workspace asks it again where the view starts
    /// an edit without a message, as its refresh does for a double tap: opening a draft, entering
    /// a sketch.
    pub fn refuses(&mut self, reads_only: bool) -> bool {
        !reads_only && self.tells_read_only()
    }

    /// Whether the tab is [`Context::read_only`], showing why as a notice when it is.
    fn tells_read_only(&mut self) -> bool {
        let Some(why) = &self.read_only else {
            return false;
        };
        let text = why.text.to_string();
        self.request(Request::Notice(text));
        true
    }

    /// Applies `cb` into this data's undo history and refreshes `view`. Shows the reason and
    /// returns `false` when the project takes no change now, which leaves an open draft as it is.
    /// While [`Context::read_only`] only session and shared data apply.
    ///
    /// # Panics
    /// Panics when `cb` was not planned against this project or uses an unregistered module.
    pub fn commit(&mut self, cb: ChangeBuilder) -> bool {
        self.commit_in(cb, self.data)
    }

    /// [`Context::commit`] into the undo history of `scope`, which no tab's Undo steps back when
    /// `scope` is not the data of a tab. False, with the reason shown and nothing applied, when the
    /// project takes no change now.
    ///
    /// # Panics
    /// Panics as [`Context::commit`] does.
    pub fn commit_in(&mut self, cb: ChangeBuilder, scope: DataId) -> bool {
        let writes = cb.writes_log();
        if writes && self.tells_read_only() {
            return false;
        }
        match self.project.apply_changes_in(cb, scope, self.reg) {
            Err(ApplyError::Refused(refusal)) => {
                self.request(Request::FileError(refusal.to_string()));
                return false;
            }
            applied => applied.expect("changes planned against the current view apply"),
        }
        if writes {
            self.request(Request::Changed);
        }
        self.refresh_view();
        true
    }

    /// Applies `cb`, holding only user state, outside every undo history and refreshes `view`.
    /// Shows the reason and applies nothing when the project does not take it.
    ///
    /// # Panics
    /// Panics when `cb` holds more than user state or uses an unregistered module.
    pub fn commit_user_state(&mut self, cb: ChangeBuilder) {
        match self.project.apply_user_state(cb, self.reg) {
            Err(ApplyError::Refused(refusal)) => {
                self.request(Request::FileError(refusal.to_string()));
                return;
            }
            applied => applied.expect("user state of a registered module applies"),
        }
        self.refresh_view();
    }

    /// Steps this data's undo history back, or forward for `redo`, and refreshes `view`. Shows
    /// the reason when the project takes no change now or the tab is [`Context::read_only`].
    pub fn step_history(&mut self, redo: bool) {
        if self.tells_read_only() {
            return;
        }
        if let Some(refusal) = self.project.write_refusal() {
            self.request(Request::FileError(refusal.to_string()));
            return;
        }
        if redo {
            self.project.redo_in(self.data);
        } else {
            self.project.undo_in(self.data);
        }
        self.request(Request::Changed);
        self.refresh_view();
    }

    /// Lets `view` read the file `bytes` before a change adds it to the project ([`Project::hold_attachment`](project::Project::hold_attachment)).
    pub fn hold_attachment(&mut self, bytes: Vec<u8>) -> project::AttachmentId {
        let id = self.project.hold_attachment(bytes);
        self.refresh_view();
        id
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
    pub in_place: Option<&'a crate::InPlace>,
    /// Why the tab only reads, see [`Context::read_only`].
    pub read_only: Option<&'a ReadOnly>,
}

impl<S> ViewContext<'_, S> {
    /// The project right before the changes `removes` names, as those who made them had it,
    /// with everything the heads `seen` reach. `None` when the log holds no such change or only
    /// ones that don't record what their writer had.
    ///
    /// Replays that history from the start, so call it once per removal, not on every refresh.
    #[must_use]
    pub fn view_before(
        &self,
        seen: &[LogKey],
        removes: impl Fn(&Change) -> bool,
    ) -> Option<ProjectView> {
        let mut heads: Vec<LogKey> = self
            .project
            .log()
            .iter()
            .filter(|entry| match entry.payload() {
                LogPayload::Changes(changes) => changes.iter().any(&removes),
                _ => false,
            })
            .filter_map(project::LogEntry::seen)
            .flatten()
            .copied()
            .collect();
        if heads.is_empty() {
            return None;
        }
        heads.extend_from_slice(seen);
        let branch = self.project.current_branch();
        self.project
            .view_at_history(self.reg, branch, &heads, self.project.user())
            .ok()
    }

    /// The `message` a control that writes sends on a press, `None` while
    /// [`ViewContext::read_only`], which greys the control.
    ///
    /// The shell greys what a workspace gives it as tools and menu entries by itself. A control a
    /// workspace draws in a panel of its own takes its message from here.
    #[must_use]
    pub fn writing<M>(&self, message: Option<M>) -> Option<M> {
        message.filter(|_| self.read_only.is_none())
    }

    /// `items` of a menu with every entry `keep` refuses greyed while [`ViewContext::read_only`].
    #[must_use]
    pub fn guard_menu<M>(
        &self,
        items: Vec<icara::MenuItem<M>>,
        keep: impl Fn(&M) -> bool,
    ) -> Vec<icara::MenuItem<M>> {
        let Some(why) = self.read_only else {
            return items;
        };
        items
            .into_iter()
            .map(|item| item.greyed_unless(&keep, why.short))
            .collect()
    }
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
            in_place: self.in_place.as_ref(),
            read_only: self.read_only.as_ref(),
        }
    }
}

impl<S> Read<S> for ViewContext<'_, S> {
    fn read(&self) -> ViewContext<'_, S> {
        *self
    }
}
