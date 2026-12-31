//! The Parts list dialog: whether the view shows the numbers, and the way back for what a drag
//! moved.

use crate::boundary::DialogMessage;
use crate::dialog::{lines, Dialog, Steps};
use crate::panels::name_of;
use crate::sheet_view::PlacedList;
use crate::{says, Cx, DrawingWorkspace, Message, ViewCx};
use assembly_module::AssemblyModule;
use drawing_module::tool::{DrawingTool, PartsTableEdit, Refusal, Writes};
use drawing_module::{Drawing, Finite, Part, PartsTable};
use iced::widget::{column, row, text};
use iced::Element;
use model_io::parts_table::Table;
use project::DataId;
use std::collections::{BTreeMap, BTreeSet};
use uuid::{uuid, Uuid};
use workspace::Read;

/// The undo history of the numbers an export saves. It is no data, so no tab steps back in it.
const PRINTED: DataId = DataId::from_uuid(uuid!("b5440a82-843c-4f2e-9452-36c428ee47c8"));

/// What the dialog can change.
#[derive(Debug, Clone, Copy)]
pub enum ListMessage {
    Balloons(bool),
    /// Puts the list back on the title block.
    ToBlock,
    /// Lets every number find its place again.
    Arrange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Nobody chose a place for a new list yet, which then covers no view where it can.
    pub free: bool,
    pub at: Option<[Finite; 2]>,
    pub balloons: bool,
    pub placed: BTreeMap<u32, [Finite; 2]>,
}

impl Choice {
    fn of(list: &PartsTable, new: bool) -> Self {
        Self {
            free: new,
            at: list.at,
            balloons: list.balloons,
            placed: list.placed.clone(),
        }
    }
}

#[derive(Debug)]
pub struct ListDialog {
    pub id: Uuid,
    /// The view whose parts it lists.
    pub view: Uuid,
    /// The list is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
}

impl ListDialog {
    fn change(&mut self, change: impl FnOnce(&mut Choice)) {
        let mut choice = self.choices.now.clone();
        change(&mut choice);
        self.choices.set(choice);
    }

    pub fn update(&mut self, message: ListMessage) {
        self.change(|choice| match message {
            ListMessage::Balloons(balloons) => choice.balloons = balloons,
            ListMessage::ToBlock => {
                choice.free = false;
                choice.at = None;
            }
            ListMessage::Arrange => choice.placed.clear(),
        });
    }

    /// Takes the place a drag dropped the list or, with its `number`, a circle at.
    pub fn place(&mut self, number: Option<u32>, at: [Finite; 2]) {
        self.change(|choice| {
            if let Some(number) = number {
                choice.placed.insert(number, at);
            } else {
                choice.free = false;
                choice.at = Some(at);
            }
        });
    }

    pub fn applies_to(&self, drawing: &Drawing) -> bool {
        if self.new {
            drawing.view(self.view).is_some() && drawing.parts_table_of(self.view).is_none()
        } else {
            drawing.parts_table(self.id).is_some()
        }
    }

    /// What Accept writes with `tool` for `parts`, those of its assembly, a new list at `place`.
    pub fn changes(
        &self,
        tool: DrawingTool<'_>,
        parts: &[Part],
        place: Option<[Finite; 2]>,
    ) -> Result<Writes, Refusal> {
        let Steps { now, opened, .. } = &self.choices;
        if self.new {
            let edit = PartsTableEdit {
                at: Some(place),
                balloons: Some(now.balloons),
                placed: now.placed.iter().map(|(n, at)| (*n, Some(*at))).collect(),
            };
            return tool.add_parts_table(self.id, self.view, &edit, parts);
        }
        let numbers: BTreeSet<_> = now.placed.keys().chain(opened.placed.keys()).collect();
        let moved = numbers
            .into_iter()
            .map(|number| (*number, now.placed.get(number).copied()))
            .filter(|(number, at)| opened.placed.get(number) != at.as_ref());
        let edit = PartsTableEdit {
            at: (now.at != opened.at).then_some(now.at),
            balloons: (now.balloons != opened.balloons).then_some(now.balloons),
            placed: moved.collect(),
        };
        if edit == PartsTableEdit::default() {
            return Ok(Writes::new());
        }
        tool.edit_parts_table(self.id, edit, parts)
    }
}

impl DrawingWorkspace {
    /// The view a new parts list is of: the one the selected view belongs to, else the first on the
    /// sheet that shows an assembly without a list.
    pub(crate) fn listable(&self, cx: &ViewCx<'_>) -> Result<Uuid, Refusal> {
        let tool = self.tool(cx);
        let drawing = tool.drawing();
        let sheet = self.sheet(cx).ok_or(Refusal::NoSheet)?;
        let assembly = |view: Uuid| {
            let (source, _) = drawing.seen(view)?;
            let assembly = cx.view.open_data_by_id::<AssemblyModule>(source)?;
            (!assembly.persistent.instances().is_empty()).then_some(view)
        };
        let selected = Self::selected(cx).filter(|id| drawing.view(*id).is_some());
        if let Some(selected) = selected {
            let view = tool.check_listable(selected)?;
            return assembly(view).ok_or(Refusal::NoParts);
        }
        let bases = sheet.views().iter().filter(|view| view.parent().is_none());
        let mut refused = Refusal::NoParts;
        for view in bases.filter_map(|view| assembly(view.id)) {
            match tool.check_listable(view) {
                Ok(view) => return Ok(view),
                Err(why) => refused = why,
            }
        }
        Err(refused)
    }

    /// Opens the dialog for a new parts list.
    pub(crate) fn add_list(&mut self, cx: &mut Cx<'_>) {
        if self.busy() {
            return;
        }
        let Ok(view) = self.listable(&cx.read()) else {
            return;
        };
        let id = Uuid::new_v4();
        self.open_list(cx, true, &PartsTable::new(id, view));
    }

    /// Opens the dialog of the parts list `id`.
    pub(crate) fn edit_list(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let list = Self::drawing(cx.view, self.data).parts_table(id).cloned();
        if let Some(list) = list {
            self.open_list(cx, false, &list);
        }
    }

    fn open_list(&mut self, cx: &mut Cx<'_>, new: bool, list: &PartsTable) {
        self.dialog = Some(Dialog::List(ListDialog {
            id: list.id,
            view: list.view,
            new,
            choices: Steps::new(Choice::of(list, new)),
        }));
        cx.request(workspace::Request::ShowView);
    }

    /// The parts the view `view` shows the assembly of.
    fn listed_parts(&self, cx: &ViewCx<'_>, view: Uuid) -> Result<Vec<Part>, String> {
        let seen = Self::drawing(cx.view, self.data).seen(view);
        let (source, _) = seen.ok_or_else(|| Refusal::Gone.text().to_owned())?;
        self.lists.parts(cx.view, source)
    }

    /// What Accept of `dialog` writes with `tool`, nothing for a new list while its parts are
    /// unknown.
    pub(crate) fn list_changes(
        &self,
        cx: &ViewCx<'_>,
        tool: DrawingTool<'_>,
        dialog: &ListDialog,
    ) -> Result<Writes, Refusal> {
        match self.listed_parts(cx, dialog.view) {
            Ok(parts) => dialog.changes(tool, &parts, self.place_of(cx, dialog, parts.len())),
            Err(_) if dialog.new => Ok(Writes::new()),
            Err(_) => dialog.changes(tool, &[], dialog.choices.now.at),
        }
    }

    /// Where the list of `dialog` with so many `parts` goes, `None` for the title block.
    fn place_of(&self, cx: &ViewCx<'_>, dialog: &ListDialog, parts: usize) -> Option<[Finite; 2]> {
        let Choice { free, at, .. } = dialog.choices.now;
        let state = Self::state(cx).filter(|_| free);
        let Some((state, sheet)) = state.zip(self.sheet(cx)) else {
            return at;
        };
        let areas: Vec<_> = (state.sheet.views.iter())
            .map(|view| (view.id, view.area()))
            .collect();
        let views: Vec<_> = areas.iter().map(|(_, area)| *area).collect();
        let drawing = Self::drawing(cx.view, self.data);
        let marks = self.fixed_marks(drawing, sheet, &areas);
        Table::free_place(sheet, parts, &views, &marks)
    }

    /// Whether a new list has nothing to list yet.
    pub(crate) fn lists_nothing(&self, cx: &ViewCx<'_>, dialog: &ListDialog) -> bool {
        dialog.new && self.listed_parts(cx, dialog.view).is_err()
    }

    /// Saves the numbers the parts lists of `sheets` show and that no change of them saved yet, so
    /// that no part ever gets a number that stands on a print of theirs. No Undo takes that back
    /// and no Redo is lost to it. Does nothing for someone who only reads.
    pub(crate) fn save_numbers(&self, cx: &mut Cx<'_>, sheets: &[Uuid]) {
        if cx.read_only.is_some() || cx.project.write_refusal().is_some() {
            return;
        }
        let read = cx.read();
        let tool = self.tool(&read);
        let mut writes = Writes::new();
        for sheet in sheets.iter().filter_map(|id| tool.drawing().sheet(*id)) {
            for list in sheet.parts_tables() {
                let parts = self.listed_parts(&read, list.view).unwrap_or_default();
                let new = tool.edit_parts_table(list.id, PartsTableEdit::default(), &parts);
                writes.then(new.unwrap_or_else(|_| Writes::new()));
            }
        }
        if !writes.is_empty() {
            self.commit_in(cx, writes, PRINTED);
        }
    }

    /// Puts the parts list or the number of one that `id` names where a drag dropped it.
    pub(crate) fn place_list(
        &self,
        cx: &ViewCx<'_>,
        id: Uuid,
        at: [Finite; 2],
    ) -> Option<Result<Writes, Refusal>> {
        let (list, number) = Self::listed(cx, id)?;
        let mut edit = PartsTableEdit::default();
        match number {
            Some(number) => {
                edit.placed.insert(number, Some(at));
            }
            None => edit.at = Some(Some(at)),
        }
        let tool = self.tool(cx);
        let view = tool.drawing().parts_table(list)?.view;
        let parts = self.listed_parts(cx, view).unwrap_or_default();
        Some(tool.edit_parts_table(list, edit, &parts))
    }

    /// The parts list on the sheet `id` names, with the number when that is one of its circles.
    pub(crate) fn listed(cx: &ViewCx<'_>, id: Uuid) -> Option<(Uuid, Option<u32>)> {
        let state = Self::state(cx)?;
        let list = state.list_of(id)?;
        let mut balloons = state.sheet.views.iter().flat_map(|view| &view.balloons);
        let number = balloons.find(|placed| placed.id == id);
        Some((list, number.map(|placed| placed.balloon.number)))
    }

    /// The parts list `id` as it lies on the sheet on screen.
    fn laid_list(cx: &ViewCx<'_>, id: Uuid) -> Option<PlacedList> {
        let state = Self::state(cx)?;
        let mut lists = state.sheet.lists.iter();
        lists.find(|list| list.id == id).cloned()
    }

    /// The inputs of the dialog, and what it says below them.
    pub(crate) fn list_body<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ListDialog,
    ) -> (Element<'a, Message>, Option<Element<'a, Message>>) {
        let drawing = Self::drawing(cx.view, self.data);
        let send = |message| Message::Dialog(DialogMessage::PartsList(message));
        let choice = &dialog.choices.now;
        let parts = self.listed_parts(cx, dialog.view);
        let count = parts.as_ref().map_or(0, Vec::len);
        let back = (self.place_of(cx, dialog, count).is_some()).then(|| send(ListMessage::ToBlock));
        let arrange = !choice.placed.is_empty() && choice.balloons;
        let arrange = arrange.then(|| send(ListMessage::Arrange));
        // Nothing to put back until something was moved.
        let buttons = (back.is_some() || arrange.is_some()).then(|| {
            row![]
                .push(
                    back.map(|back| icara::pill_button(says::drawing_list_to_block(), Some(back))),
                )
                .push(
                    arrange
                        .map(|all| icara::pill_button(says::drawing_balloons_arrange(), Some(all))),
                )
                .spacing(8)
                .wrap()
        });
        let body = column![
            text(says::drawing_list_of(name_of(drawing, dialog.view)))
                .size(icara::theme::TEXT_BODY),
            icara::checkbox(says::drawing_balloons(), choice.balloons, move |on| {
                send(ListMessage::Balloons(on))
            }),
        ]
        .push(buttons)
        .spacing(8);
        let laid = Self::laid_list(cx, dialog.id);
        let why = parts.err();
        let left_over = laid.as_ref().map_or(0, |list| list.table.left_over);
        let refused = why.clone().map(icara::StatusLine::error);
        let left_over = (left_over > 0)
            .then(|| icara::StatusLine::error(says::drawing_list_left_over(left_over)));
        let covered = Self::state(cx).and_then(|state| state.sheet.covered(dialog.id));
        let covered = covered.map(|view| {
            let view = name_of(drawing, view);
            icara::StatusLine::warning(says::drawing_list_on_view(view))
        });
        let status: Vec<_> = (refused.into_iter())
            .chain(left_over)
            .chain(covered)
            .collect();
        let unseen = self.unseen(cx, dialog).filter(|count| *count > 0);
        let hints = std::iter::once(says::drawing_list_hint().to_owned())
            .chain(unseen.map(says::drawing_list_unseen));
        let below = column![]
            .push((!status.is_empty()).then(|| icara::status_block(status)))
            .push(lines(hints.filter(|_| why.is_none())))
            .spacing(4);
        (body.into(), Some(below.into()))
    }

    /// How many parts of the list have no number on the view, `None` while that shows none.
    fn unseen(&self, cx: &ViewCx<'_>, dialog: &ListDialog) -> Option<usize> {
        let parts = self.listed_parts(cx, dialog.view).ok()?.len();
        let state = Self::state(cx)?;
        let view = state
            .sheet
            .views
            .iter()
            .find(|view| view.id == dialog.view)?;
        view.picture.0.as_ref()?;
        let shown = view.balloons.len();
        (dialog.choices.now.balloons && shown > 0).then(|| parts.saturating_sub(shown))
    }
}
