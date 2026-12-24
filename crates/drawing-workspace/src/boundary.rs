//! The workspace as the shell sees it: its messages, and how the sheet on screen catches up with
//! the drawing.

use crate::lines::{Subject, Trouble};
use crate::sheet_view::{PlacedView, Sheet, SheetPlugin, SheetRequest, SheetState, Shown};
use crate::{Cx, DrawingWorkspace, Shared, ViewCx};
use drawing_module::{
    Direction, Drawing, DrawingModule, DrawingTransaction, Finite, Shows, ViewChange,
};
use iced::keyboard::{key::Named, Key, Modifiers};
use project::{ChangeBuilder, DataId, ProjectView};
use std::sync::Arc;
use uuid::Uuid;
use viewport::gesture::Pointer;
use workspace::{DialogPlace, Embedding, History, Panels, Read, RestoreError, Workspace};
use workspace_kit::history::{change_name, draft_notice, reached_notice};
use workspace_kit::view_frame::{bottom_with_suggestion_bar, MARGIN};

const OPEN_DIALOG_TIP: &str = "Press Accept or Cancel in the open dialog first";

#[derive(Debug, Clone, Copy)]
pub enum Message {
    Poll,
    /// Opens the dialog of a new view.
    AddView,
    EditView(Uuid),
    DeleteView(Uuid),
    /// Opens what the view shows in a tab of its own.
    OpenSource(Uuid),
    ShowSheet(Uuid),
    /// Selects the view and shows its sheet.
    SelectView(Uuid),
    OpenMenu(Uuid, iced::Point),
    CloseMenu,
    ToggleSheets,
    /// Shows the whole sheet.
    Fit,
    Confirm,
    Dialog(DialogMessage),
    DialogResized(f32),
}

/// Messages of the View dialog.
#[derive(Debug, Clone, Copy)]
pub enum DialogMessage {
    /// Opens or closes the list of what the view can show.
    List,
    Show(DataId),
    From(Direction),
    Cancel,
    Accept,
}

/// A view as it shows on the sheet, with the open dialog's inputs in place of its own.
#[derive(Debug, Clone, Copy)]
struct Laid {
    id: Uuid,
    subject: Subject,
    at: [f64; 2],
    scale: drawing_module::Scale,
}

impl DrawingWorkspace {
    fn handle(&mut self, cx: &mut Cx<'_>, message: Message) {
        if !matches!(message, Message::Poll | Message::DialogResized(_)) {
            self.menu = None;
        }
        match message {
            Message::Poll | Message::CloseMenu => {}
            Message::AddView => self.add_view(cx),
            Message::EditView(id) => self.edit_view(cx, id),
            Message::DeleteView(id) => self.delete_view(cx, id),
            Message::OpenSource(id) => {
                let source = match Self::drawing(cx.view, self.data).view(id) {
                    Some((_, view)) => match view.shows {
                        Shows::Model { source, .. } => source,
                        Shows::Side { .. } => return,
                    },
                    None => return,
                };
                if let Some(document) = cx.view.owner_of(source) {
                    cx.request(workspace::Request::OpenTab {
                        document,
                        data: source,
                    });
                }
            }
            Message::ShowSheet(id) => self.show_sheet(cx, id),
            Message::SelectView(id) => {
                let sheet = (Self::drawing(cx.view, self.data).view(id)).map(|(sheet, _)| sheet.id);
                if let Some(sheet) = sheet {
                    self.show_sheet(cx, sheet);
                    Self::select(cx, Some(id));
                }
            }
            Message::OpenMenu(id, at) => self.menu = Some((id, at)),
            Message::ToggleSheets => cx.shared.sheets_collapsed = !cx.shared.sheets_collapsed,
            Message::Fit => {
                Self::on_sheet(cx, |s| s.eye = None);
            }
            Message::Confirm => self.update_dialog(cx, DialogMessage::Accept),
            Message::DialogResized(height) => self.dialog_height = height,
            Message::Dialog(message) => self.update_dialog(cx, message),
        }
    }

    fn on_sheet<R>(cx: &Cx<'_>, change: impl FnOnce(&mut SheetState) -> R) -> Option<R> {
        cx.viewport.state.with_plugin_state_mut(change)
    }

    pub(crate) fn state(cx: &ViewCx<'_>) -> Option<Arc<SheetState>> {
        cx.viewport.state.plugin_state()
    }

    pub(crate) fn selected(cx: &ViewCx<'_>) -> Option<Uuid> {
        Self::state(cx)?.selected
    }

    pub(crate) fn select(cx: &Cx<'_>, view: Option<Uuid>) {
        Self::on_sheet(cx, |s| s.selected = view);
    }

    fn show_sheet(&mut self, cx: &Cx<'_>, id: Uuid) {
        if self.dialog.is_none() && self.sheet(&cx.read()).map(|sheet| sheet.id) != Some(id) {
            self.sheet = Some(id);
            Self::on_sheet(cx, |s| {
                s.eye = None;
                s.selected = None;
            });
        }
    }

    fn delete_view(&self, cx: &mut Cx<'_>, id: Uuid) {
        if self.dialog.is_none() {
            self.commit(cx, DrawingTransaction::RemoveView(id));
        }
    }

    fn commit(&self, cx: &mut Cx<'_>, change: DrawingTransaction) {
        let mut cb = ChangeBuilder::from(&**cx.view);
        cx.view
            .open_data_by_id::<DrawingModule>(self.data)
            .expect("the tab closes with its data")
            .apply_persistent(change, &mut cb);
        cx.commit(cb);
    }

    /// Puts the view `id` where a drag dropped it.
    fn place(&mut self, cx: &mut Cx<'_>, id: Uuid, at: [f64; 2]) {
        // Hundredths of a millimeter are finer than any printer.
        let at = at.map(|at| Finite::try_from((at * 100.0).round() / 100.0).unwrap_or_default());
        if let Some(dialog) = &mut self.dialog {
            if dialog.id == id {
                let choice = dialog.choice;
                dialog.set(crate::view_dialog::Choice {
                    at: Some(at),
                    ..choice
                });
            }
            return;
        }
        let change = ViewChange::SetPlace(at);
        self.commit(cx, DrawingTransaction::EditView { id, change });
    }

    /// The views of the sheet on screen, bottom to top.
    fn laid(&self, cx: &ViewCx<'_>) -> (Option<Uuid>, [f64; 2], Vec<Laid>) {
        let drawing = Self::drawing(cx.view, self.data);
        let lay = |view: &drawing_module::View, scale| match view.shows {
            Shows::Model {
                source,
                direction,
                at,
            } => Some(Laid {
                id: view.id,
                subject: (source, direction),
                at: at.map(Finite::get),
                scale,
            }),
            // Side views come with the pull request that adds them.
            Shows::Side { .. } => None,
        };
        if let Some((sheet, view)) = self.previewed_sheet(cx) {
            let laid = lay(&view, sheet.scale).into_iter().collect();
            return (Some(sheet.id), sheet.size(), laid);
        }
        let Some(sheet) = self.sheet(cx) else {
            return (None, [0.0; 2], Vec::new());
        };
        let mut views: Vec<_> = (sheet.views().iter())
            .filter_map(|view| lay(view, drawing.scale_of(view.id).unwrap_or(sheet.scale)))
            .collect();
        if let Some(dialog) = &self.dialog {
            let choice = dialog.choice;
            let at = (choice.at)
                .unwrap_or_else(|| self.default_place(cx, sheet, dialog.id, choice))
                .map(Finite::get);
            if let Some(source) = choice.source {
                let subject = (source, choice.direction);
                match views.iter_mut().find(|view| view.id == dialog.id) {
                    Some(view) => (view.subject, view.at) = (subject, at),
                    None if dialog.new => views.push(Laid {
                        id: dialog.id,
                        subject,
                        at,
                        scale: sheet.scale,
                    }),
                    None => {}
                }
            }
        }
        (Some(sheet.id), sheet.size(), views)
    }

    /// What is wrong with the view `id` of the sheet on screen.
    pub(crate) fn status(&self, id: Uuid) -> Option<Trouble> {
        self.troubles.iter().find(|(view, _)| *view == id)?.1
    }

    fn catch_up(&mut self, cx: &mut Cx<'_>) {
        let requests = Self::on_sheet(cx, |s| std::mem::take(&mut s.requests)).unwrap_or_default();
        for request in requests {
            match request {
                SheetRequest::Undo => {
                    if !cx.refuses(false) {
                        let notice = self.undo(cx, false);
                        let notice = notice.unwrap_or_else(|| "Nothing to undo".into());
                        cx.request(workspace::Request::Notice(notice));
                    }
                }
                SheetRequest::Moved(id, at) => self.place(cx, id, at),
                SheetRequest::Open(id) => {
                    if !cx.refuses(false) {
                        self.edit_view(cx, id);
                    }
                }
            }
        }
        // Another person, an undo or History can take away what a dialog edits.
        let drawing = Self::drawing(cx.view, self.data);
        self.dialog
            .take_if(|dialog| !dialog.new && drawing.view(dialog.id).is_none() || cx.read_only);
        let read = cx.read();
        let (id, size, laid) = self.laid(&read);
        let wanted: Vec<_> = laid.iter().map(|view| (view.id, view.subject)).collect();
        self.lines.catch_up(&self.cache, cx.view, &wanted);
        let drawn: Vec<_> = (laid.iter())
            .map(|view| self.lines.drawn(view.id, view.subject, view.scale))
            .collect();
        self.troubles = (laid.iter().zip(&drawn))
            .map(|(view, drawn)| (view.id, drawn.trouble))
            .collect();
        let sheet = Sheet {
            id,
            size,
            views: (laid.iter().zip(drawn))
                .map(|(view, drawn)| PlacedView {
                    id: view.id,
                    at: view.at,
                    picture: Shown(drawn.picture),
                    failed: drawn.trouble.is_some(),
                })
                .collect(),
        };
        let edited = self.dialog.as_ref().map(|dialog| dialog.id);
        let layout = cx.layout;
        let dialog = self.dialog.is_some().then_some(self.dialog_height);
        let fixed = cx.read_only;
        Self::on_sheet(cx, |s| {
            if s.sheet != sheet {
                s.sheet = sheet;
            }
            s.free = free(s.view_size(), &layout, dialog);
            s.fixed = fixed;
            s.only = edited;
            s.selected = edited.or(s.selected);
            let views = &s.sheet.views;
            s.selected
                .take_if(|id| views.iter().all(|view| view.id != *id));
        });
    }
}

/// What the floating panels leave of a view of `size`. A floating dialog lies over the sheet, so
/// the sheet stays put when one opens, and only one along a window edge takes room.
fn free(size: iced::Size, layout: &workspace::Layout, dialog: Option<f32>) -> iced::Rectangle {
    let safe = layout.safe_area;
    let mut left = (layout.column).map_or(MARGIN, |column| column.left + column.width + MARGIN);
    let mut top = layout.top;
    let mut bottom = bottom_with_suggestion_bar(layout, layout.bottom, false);
    match (layout.dialog, dialog) {
        (DialogPlace::Bottom { .. }, Some(height)) => bottom = height + layout.bottom,
        (DialogPlace::Side { width, .. }, Some(_)) => left = width + MARGIN,
        (DialogPlace::Chip { at }, Some(height)) => top = at.y + height + MARGIN,
        _ => {}
    }
    let corner = iced::Point::new(safe.left + left, safe.top + top);
    let width = size.width - corner.x - MARGIN - safe.right;
    let height = size.height - corner.y - bottom - safe.bottom;
    iced::Rectangle::new(corner, iced::Size::new(width.max(1.0), height.max(1.0)))
}

impl workspace_kit::kinds::KindWorkspace for DrawingWorkspace {
    type Module = DrawingModule;
    const LABEL: &'static str = "Drawing";
    const DETAIL: &'static str = "Views of parts on paper";
    const ICON: icara::Icon = icara::Icon::Drawing;

    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self::new(data, cache)
    }

    fn shared(
        kinds: &workspace_kit::kinds::Kinds,
        _library: &workspace_kit::ui::library::LibraryState,
        _guards: &workspace_kit::ui::recovery::PreviewGuards,
    ) -> Shared {
        Shared {
            kinds: kinds.clone(),
            ..Shared::default()
        }
    }
}

impl Workspace for DrawingWorkspace {
    type Message = Message;
    type Shared = Shared;

    fn viewport_plugins(&self, _embedding: &Embedding) -> Vec<viewport::DynamicViewportPlugin> {
        vec![viewport::DynamicViewportPlugin::new(SheetPlugin.into())
            .expect("the sheet is a viewport plugin")]
    }

    fn toolbar(&self, _cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        let free = self.dialog.is_none();
        vec![icara::ToolGroup::new(
            "Views",
            vec![icara::Tool::new(
                icara::Icon::BaseView,
                "Base view",
                self.dialog.as_ref().is_some_and(|dialog| dialog.new),
                free.then_some(Message::AddView),
            )
            .key("B")
            .search_names(&["add view", "insert view", "standard view"])
            .tip((!free).then_some(OPEN_DIALOG_TIP))],
        )]
    }

    fn history(&self, cx: &ViewCx<'_>) -> History<Message> {
        let name = |redo| {
            let changes = cx.project.history_changes_in(cx.data, redo);
            self.change_name(cx, changes)
        };
        let dialog = self.dialog.as_ref();
        let in_document = |redo: bool| {
            if redo {
                cx.project.can_redo_in(cx.data)
            } else {
                cx.project.can_undo_in(cx.data)
            }
        };
        let can =
            |redo: bool| dialog.map_or_else(|| in_document(redo), |dialog| dialog.can_step(redo));
        // Only when it is the dialog that keeps the button off.
        let held = |redo: bool| (!can(redo) && in_document(redo)).then_some(OPEN_DIALOG_TIP);
        History {
            label: "Document",
            can_undo: can(false),
            can_redo: can(true),
            undo_tip: held(false),
            redo_tip: held(true),
            undo_name: dialog.is_none().then(|| name(false)).flatten(),
            redo_name: dialog.is_none().then(|| name(true)).flatten(),
            export: None,
            export_tip: None,
            print: None,
            print_tip: None,
            finish: None,
            can_finish: false,
        }
    }

    fn panels<'a>(&'a self, cx: &ViewCx<'a>) -> Panels<'a, Message> {
        self.layers(cx)
    }

    fn update(&mut self, cx: &mut Cx<'_>, message: Message) -> iced::Task<Message> {
        self.handle(cx, message);
        iced::Task::none()
    }

    fn refresh(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        self.catch_up(cx);
        iced::Task::none()
    }

    fn shortcut(&self, cx: &ViewCx<'_>, key: &Key, modifiers: Modifiers) -> Option<Message> {
        let plain = modifiers.is_empty();
        match key.as_ref() {
            Key::Named(Named::Enter) if self.dialog.is_some() => Some(Message::Confirm),
            Key::Named(Named::Delete | Named::Backspace) if plain && self.dialog.is_none() => {
                Self::selected(cx).map(Message::DeleteView)
            }
            Key::Character("b") if plain => Some(Message::AddView),
            Key::Character("f") if plain => Some(Message::Fit),
            _ => None,
        }
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        if cx.shown && Self::state(cx).is_some_and(|state| state.waiting()) {
            iced::window::frames().map(|_| Message::Poll)
        } else {
            iced::Subscription::none()
        }
    }

    fn pointer(&self, viewport: &viewport::Viewport, read: &mut dyn FnMut(Pointer<'_>)) {
        (viewport.state).with_plugin_state_mut(|state: &mut SheetState| read(state.pointer()));
    }

    fn undo(&mut self, cx: &mut Cx<'_>, redo: bool) -> Option<String> {
        if let Some(dialog) = &mut self.dialog {
            let name = dialog.title();
            return dialog.step(redo).then(|| draft_notice(!redo, &name));
        }
        let read = cx.read();
        let changes = cx.project.history_changes_in(cx.data, redo);
        let reached = self.change_name(&read, changes);
        cx.step_history(redo);
        reached.map(|name| reached_notice(!redo, &name))
    }

    fn escape(&mut self, cx: &mut Cx<'_>) -> bool {
        let dropped = Self::on_sheet(cx, |s| s.drag.take().is_some()) == Some(true);
        if dropped || self.menu.take().is_some() || self.escape_dialog(cx) {
            return true;
        }
        Self::on_sheet(cx, |s| s.selected.take().is_some()) == Some(true)
    }

    fn change_name(&self, cx: &ViewCx<'_>, changes: &[project::Change]) -> Option<String> {
        use module::DataSection;
        let transactions = || {
            (changes.iter())
                .filter_map(|change| change.transaction::<DrawingModule>())
                .filter(|(data, _)| *data == cx.data)
        };
        // The first view of a drawing brings its sheet along.
        let (_, named) = transactions()
            .find(|(_, change)| matches!(change, DrawingTransaction::AddView { .. }))
            .or_else(|| transactions().next())?;
        Some(change_name(&Drawing::undo_history_name(named)))
    }

    fn reads_only(&self, message: &Message) -> bool {
        !matches!(
            message,
            Message::AddView | Message::EditView(_) | Message::DeleteView(_)
        )
    }

    fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    fn enter(&mut self, _cx: &mut Cx<'_>) {
        self.lines.retry();
    }

    fn leave(&mut self, cx: &mut Cx<'_>) {
        Self::on_sheet(cx, SheetState::release_pointer);
    }

    fn has_draft(_view: &ProjectView, _data: DataId) -> bool {
        false
    }

    fn kept_draft(_view: &ProjectView, _data: DataId) -> Result<Option<String>, serde_json::Error> {
        Ok(None)
    }

    fn restore_draft(
        _view: &ProjectView,
        _data: DataId,
        _draft: serde_json::Value,
        _held: bool,
        _cb: &mut ChangeBuilder,
    ) -> Result<(), RestoreError> {
        Err(RestoreError::Gone)
    }

    #[cfg(debug_driver)]
    fn debug_message(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        arg: &str,
    ) -> Option<iced::Task<Message>> {
        let message = self.debug_drawing_message(&cx.read(), name, arg)?;
        if !cx.refuses(self.reads_only(&message)) {
            self.handle(cx, message);
        }
        Some(iced::Task::none())
    }

    #[cfg(debug_driver)]
    fn debug_dump(&self, cx: &ViewCx<'_>, _command: &str) -> Vec<String> {
        self.debug_lines(cx)
    }
}
