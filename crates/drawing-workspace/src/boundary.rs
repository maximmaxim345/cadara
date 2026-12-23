//! The workspace as the shell sees it: its messages, and how the sheet on screen catches up with
//! the drawing.

use crate::dialog::{Dialog, List};
use crate::export::{ExportDialog, ExportMessage};
use crate::lines::{Picture, Trouble};
use crate::place::fine;
use crate::sheet_dialog::SheetMessage;
use crate::sheet_view::{
    Place, PlacedView, Rail, Sheet, SheetPlugin, SheetRequest, SheetState, Shown,
};
use crate::view_dialog::ViewMessage;
use crate::{Cx, DrawingWorkspace, Shared, ViewCx};
use drawing_module::{
    Drawing, DrawingModule, DrawingTransaction, Scale, Shows, TitleField, View, ViewChange,
};
use iced::keyboard::{key::Named, Key, Modifiers};
use model_io::sheet::{scale_below, Frame};
use project::{ChangeBuilder, DataId, ProjectView};
use std::sync::Arc;
use uuid::Uuid;
use viewport::gesture::Pointer;
use workspace::{DialogPlace, Embedding, History, Panels, Read, RestoreError, Workspace};
use workspace_kit::history::{change_name, draft_notice, reached_notice};
use workspace_kit::view_frame::{bottom_with_suggestion_bar, dialog_cover, MARGIN};

pub const OPEN_DIALOG_TIP: &str = "Press Accept or Cancel in the open dialog first";
const NO_SHEET_TIP: &str = "Add a view first, which brings the sheet";

#[derive(Debug, Clone)]
pub enum Message {
    Poll,
    /// Opens the dialog of a new view.
    AddView,
    /// Opens the dialog of a new side view.
    AddSide,
    EditView(Uuid),
    /// Opens the dialog of the sheet.
    EditSheet(Uuid),
    /// Opens the dialog of the title block of the sheet on screen.
    EditTitle,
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
    Export(ExportMessage),
    DialogResized(f32),
}

impl From<DialogMessage> for Message {
    fn from(message: DialogMessage) -> Self {
        Self::Dialog(message)
    }
}

impl From<ExportMessage> for Message {
    fn from(message: ExportMessage) -> Self {
        Self::Export(message)
    }
}

/// Messages of the open dialog.
#[derive(Debug, Clone)]
pub enum DialogMessage {
    /// Opens the list, or closes it.
    List(List),
    /// Enter in the field of a typed scale.
    SubmitScale,
    /// `None` takes the scale from the sheet or the view a side view belongs to.
    Scale(Option<Scale>),
    TypeScale(String),
    View(ViewMessage),
    Sheet(SheetMessage),
    /// A key typed into a text of the title block.
    Title(TitleField, String),
    Cancel,
    Accept,
}

/// Where the view of the open dialog was last placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewPlace {
    view: Uuid,
    /// `None` for a new view that isn't on the sheet yet.
    at: Option<Place>,
    /// The dialog showed since it opened, so its height is its own.
    measured: bool,
}

impl DrawingWorkspace {
    fn handle(&mut self, cx: &mut Cx<'_>, message: Message) {
        if !matches!(message, Message::Poll | Message::DialogResized(_)) {
            self.menu = None;
        }
        match message {
            Message::Poll | Message::CloseMenu => {}
            Message::AddView => self.add_view(cx),
            Message::AddSide => self.add_side(cx),
            Message::EditSheet(id) => self.edit_sheet(cx, id),
            Message::EditTitle => self.edit_title(cx),
            Message::EditView(id) => self.edit_view(cx, id),
            Message::DeleteView(id) => self.delete_view(cx, id),
            Message::OpenSource(id) => {
                let Some((source, _)) = Self::drawing(cx.view, self.data).seen(id) else {
                    return;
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
                Self::on_sheet(cx, SheetState::fit);
            }
            Message::Confirm => self.update_dialog(cx, DialogMessage::Accept),
            Message::DialogResized(height) => {
                self.dialog_height = height;
                if let Some(placed) = &mut self.view_place {
                    placed.measured = true;
                }
            }
            Message::Dialog(message) => self.update_dialog(cx, message),
            Message::Export(message) => self.update_export(cx, message),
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

    pub(crate) fn show_sheet(&mut self, cx: &Cx<'_>, id: Uuid) {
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
        let rail = Self::state(&cx.read())
            .and_then(|state| state.sheet.views.iter().find(|view| view.id == id)?.rail);
        let change = rail.map_or_else(
            || ViewChange::SetPlace(at.map(fine)),
            |rail| ViewChange::SetGap(fine((at[rail.axis] - rail.least) * rail.way)),
        );
        if let Some(dialog) = &mut self.dialog {
            if let Dialog::View(dialog) = dialog {
                if dialog.id == id {
                    dialog.place(&change);
                }
            }
            return;
        }
        self.commit(cx, DrawingTransaction::EditView { id, change });
    }

    fn views_on_screen(&self, drawing: &Drawing) -> Vec<View> {
        (self.sheet_of(drawing)).map_or_else(Vec::new, |sheet| sheet.views().to_vec())
    }

    /// The sheet of `drawing` on screen with its views `shown`.
    fn placed(&mut self, view: &ProjectView, drawing: &Drawing, shown: &[View]) -> Sheet {
        let Some(sheet) = self.sheet_of(drawing) else {
            self.troubles.clear();
            self.frame = None;
            return Sheet::default();
        };
        let document = workspace_kit::documents::source_name(view, self.data);
        let made_of = Frame::of(drawing, sheet, &document);
        let places = drawing.places(sheet.id, |view| self.size_of(drawing, view));
        let (id, size, title) = (sheet.id, sheet.size(), sheet.title_block());
        let mut views: Vec<PlacedView> = Vec::new();
        self.troubles.clear();
        for (view, (_, at)) in shown.iter().zip(places) {
            let scale = drawing.scale_of(view.id).unwrap_or(sheet.scale);
            let Some(subject) = Self::subject(drawing, view) else {
                continue;
            };
            let size = self.size_of(drawing, view);
            let rail = match view.shows {
                Shows::Model { .. } => None,
                Shows::Side { of, side, .. } => {
                    views.iter().find(|view| view.id == of).map(|parent| {
                        let (axis, way) = side.toward(drawing.angle());
                        let beside = f64::midpoint(parent.size[axis], size[axis]);
                        Rail {
                            of,
                            axis,
                            way,
                            least: way.mul_add(beside, parent.at[axis]),
                        }
                    })
                }
            };
            let drawn = self.lines.drawn(view.id, subject, scale, view.hidden);
            self.troubles.push((view.id, drawn.trouble));
            views.push(PlacedView {
                id: view.id,
                at,
                size,
                rail,
                label: (drawn.picture.as_ref()).and_then(|_| scale_below(scale, sheet.scale, size)),
                picture: Shown(drawn.picture),
                failed: drawn.trouble.is_some(),
            });
        }
        self.lines.keep_shown();
        let frame = match self.frame.take() {
            Some(kept) if kept.0 == made_of => kept,
            _ => {
                let page = made_of.page();
                let picture = Arc::new(Picture::around(&page));
                (made_of, page, picture)
            }
        };
        let (_, page, picture) = self.frame.insert(frame);
        Sheet {
            id: Some(id),
            size,
            title: Some(title),
            frame: Shown(Some(Arc::clone(picture))),
            texts: page.texts.clone(),
            views,
        }
    }

    /// What is wrong with the view `id` of the sheet on screen.
    pub(crate) fn status(&self, id: Uuid) -> Option<Trouble> {
        self.troubles.iter().find(|(view, _)| *view == id)?.1
    }

    fn catch_up(&mut self, cx: &mut Cx<'_>) {
        let requests = Self::on_sheet(cx, |s| std::mem::take(&mut s.requests)).unwrap_or_default();
        let dropped = (requests.iter()).any(|request| matches!(request, SheetRequest::Moved(..)));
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
                SheetRequest::OpenTitle => {
                    if !cx.refuses(false) {
                        self.edit_title(cx);
                    }
                }
            }
        }
        // Another person, an undo or History can take away what a dialog edits.
        let drawing = Self::drawing(cx.view, self.data);
        let read_only = cx.read_only;
        self.dialog
            .take_if(|dialog| read_only || !dialog.applies_to(drawing));
        let read = cx.read();
        let nothing = self.export_blocker(&read).is_some();
        self.export.take_if(|_| nothing);
        if let Some(export) = &mut self.export {
            export.view.take_if(|id| drawing.view(*id).is_none());
        }
        let mut drawing = self.preview(&read);
        let mut shown = self.views_on_screen(&drawing);
        let wanted: Vec<_> = (shown.iter())
            .filter_map(|view| Some((view.id, Self::subject(&drawing, view)?)))
            .collect();
        self.lines.catch_up(&self.cache, cx.view, &wanted);
        // A new view is placed by its size, which may have come just now.
        if self.dialog.as_ref().is_some_and(Dialog::is_new_view) {
            drawing = self.preview(&read);
            shown = self.views_on_screen(&drawing);
        }
        let sheet = self.placed(cx.view, &drawing, &shown);
        let edited = self.dialog.as_ref().and_then(Dialog::view);
        let still = matches!(self.dialog, Some(Dialog::Sheet(_) | Dialog::Title(_)));
        let layout = cx.layout;
        let dialog = self.dialog.is_some().then_some(self.dialog_height);
        let fixed = cx.read_only || still;
        Self::on_sheet(cx, |s| {
            if s.sheet != sheet {
                if s.sheet.size.map(f64::to_bits) != sheet.size.map(f64::to_bits) {
                    s.eye = None;
                }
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
        self.show_placed(cx, dropped);
    }

    /// Moves the sheet when the open dialog covers its view where the workspace just placed it.
    /// The place of a drag that was `dropped` stays, and so does a sheet the user moved.
    fn show_placed(&mut self, cx: &Cx<'_>, dropped: bool) {
        let Some(id) = self.dialog.as_ref().and_then(Dialog::view) else {
            self.view_place = None;
            return;
        };
        let new = self.dialog.as_ref().is_some_and(Dialog::is_new_view);
        let state = Self::state(&cx.read());
        let view = (state.iter()).find_map(|s| s.sheet.views.iter().find(|view| view.id == id));
        let at = view.map(|view| view.at);
        if self.view_place.is_none_or(|placed| placed.view != id) {
            self.view_place = Some(ViewPlace {
                view: id,
                at: at.filter(|_| !new),
                measured: false,
            });
            Self::on_sheet(cx, |s| s.by_hand = false);
        }
        let (Some(placed), Some(view)) = (&mut self.view_place, view) else {
            return;
        };
        if placed.at == at || !(placed.measured || dropped) {
            return;
        }
        placed.at = at;
        if dropped {
            return;
        }
        let area = view.area();
        let cover = dialog_cover(cx.viewport, &cx.layout, self.dialog_height);
        let floats = matches!(cx.layout.dialog, DialogPlace::Float { .. });
        Self::on_sheet(cx, |s| {
            if s.by_hand || s.drag.is_some() {
                return;
            }
            let size = s.view_size();
            let cover = iced::Rectangle {
                x: cover.x * size.width,
                y: cover.y * size.height,
                width: cover.width * size.width,
                height: cover.height * size.height,
            };
            let mut free = s.free;
            if floats {
                let left = cover.x + cover.width + MARGIN;
                free.width = (free.x + free.width - left).max(1.0);
                free.x = left;
            }
            s.uncover(&area, cover, free);
        });
    }
}

/// What the floating panels leave of a view of `size`. A floating dialog lies over the sheet, which
/// [`DrawingWorkspace::show_placed`] moves when needed, and only one along a window edge takes room.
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

    fn toolbar(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        let free = self.dialog.is_none();
        let open = |title: &str| {
            let dialog = self.dialog.as_ref();
            dialog.is_some_and(|dialog| dialog.is_new_view() && dialog.title() == title)
        };
        let busy = (!free).then_some(OPEN_DIALOG_TIP);
        let no_parent = self.no_parent_tip(cx);
        let sheet = self.sheet(cx).map(|sheet| Message::EditSheet(sheet.id));
        let base = icara::Tool::new(
            icara::Icon::BaseView,
            "Base view",
            open("Base view"),
            free.then_some(Message::AddView),
        );
        let side = icara::Tool::new(
            icara::Icon::SideView,
            "Side view",
            open("Side view"),
            (free && no_parent.is_none()).then_some(Message::AddSide),
        );
        let paper = icara::Tool::new(
            icara::Icon::Drawing,
            "Sheet",
            matches!(self.dialog, Some(Dialog::Sheet(_))),
            sheet.clone().filter(|_| free),
        );
        let title = icara::Tool::new(
            icara::Icon::TitleBlock,
            "Title block",
            matches!(self.dialog, Some(Dialog::Title(_))),
            (free && sheet.is_some()).then_some(Message::EditTitle),
        );
        let no_sheet = busy.or_else(|| sheet.is_none().then_some(NO_SHEET_TIP));
        vec![
            icara::ToolGroup::new(
                "Views",
                vec![
                    base.key("B")
                        .search_names(&["add view", "insert view", "standard view"])
                        .tip(busy),
                    side.key("S")
                        .search_names(&["projected view", "projection view"])
                        .tip(busy.or(no_parent)),
                ],
            ),
            icara::ToolGroup::new(
                "Sheet",
                vec![
                    paper
                        .search_names(&[
                            "paper",
                            "scale",
                            "projection angle",
                            "first angle",
                            "third angle",
                        ])
                        .tip(no_sheet),
                    title
                        .search_names(&["author", "date", "number", "material"])
                        .tip(no_sheet),
                ],
            ),
        ]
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
            export: Some(Message::Export(ExportMessage::Open)),
            export_tip: self.export_blocker(cx),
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
        if self.export.is_some() {
            let enter = matches!(key, Key::Named(Named::Enter));
            return enter.then_some(Message::Export(ExportMessage::Save));
        }
        match key.as_ref() {
            Key::Named(Named::Enter) if self.dialog.is_some() => Some(Message::Confirm),
            Key::Named(Named::Delete | Named::Backspace) if plain && self.dialog.is_none() => {
                Self::selected(cx).map(Message::DeleteView)
            }
            Key::Character("b") if plain => Some(Message::AddView),
            Key::Character("s") if plain => Some(Message::AddSide),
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
        if self.export.as_mut().is_some_and(ExportDialog::close_list) {
            return true;
        }
        let dropped = self.export.take().is_some()
            || Self::on_sheet(cx, |s| s.drag.take().is_some()) == Some(true);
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
            Message::AddView
                | Message::AddSide
                | Message::EditView(_)
                | Message::EditSheet(_)
                | Message::EditTitle
                | Message::DeleteView(_)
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

    fn kept_draft(
        _view: &ProjectView,
        _data: DataId,
    ) -> Result<Option<serde_json::Value>, serde_json::Error> {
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
