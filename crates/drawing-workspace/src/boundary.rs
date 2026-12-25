//! The workspace as the shell sees it: its messages, and how the sheet on screen catches up with
//! the drawing.

use crate::dialog::{Dialog, List};
use crate::dimension_dialog::DimensionMessage;
use crate::export::{ExportDialog, ExportMessage};
use crate::lines::{Picture, Trouble};
use crate::place::{fine, misfit};
use crate::sheet_dialog::SheetMessage;
use crate::sheet_view::{
    Place, PlacedDimension, PlacedNote, PlacedView, Rail, Sheet, SheetPlugin, SheetRequest,
    SheetState, Shown, Tool,
};
use crate::view_dialog::ViewMessage;
use crate::{Cx, DrawingWorkspace, Shared, ViewCx};
use drawing_module::{
    DimensionChange, Drawing, DrawingModule, DrawingTransaction, Finite, NoteChange, Scale,
    TitleField, View, ViewChange,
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
    /// Opens the dialog for a new dimension, or closes it before its first pick.
    AddDimension,
    EditDimension(Uuid),
    /// Keeps the dimension measuring what was found in place of what was picked.
    LooksRight(Uuid),
    /// Opens the dialog of the dimension to pick what it measures.
    PickAgain(Uuid),
    /// Opens the dialog for a new note.
    AddNote,
    EditNote(Uuid),
    /// Deletes the view, dimension or note.
    Delete(Uuid),
    /// Opens what the view shows in a tab of its own.
    OpenSource(Uuid),
    ShowSheet(Uuid),
    /// Selects the view, dimension or note and shows its sheet.
    Select(Uuid),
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
    Dimension(DimensionMessage),
    /// A key typed into a line of the note.
    Note(usize, String),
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
            Message::AddDimension => self.add_dimension(cx),
            Message::EditDimension(id) => self.edit_dimension(cx, id, false),
            Message::LooksRight(id) => self.looks_right(cx, id),
            Message::PickAgain(id) => self.edit_dimension(cx, id, true),
            Message::AddNote => self.add_note(cx),
            Message::EditNote(id) => self.edit_note(cx, id),
            Message::Delete(id) => self.delete(cx, id),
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
            Message::Select(id) => {
                let sheets = Self::drawing(cx.view, self.data).sheets();
                let holds = |sheet: &&drawing_module::Sheet| {
                    let views = sheet.views().iter().map(|view| view.id);
                    let dimensions = sheet.dimensions().iter().map(|dimension| dimension.id);
                    let notes = sheet.notes().iter().map(|note| note.id);
                    views.chain(dimensions).chain(notes).any(|held| held == id)
                };
                if let Some(sheet) = sheets.iter().find(holds).map(|sheet| sheet.id) {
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

    pub(crate) fn select(cx: &Cx<'_>, item: Option<Uuid>) {
        Self::on_sheet(cx, |s| s.selected = item);
    }

    pub(crate) fn show_sheet(&mut self, cx: &Cx<'_>, id: Uuid) {
        if !self.busy() && self.sheet(&cx.read()).map(|sheet| sheet.id) != Some(id) {
            self.sheet = Some(id);
            Self::on_sheet(cx, |s| {
                s.eye = None;
                s.selected = None;
            });
        }
    }

    fn delete(&self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let change = if drawing.dimension(id).is_some() {
            DrawingTransaction::RemoveDimension(id)
        } else if drawing.note(id).is_some() {
            DrawingTransaction::RemoveNote(id)
        } else {
            DrawingTransaction::RemoveView(id)
        };
        self.commit(cx, change);
    }

    fn edit(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let drawing = Self::drawing(cx.view, self.data);
        if drawing.dimension(id).is_some() {
            self.edit_dimension(cx, id, false);
        } else if drawing.note(id).is_some() {
            self.edit_note(cx, id);
        } else {
            self.edit_view(cx, id);
        }
    }

    pub(crate) fn commit(&self, cx: &mut Cx<'_>, change: DrawingTransaction) {
        let mut cb = ChangeBuilder::from(&**cx.view);
        cx.view
            .open_data_by_id::<DrawingModule>(self.data)
            .expect("the tab closes with its data")
            .apply_persistent(change, &mut cb);
        cx.commit(cb);
    }

    /// Puts the view, dimension or note `id` where a drag dropped it.
    fn place(&mut self, cx: &mut Cx<'_>, id: Uuid, at: Place) {
        match &mut self.dialog {
            Some(Dialog::Dimension(dialog)) if dialog.id == id => {
                return dialog.place(at.map(fine));
            }
            Some(Dialog::Note(dialog)) if dialog.id == id => return dialog.place(at),
            _ => {}
        }
        let drawing = Self::drawing(cx.view, self.data);
        let moved = if drawing.dimension(id).is_some() {
            let change = DimensionChange::SetPlace(at.map(fine));
            Some(DrawingTransaction::EditDimension { id, change })
        } else if drawing.note(id).is_some() {
            let change = NoteChange::SetPlace(at.map(fine));
            Some(DrawingTransaction::EditNote { id, change })
        } else {
            None
        };
        if let Some(moved) = moved {
            if self.dialog.is_none() {
                self.commit(cx, moved);
            }
            return;
        }
        let gap = Self::state(&cx.read()).and_then(|state| {
            let views = &state.sheet.views;
            let rail = views.iter().find(|view| view.id == id)?.rail?;
            let parent = views.iter().find(|view| view.id == rail.of)?;
            Some(rail.gap_at(parent.at, at))
        });
        let change = gap.map_or_else(
            || ViewChange::SetPlace(at.map(fine)),
            |gap| ViewChange::SetGap(fine(gap)),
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
    fn placed(&mut self, project: &ProjectView, drawing: &Drawing, shown: &[View]) -> Sheet {
        let Some(sheet) = self.sheet_of(drawing) else {
            self.troubles.clear();
            self.dimensions.keep(|_| false);
            self.frame = None;
            return Sheet::default();
        };
        let document = workspace_kit::documents::source_name(project, self.data);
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
            let rail = view.side_of().and_then(|of| {
                let parent = views.iter().find(|view| view.id == of)?;
                drawing.rail(view, size, parent.size)
            });
            let drawn = self.lines.drawn(view, subject, scale);
            let own = (sheet.dimensions().iter()).filter(|dimension| dimension.view == view.id);
            let read = own.filter_map(|dimension| {
                let unit = drawing.length();
                let read = (self.dimensions).read(&self.lines, (subject, scale), unit, dimension);
                Some(PlacedDimension {
                    id: dimension.id,
                    measured: read?,
                    at: dimension.at.map(Finite::get),
                })
            });
            let dimensions = read.collect();
            self.troubles.push((view.id, drawn.trouble));
            views.push(PlacedView {
                id: view.id,
                at,
                size,
                rail,
                label: (drawn.picture.as_ref()).and_then(|_| scale_below(scale, sheet.scale, size)),
                picture: Shown(drawn.picture),
                dimensions,
                failed: drawn.trouble.is_some(),
                misfit: None,
                gone: view.side_of().is_none() && Self::misses_explosion(project, drawing, view.id),
            });
        }
        let misfits: Vec<_> = (views.iter()).map(|v| misfit(size, &views, v)).collect();
        for (view, misfit) in views.iter_mut().zip(misfits) {
            view.misfit = misfit;
        }
        self.lines.keep_shown();
        let has = |id| {
            sheet
                .dimensions()
                .iter()
                .any(|dimension| dimension.id == id)
        };
        self.dimensions.keep(has);
        let notes = sheet.notes().iter().map(|note| PlacedNote {
            id: note.id,
            at: note.at.map(Finite::get),
            lines: model_io::sheet::note(note, [0.0; 2]),
        });
        let notes = notes.collect();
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
            notes,
        }
    }

    /// What is wrong with the view `id` of the sheet on screen.
    pub(crate) fn status(&self, id: Uuid) -> Option<Trouble> {
        self.troubles.iter().find(|(view, _)| *view == id)?.1
    }

    /// The dialog an undo or redo steps in, `None` when it steps in the document.
    fn stepped(&self, redo: bool) -> Option<&Dialog> {
        (self.dialog.as_ref()).filter(|dialog| !dialog.idle() || dialog.can_step(redo))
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
                        self.edit(cx, id);
                    }
                }
                SheetRequest::Clicked { line, at } => {
                    if let Some(Dialog::Note(dialog)) = &mut self.dialog {
                        dialog.place(at);
                    } else {
                        self.pick(cx, line, at);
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
        if let Some(Dialog::Dimension(dialog)) = &mut self.dialog {
            let cursor = Self::state(&read).and_then(|state| state.cursor);
            dialog.pointer = cursor.or(dialog.pointer);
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
        let edited = self.dialog.as_ref().and_then(Dialog::item);
        let (tool, marked) = match &self.dialog {
            Some(Dialog::Dimension(dialog)) => (dialog.tool(), self.marked(&read, dialog)),
            Some(Dialog::Note(_)) => (Some(Tool::Place), None),
            _ => (None, None),
        };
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
            s.tool = tool;
            if tool != Some(Tool::Pick) {
                s.hovered_line = None;
            }
            s.marked = marked;
            s.selected = edited.or(s.selected);
            if s.selected.is_some_and(|id| !s.holds(id)) {
                s.selected = None;
            }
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
        let free = !self.busy();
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
        let no_view = self.no_view_tip(cx);
        let dimension = icara::Tool::new(
            icara::Icon::Dimension,
            "Dimension",
            matches!(&self.dialog, Some(Dialog::Dimension(dialog)) if dialog.new),
            (free && no_view.is_none()).then_some(Message::AddDimension),
        );
        let note = icara::Tool::new(
            icara::Icon::Note,
            "Note",
            matches!(&self.dialog, Some(Dialog::Note(dialog)) if dialog.new),
            (free && sheet.is_some()).then_some(Message::AddNote),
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
                "Annotate",
                vec![
                    dimension
                        .key("D")
                        .search_names(&["measure", "length", "diameter", "radius", "angle"])
                        .tip(busy.or(no_view)),
                    note.key("N")
                        .search_names(&["text", "label", "comment"])
                        .tip(no_sheet),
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
                            "units",
                            "inches",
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
        let in_document = |redo: bool| {
            if redo {
                cx.project.can_redo_in(cx.data)
            } else {
                cx.project.can_undo_in(cx.data)
            }
        };
        let can = |redo: bool| {
            (self.stepped(redo)).map_or_else(|| in_document(redo), |d| d.can_step(redo))
        };
        // Only when it is the dialog that keeps the button off.
        let held = |redo: bool| (!can(redo) && in_document(redo)).then_some(OPEN_DIALOG_TIP);
        History {
            label: "Document",
            can_undo: can(false),
            can_redo: can(true),
            undo_tip: held(false),
            redo_tip: held(true),
            undo_name: (self.stepped(false).is_none())
                .then(|| name(false))
                .flatten(),
            redo_name: (self.stepped(true).is_none()).then(|| name(true)).flatten(),
            export: Some(Message::Export(ExportMessage::Open)),
            export_tip: self.export_blocker(cx),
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
        self.focus_note()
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
                Self::selected(cx).map(Message::Delete)
            }
            Key::Character("b") if plain => Some(Message::AddView),
            Key::Character("s") if plain => Some(Message::AddSide),
            Key::Character("d") if plain => Some(Message::AddDimension),
            Key::Character("n") if plain => Some(Message::AddNote),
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
        let steps = self.stepped(redo).is_some();
        if let Some(dialog) = self.dialog.as_mut().filter(|_| steps) {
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
                | Message::AddDimension
                | Message::EditDimension(_)
                | Message::LooksRight(_)
                | Message::PickAgain(_)
                | Message::AddNote
                | Message::EditNote(_)
                | Message::Delete(_)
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
