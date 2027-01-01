//! The workspace as the shell sees it: its messages, and how the sheet on screen catches up with
//! the drawing.

use crate::dialog::{Dialog, List};
use crate::dimension_dialog::DimensionMessage;
use crate::export::{ExportDialog, ExportMessage};
use crate::layout::{wanted, Laid};
use crate::lines::Trouble;
use crate::list_dialog::ListMessage;
use crate::place::fine;
use crate::sheet_dialog::SheetMessage;
use crate::sheet_view::{Place, Sheet, SheetPlugin, SheetRequest, SheetState, Tool};
use crate::tool_help;
use crate::view_dialog::ViewMessage;
use crate::{says, Cx, DrawingWorkspace, Shared, ViewCx};
use drawing_module::tool::{self, DimensionEdit, DrawingTool, NoteEdit, Refusal, Writes};
use drawing_module::{Drawing, DrawingModule, DrawingTransaction, Scale, TitleField};
use iced::keyboard::{key::Named, Key, Modifiers};
use model_io::sheet::Frame;
use project::{ChangeBuilder, DataId, ProjectView};
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;
use viewport::gesture::Pointer;
use workspace::{
    ChangeName, DialogPlace, Embedding, History, Panels, Read, RestoreError, Workspace,
};
use workspace_kit::history::{change_name, draft_notice, reached_notice};
use workspace_kit::kinds::Drawn;
use workspace_kit::view_frame::{bottom_with_suggestion_bar, dialog_cover, MARGIN};
use workspace_kit::views::open_dialog_tip;

#[derive(Debug, Clone)]
pub enum Message {
    Poll,
    /// Opens the dialog of a new view.
    AddView,
    /// Opens the dialog of the first view of a new sheet.
    AddSheet,
    /// Opens the dialog of a new side view.
    AddSide,
    /// Opens the dialog of a new section.
    AddSection,
    EditView(Uuid),
    /// Opens the dialog of the sheet.
    EditSheet(Uuid),
    /// Puts the sheet at a place among the others, counted from 0.
    MoveSheet(Uuid, usize),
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
    /// Opens the dialog of a new parts list.
    AddPartsList,
    EditPartsList(Uuid),
    /// Deletes the sheet, view, dimension, note or parts list.
    Delete(Uuid),
    /// Opens what the view shows in a tab of its own.
    OpenSource(Uuid),
    ShowSheet(Uuid),
    /// Selects the view, dimension, note or parts list and shows its sheet.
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
    PartsList(ListMessage),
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
            Message::AddSheet => self.add_sheet(cx),
            Message::MoveSheet(id, place) => self.move_sheet(cx, id, place),
            Message::AddSide => self.add_side(cx),
            Message::AddSection => self.add_section(cx),
            Message::EditSheet(id) => self.edit_sheet(cx, id),
            Message::EditTitle => self.edit_title(cx),
            Message::EditView(id) => self.edit_view(cx, id),
            Message::AddDimension => self.add_dimension(cx),
            Message::EditDimension(id) => self.edit_dimension(cx, id, false),
            Message::LooksRight(id) => self.looks_right(cx, id),
            Message::PickAgain(id) => self.edit_dimension(cx, id, true),
            Message::AddNote => self.add_note(cx),
            Message::EditNote(id) => self.edit_note(cx, id),
            Message::AddPartsList => self.add_list(cx),
            Message::EditPartsList(id) => self.edit_list(cx, id),
            Message::Delete(id) => self.delete(cx, id),
            Message::OpenSource(id) => {
                let Some((source, _)) = Self::drawing(cx.view, self.data).seen(id) else {
                    return;
                };
                if let Some(document) = cx.view.owner_of(source) {
                    cx.request(workspace::Request::OpenTab {
                        document,
                        data: source,
                        select: None,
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
                    let lists = sheet.parts_tables().iter().map(|list| list.id);
                    let others = dimensions.chain(notes).chain(lists);
                    views.chain(others).any(|held| held == id)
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

    fn move_sheet(&self, cx: &mut Cx<'_>, id: Uuid, place: usize) {
        if self.busy() {
            return;
        }
        if let Ok(writes) = self.tool(&cx.read()).move_sheet(id, place) {
            self.commit(cx, writes);
        }
    }

    fn delete(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let sheets = Self::drawing(cx.view, self.data).sheets();
        let shown = self.sheet(&cx.read()).map(|sheet| sheet.id);
        if let Some(at) =
            (sheets.iter().position(|sheet| sheet.id == id)).filter(|_| shown == Some(id))
        {
            let beside = sheets
                .get(at + 1)
                .or_else(|| sheets.get(at.checked_sub(1)?));
            if let Some(beside) = beside.map(|sheet| sheet.id) {
                self.show_sheet(cx, beside);
            }
        }
        // One that someone else removed is gone already.
        if let Ok(writes) = self.tool(&cx.read()).remove(id) {
            self.commit(cx, writes);
        }
    }

    fn edit(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        let drawing = Self::drawing(cx.view, self.data);
        if drawing.dimension(id).is_some() {
            self.edit_dimension(cx, id, false);
        } else if drawing.note(id).is_some() {
            self.edit_note(cx, id);
        } else if let Some((list, _)) = Self::listed(&cx.read(), id) {
            self.edit_list(cx, list);
        } else {
            self.edit_view(cx, id);
        }
    }

    /// The edits of the drawing as it is saved.
    pub(crate) fn tool<'a>(&self, cx: &ViewCx<'a>) -> DrawingTool<'a> {
        DrawingTool::new(Self::drawing(cx.view, self.data))
    }

    /// `false` when the project takes no change now.
    pub(crate) fn commit(&self, cx: &mut Cx<'_>, writes: Writes) -> bool {
        self.commit_in(cx, writes, self.data)
    }

    /// [`Self::commit`] into the undo history of `scope`.
    pub(crate) fn commit_in(&self, cx: &mut Cx<'_>, writes: Writes, scope: DataId) -> bool {
        let mut cb = ChangeBuilder::from(&**cx.view);
        let data = (cx.view.open_data_by_id::<DrawingModule>(self.data))
            .expect("the tab closes with its data");
        tool::record(writes, &data, &mut cb);
        cx.commit_in(cb, scope)
    }

    /// Puts the view, dimension, note, parts list or number of one `id` where a drag dropped it.
    fn place(&mut self, cx: &mut Cx<'_>, id: Uuid, at: Place) {
        let gap = Self::state(&cx.read()).and_then(|state| {
            let views = &state.sheet.views;
            let rail = views.iter().find(|view| view.id == id)?.rail?;
            let parent = views.iter().find(|view| view.id == rail.of)?;
            Some(fine(rail.gap_at(parent.at, at)))
        });
        let at = at.map(fine);
        let listed = Self::listed(&cx.read(), id);
        match &mut self.dialog {
            Some(Dialog::Dimension(dialog)) if dialog.id == id => dialog.place(at),
            Some(Dialog::Note(dialog)) if dialog.id == id => dialog.place(at),
            Some(Dialog::View(dialog)) if dialog.id == id => dialog.place(at, gap),
            Some(Dialog::List(dialog)) => {
                if let Some((_, number)) = listed.filter(|(list, _)| *list == dialog.id) {
                    dialog.place(number, at);
                }
            }
            Some(_) => {}
            None => {
                if let Some(writes) = self.place_list(&cx.read(), id, at) {
                    if let Ok(writes) = writes {
                        self.commit(cx, writes);
                    }
                    return;
                }
                let tool = self.tool(&cx.read());
                let drawing = tool.drawing();
                let writes = if drawing.dimension(id).is_some() {
                    let edit = DimensionEdit {
                        at: Some(at),
                        ..DimensionEdit::default()
                    };
                    tool.edit_dimension(id, edit)
                } else if drawing.note(id).is_some() {
                    let edit = NoteEdit {
                        at: Some(at),
                        ..NoteEdit::default()
                    };
                    tool.edit_note(id, edit)
                } else {
                    gap.map_or_else(|| tool.move_view(id, at), |gap| tool.set_gap(id, gap))
                };
                // One that someone else removed during the drag is gone.
                if let Ok(writes) = writes {
                    self.commit(cx, writes);
                }
            }
        }
    }

    /// The sheet of `drawing` on screen, with the others laid out too while a file is to hold them.
    fn placed(&mut self, project: &Arc<ProjectView>, drawing: &Drawing) -> Sheet {
        let shown = self.sheet_of(drawing).map(|sheet| sheet.id);
        let mut before = std::mem::take(&mut self.others);
        let printed = (self.export.as_ref()).is_some_and(ExportDialog::holds_all);
        let others = (drawing.sheets().iter()).filter(|sheet| printed && Some(sheet.id) != shown);
        for sheet in others {
            let document = workspace_kit::documents::source_name(project, self.data);
            let made_of = Frame::of(drawing, sheet, &document);
            let (placed, _) = (self.lines).lay_out(
                (&mut self.dimensions, &mut self.lists),
                project,
                drawing,
                sheet,
            );
            let kept = before.iter().position(|laid| laid.id == sheet.id);
            let kept = kept.map(|at| before.swap_remove(at));
            (self.others).push(Laid::new(sheet.id, placed, made_of, kept));
        }
        let placed = self.placed_on_screen(project, drawing);
        self.lines.keep_shown();
        let kept = |sheet: &drawing_module::Sheet| printed || Some(sheet.id) == shown;
        let dimensions = drawing.sheets().iter().filter(|sheet| kept(sheet));
        let dimensions: HashSet<_> = dimensions
            .flat_map(drawing_module::Sheet::dimensions)
            .map(|dimension| dimension.id)
            .collect();
        self.dimensions.keep(|id| dimensions.contains(&id));
        self.lists.keep(|id| drawing.parts_table(id).is_some());
        placed
    }

    fn placed_on_screen(&mut self, project: &Arc<ProjectView>, drawing: &Drawing) -> Sheet {
        let Some(sheet) = self.sheet_of(drawing) else {
            self.troubles.clear();
            self.frame.clear();
            return Sheet::default();
        };
        let document = workspace_kit::documents::source_name(project, self.data);
        let made_of = Frame::of(drawing, sheet, &document);
        let (mut placed, troubles) = (self.lines).lay_out(
            (&mut self.dimensions, &mut self.lists),
            project,
            drawing,
            sheet,
        );
        self.troubles = troubles;
        self.frame.put_around(&mut placed, made_of);
        placed
    }

    /// What is wrong with the view `id` of the sheet on screen.
    pub(crate) fn status(&self, id: Uuid) -> Option<Trouble> {
        self.troubles.iter().find(|(view, _)| *view == id)?.1
    }

    /// The dialog an undo or redo steps in, `None` when it steps in the document.
    fn stepped(&self, redo: bool) -> Option<&Dialog> {
        (self.dialog.as_ref()).filter(|dialog| !dialog.idle() || dialog.can_step(redo))
    }

    /// Does what the clicks and drags on the sheet asked for.
    fn answer(&mut self, cx: &mut Cx<'_>, requests: Vec<SheetRequest>) {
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
                        dialog.place(at.map(fine));
                    } else if self.draws_cut() {
                        self.draw_cut(&cx.read(), at);
                    } else if self.picks_parts() {
                        self.pick_part(&cx.read(), line);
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
    }

    fn catch_up(&mut self, cx: &mut Cx<'_>) {
        let requests = Self::on_sheet(cx, |s| std::mem::take(&mut s.requests)).unwrap_or_default();
        let dropped = (requests.iter()).any(|request| matches!(request, SheetRequest::Moved(..)));
        self.answer(cx, requests);
        // Another person, an undo or History can take away what a dialog edits.
        let drawing = Self::drawing(cx.view, self.data);
        let read_only = cx.read_only.is_some();
        // A viewer's stays open, as Accept may store it once they may edit again.
        let history = cx.read_only == Some(workspace::ReadOnly::HISTORY);
        self.dialog
            .take_if(|dialog| history || !dialog.applies_to(drawing));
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
        if let Some(Dialog::List(dialog)) = &self.dialog {
            // A new list is previewed with the parts there are.
            if let Some((source, _)) = drawing.seen(dialog.view) {
                self.lists.count(cx.view, source);
            }
        }
        let mut drawing = self.preview(&read);
        let mut wanted: Vec<_> = if (self.export.as_ref()).is_some_and(ExportDialog::holds_all) {
            (drawing.sheets().iter())
                .flat_map(|sheet| wanted(&drawing, sheet))
                .collect()
        } else {
            (self.sheet_of(&drawing)).map_or_default(|sheet| wanted(&drawing, sheet))
        };
        wanted.extend(
            self.export
                .as_ref()
                .and_then(|dialog| dialog.extra_lines(&drawing)),
        );
        self.lines.catch_up(&self.cache, cx.view, &wanted);
        // A new view is placed by its size, which may have come just now.
        if self.dialog.as_ref().is_some_and(Dialog::is_new_view) {
            drawing = self.preview(&read);
        }
        let sheet = self.placed(cx.view, &drawing);
        let edited = self.dialog.as_ref().and_then(Dialog::item);
        let (tool, marked) = match &self.dialog {
            Some(Dialog::Dimension(dialog)) => (dialog.tool(), self.marked(&read, dialog)),
            Some(Dialog::Note(_)) => (Some(Tool::Place), None),
            Some(Dialog::View(_)) if self.draws_cut() => (Some(Tool::Cut), self.marked_cut(&read)),
            Some(Dialog::View(_)) if self.picks_parts() => {
                (Some(Tool::Part), self.marked_part(&read, &sheet))
            }
            _ => (None, None),
        };
        let still = matches!(self.dialog, Some(Dialog::Sheet(_) | Dialog::Title(_)));
        let layout = cx.layout;
        let dialog = self.dialog.is_some().then_some(self.dialog_height);
        let fixed = read_only || still;
        Self::on_sheet(cx, |s| {
            if s.sheet != sheet {
                if s.sheet.size.map(f64::to_bits) != sheet.size.map(f64::to_bits) {
                    s.eye = None;
                }
                s.sheet = sheet;
                // The number of a part's line can be another part's in the new lines.
                if tool == Some(Tool::Part) {
                    s.hovered_line = None;
                }
            }
            s.free = free(s.view_size(), &layout, dialog);
            s.fixed = fixed;
            s.only = edited;
            s.tool = tool;
            if !tool.is_some_and(Tool::takes_line) {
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
    /// The place of a drag that was `dropped` stays, and so does a sheet the user moved. Once the
    /// dialog is closed the sheet goes back.
    fn show_placed(&mut self, cx: &Cx<'_>, dropped: bool) {
        let Some(id) = self.dialog.as_ref().and_then(Dialog::view_id) else {
            if self.view_place.take().is_some() {
                Self::on_sheet(cx, SheetState::cover_again);
            }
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
    const THUMBNAIL_FROM: f32 = 48.0;

    fn open(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self::new(data, cache)
    }

    fn thumbnail(
        cache: Arc<model_cache::ModelCache>,
        view: Arc<ProjectView>,
        data: DataId,
    ) -> Option<Drawn> {
        Some(Box::pin(crate::thumbnail::render(cache, view, data)))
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

    #[allow(clippy::too_many_lines, reason = "one after the other")]
    fn toolbar(&self, cx: &ViewCx<'_>) -> Vec<icara::ToolGroup<Message>> {
        let free = !self.busy();
        let open = |title: &str| {
            let dialog = self.dialog.as_ref();
            dialog.is_some_and(|dialog| dialog.is_new_view() && dialog.title() == title)
        };
        let busy = (!free).then_some(open_dialog_tip());
        let no_parent = self.side_parent(cx).err().map(Refusal::text);
        let sheet = self.sheet(cx).map(|sheet| Message::EditSheet(sheet.id));
        let base = icara::Tool::new(
            icara::Icon::BaseView,
            "Base view",
            open("Base view"),
            free.then_some(Message::AddView),
        )
        .help(Some(tool_help::BASE_VIEW));
        let side = icara::Tool::new(
            icara::Icon::SideView,
            "Side view",
            open("Side view"),
            (free && no_parent.is_none()).then_some(Message::AddSide),
        )
        .help(Some(tool_help::SIDE_VIEW));
        let no_cut = self.no_section(cx).map(Refusal::text);
        let section = icara::Tool::new(
            icara::Icon::Section,
            says::drawing_section(),
            open(says::drawing_section()),
            (free && no_cut.is_none()).then_some(Message::AddSection),
        )
        .help(Some(tool_help::SECTION));
        let paper = icara::Tool::new(
            icara::Icon::Drawing,
            "Sheet",
            matches!(self.dialog, Some(Dialog::Sheet(_))),
            sheet.clone().filter(|_| free),
        )
        .help(Some(tool_help::SHEET));
        let title = icara::Tool::new(
            icara::Icon::TitleBlock,
            "Title block",
            matches!(self.dialog, Some(Dialog::Title(_))),
            (free && sheet.is_some()).then_some(Message::EditTitle),
        )
        .help(Some(tool_help::TITLE_BLOCK));
        let no_view = self.no_view_tip(cx);
        let dimension = icara::Tool::new(
            icara::Icon::Dimension,
            "Dimension",
            matches!(&self.dialog, Some(Dialog::Dimension(dialog)) if dialog.new),
            (free && no_view.is_none()).then_some(Message::AddDimension),
        )
        .help(Some(tool_help::DIMENSION));
        let note = icara::Tool::new(
            icara::Icon::Note,
            "Note",
            matches!(&self.dialog, Some(Dialog::Note(dialog)) if dialog.new),
            (free && sheet.is_some()).then_some(Message::AddNote),
        )
        .help(Some(tool_help::NOTE));
        let no_parts = self.listable(cx).err().map(Refusal::text);
        let list = icara::Tool::new(
            icara::Icon::PartsList,
            says::drawing_parts_list(),
            matches!(&self.dialog, Some(Dialog::List(dialog)) if dialog.new),
            (free && no_parts.is_none()).then_some(Message::AddPartsList),
        )
        .help(Some(tool_help::PARTS_LIST));
        let no_sheet = busy.or_else(|| sheet.is_none().then(|| Refusal::NoSheet.text()));
        vec![
            icara::ToolGroup::new(
                "Views",
                vec![
                    base.key("B")
                        .search_names(&["add view", "insert view", "standard view"])
                        .tip(busy),
                    side.search_names(&["projected view", "projection view"])
                        .tip(busy.or(no_parent)),
                    section
                        .search_names(&["section view", "cut", "cross section"])
                        .tip(busy.or(no_cut)),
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
                    list.search_names(&["bill of materials", "bom", "balloons", "item numbers"])
                        .tip(busy.or(no_parts)),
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
            (self.change_name(cx, &[], changes)).map(|change| change.name)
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
        let held = |redo: bool| (!can(redo) && in_document(redo)).then(|| open_dialog_tip().into());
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
        match key.as_ref() {
            Key::Named(Named::Enter) if self.dialog.is_some() => Some(Message::Confirm),
            Key::Named(Named::Delete | Named::Backspace) if plain && self.dialog.is_none() => {
                Self::selected(cx).map(Message::Delete)
            }
            Key::Character("b") if plain => Some(Message::AddView),
            Key::Character("d") if plain => Some(Message::AddDimension),
            Key::Character("n") if plain => Some(Message::AddNote),
            Key::Character("f") if plain => Some(Message::Fit),
            _ => None,
        }
    }

    fn subscription(&self, cx: &ViewCx<'_>) -> iced::Subscription<Message> {
        let waits = || Self::state(cx).is_some_and(|state| state.waiting());
        // The lines of the sheets that are not on screen.
        let gathers = || self.export.is_some() && !self.lines.all_settled();
        if cx.shown && (waits() || gathers()) {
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
        let reached = self.change_name(&read, &[], changes);
        cx.step_history(redo);
        reached.map(|change| reached_notice(!redo, &change.name))
    }

    fn typed(&self, cx: &ViewCx<'_>) -> Vec<workspace::Typed> {
        let drawing = Self::drawing(cx.view, self.data);
        let dialog = self.dialog.as_ref();
        (dialog
            .and_then(|dialog| dialog.typed(drawing, self.data))
            .into_iter())
        .collect()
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

    fn change_name(
        &self,
        cx: &ViewCx<'_>,
        _others: &[&ProjectView],
        changes: &[project::Change],
    ) -> Option<ChangeName> {
        use module::DataSection;
        let changes = (changes.iter())
            .filter_map(|change| change.transaction::<DrawingModule>())
            .filter(|(data, _)| *data == cx.data)
            .map(|(_, change)| change);
        let named = DrawingTransaction::naming(changes)?;
        Some(change_name(&Drawing::undo_history_name(named)).into())
    }

    fn reads_only(&self, message: &Message) -> bool {
        !matches!(
            message,
            Message::AddView
                | Message::AddSheet
                | Message::MoveSheet(..)
                | Message::AddSide
                | Message::AddSection
                | Message::EditView(_)
                | Message::EditSheet(_)
                | Message::EditTitle
                | Message::AddDimension
                | Message::EditDimension(_)
                | Message::LooksRight(_)
                | Message::PickAgain(_)
                | Message::AddNote
                | Message::EditNote(_)
                | Message::AddPartsList
                | Message::EditPartsList(_)
                | Message::Delete(_)
        )
    }

    fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    fn enter(&mut self, _cx: &mut Cx<'_>) {
        self.lines.retry();
    }

    fn select_object(&mut self, cx: &mut Cx<'_>, object: Option<&serde_json::Value>) -> bool {
        let id = |kind| {
            let id = object.and_then(|object| object.get(kind)?.as_str());
            id.and_then(|id| Uuid::parse_str(id).ok())
        };
        let item = ["view", "dimension", "note", "parts_list"]
            .into_iter()
            .find_map(id);
        let named = item.or_else(|| id("sheet"));
        let drawing = Self::drawing(cx.read().view, self.data);
        let sheet = named.and_then(|id| Some(drawing.sheet_with(id)?.id));
        if let Some(sheet) = sheet {
            self.show_sheet(cx, sheet);
        }
        Self::select(cx, item.filter(|_| sheet.is_some()));
        // A setting of the whole drawing names nothing on it.
        sheet.is_some() || (object.is_some() && named.is_none())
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
