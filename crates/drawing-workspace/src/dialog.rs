//! The open dialog: its choices with their own undo, previewed on the sheet as the changes Accept
//! writes.

use crate::boundary::DialogMessage;
use crate::dimension_dialog::DimensionDialog;
use crate::note_dialog::NoteDialog;
use crate::panels::{name_of, note};
use crate::sheet_dialog::{self, SheetDialog};
use crate::title_dialog::TitleDialog;
use crate::view_dialog::{self, ViewDialog, ViewMessage};
use crate::{start, Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{Drawing, DrawingModule, DrawingTransaction, Scale};
use iced::widget::{column, container, row};
use iced::{Element, Length};
use model_io::sheet::scale_name;
use module::DataSection;
use project::ChangeBuilder;
use std::borrow::Cow;
use workspace::Read;
use workspace_kit::history::KEEPS_CHANGES;

/// The largest number of a typed scale.
const LARGEST: u32 = 1000;
const REFUSED: &str = "A scale like 3:4 or 1:2.5, up to 1000 in whole numbers.";

/// What a dialog chose so far, and what it chose before.
#[derive(Debug)]
pub struct Steps<C> {
    pub now: C,
    pub opened: C,
    undo: Vec<C>,
    redo: Vec<C>,
    /// The choice from before the typing that goes on.
    typing: Option<C>,
}

impl<C: Clone + PartialEq> Steps<C> {
    pub fn new(choice: C) -> Self {
        Self {
            now: choice.clone(),
            opened: choice,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: None,
        }
    }

    pub fn set(&mut self, choice: C) {
        self.end_typing();
        if choice != self.now {
            self.undo.push(std::mem::replace(&mut self.now, choice));
            self.redo.clear();
        }
    }

    /// Takes the choice a typed text makes, and the one from before the typing for a text that
    /// is refused. All of the typing is one step.
    pub fn type_in(&mut self, choice: Option<C>) {
        let before = self.typing.get_or_insert_with(|| self.now.clone());
        self.now = choice.unwrap_or_else(|| before.clone());
    }

    pub fn end_typing(&mut self) {
        if let Some(before) = self.typing.take().filter(|before| *before != self.now) {
            self.undo.push(before);
            self.redo.clear();
        }
    }

    fn drop_typing(&mut self) {
        if let Some(before) = self.typing.take() {
            self.now = before;
        }
    }

    fn can_step(&self, redo: bool) -> bool {
        let typed = (self.typing.as_ref()).is_some_and(|before| *before != self.now);
        if redo {
            !typed && !self.redo.is_empty()
        } else {
            typed || !self.undo.is_empty()
        }
    }

    /// `true` when there was a choice to step to.
    pub fn step(&mut self, redo: bool) -> bool {
        self.end_typing();
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(choice) = from.pop() else {
            return false;
        };
        to.push(std::mem::replace(&mut self.now, choice));
        true
    }

    fn changed(&self) -> bool {
        self.now != self.opened
    }
}

/// A list that drops down in a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// The parts and assemblies a view can show.
    Sources,
    /// The exploded views of the assembly a view shows.
    Explosions,
    /// The views a side view can belong to.
    Views,
    Scales,
    Papers,
}

/// The list a dialog has open.
#[derive(Debug, Default)]
pub struct Dropped {
    pub list: Option<List>,
    /// The scale being typed below it.
    pub typed: String,
}

#[derive(Debug)]
pub enum Dialog {
    View(ViewDialog),
    Sheet(SheetDialog),
    Title(TitleDialog),
    Dimension(DimensionDialog),
    Note(NoteDialog),
}

/// What a dialog can't do without.
#[derive(Clone, Copy)]
enum Item {
    Sheet(uuid::Uuid),
    View(uuid::Uuid),
    Dimension(uuid::Uuid),
    Note(uuid::Uuid),
}

impl Item {
    fn is_in(self, drawing: &Drawing) -> bool {
        match self {
            Self::Sheet(id) => drawing.sheet(id).is_some(),
            Self::View(id) => drawing.view(id).is_some(),
            Self::Dimension(id) => drawing.dimension(id).is_some(),
            Self::Note(id) => drawing.note(id).is_some(),
        }
    }
}

impl Dialog {
    pub fn can_step(&self, redo: bool) -> bool {
        match self {
            Self::View(dialog) => dialog.choices.can_step(redo),
            Self::Sheet(dialog) => dialog.choices.can_step(redo),
            Self::Title(dialog) => dialog.choices.can_step(redo),
            Self::Dimension(dialog) => dialog.choices.can_step(redo),
            Self::Note(dialog) => dialog.choices.can_step(redo),
        }
    }

    pub fn step(&mut self, redo: bool) -> bool {
        if let Some(dropped) = self.dropped() {
            dropped.typed.clear();
        }
        match self {
            Self::View(dialog) => dialog.choices.step(redo),
            Self::Sheet(dialog) => {
                dialog.side = None;
                dialog.choices.step(redo)
            }
            Self::Title(dialog) => dialog.step(redo),
            Self::Dimension(dialog) => dialog.choices.step(redo),
            Self::Note(dialog) => dialog.step(redo),
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::View(dialog) => dialog.title(),
            Self::Sheet(_) => "Sheet".into(),
            Self::Title(_) => "Title block".into(),
            Self::Dimension(_) => "Dimension".into(),
            Self::Note(_) => "Note".into(),
        }
    }

    /// The view it edits.
    pub const fn view_id(&self) -> Option<uuid::Uuid> {
        match self {
            Self::View(dialog) => Some(dialog.id),
            _ => None,
        }
    }

    /// The view, dimension or note it edits.
    pub const fn item(&self) -> Option<uuid::Uuid> {
        match self {
            Self::View(dialog) => Some(dialog.id),
            Self::Dimension(dialog) => Some(dialog.id),
            Self::Note(dialog) => Some(dialog.id),
            Self::Sheet(_) | Self::Title(_) => None,
        }
    }

    /// Whether `drawing` still holds what it edits or belongs to.
    pub fn applies_to(&self, drawing: &Drawing) -> bool {
        match self {
            Self::View(dialog) => dialog.applies_to(drawing),
            Self::Sheet(dialog) => drawing.sheet(dialog.id).is_some(),
            Self::Title(dialog) => drawing.sheet(dialog.id).is_some(),
            Self::Dimension(dialog) => dialog.applies_to(drawing),
            Self::Note(dialog) if dialog.new => drawing.sheet(dialog.sheet()).is_some(),
            Self::Note(dialog) => drawing.note(dialog.id).is_some(),
        }
    }

    /// What was chosen and typed in it, and which sheet, view, dimension or note of `drawing`, the
    /// data `data`, it is for. `None` while Accept would save nothing.
    pub fn typed(&self, drawing: &Drawing, data: project::DataId) -> Option<workspace::Typed> {
        if self.idle() || !self.changed() {
            return None;
        }
        let first_line = |id| {
            let note = drawing.note(id)?;
            Some(note.text.lines().next().unwrap_or_default().to_owned())
        };
        let (item, text) = match self {
            Self::View(dialog) => (Item::View(dialog.stands_on()?), String::new()),
            Self::Sheet(dialog) => (Item::Sheet(dialog.id), String::new()),
            Self::Title(dialog) => (Item::Sheet(dialog.id), dialog.typed()),
            Self::Dimension(dialog) if dialog.new => (Item::View(dialog.view()?), String::new()),
            Self::Dimension(dialog) => (Item::Dimension(dialog.id), String::new()),
            Self::Note(dialog) => {
                let item = if dialog.new {
                    Item::Sheet(dialog.sheet())
                } else {
                    Item::Note(dialog.id)
                };
                (item, dialog.choices.now.text.clone())
            }
        };
        let about = match item {
            Item::Sheet(id) => drawing.sheet(id)?.name.clone(),
            Item::View(id) => name_of(drawing, id).into(),
            Item::Dimension(_) => self.title(),
            Item::Note(id) => first_line(id)?,
        };
        Some(workspace::Typed {
            about: Some(about),
            text,
            held: Box::new(move |_, view| {
                view.open_data_by_id::<DrawingModule>(data)
                    .is_some_and(|drawing| item.is_in(drawing.persistent))
            }),
        })
    }

    /// Nothing is lost when another dialog takes its place.
    pub const fn idle(&self) -> bool {
        matches!(self, Self::Dimension(dialog) if dialog.idle())
    }

    pub const fn is_new_view(&self) -> bool {
        matches!(self, Self::View(dialog) if dialog.new)
    }

    fn changed(&self) -> bool {
        match self {
            Self::View(dialog) => dialog.choices.changed(),
            Self::Sheet(dialog) => dialog.choices.changed(),
            Self::Title(dialog) => dialog.choices.changed(),
            Self::Dimension(dialog) => dialog.choices.changed(),
            Self::Note(dialog) => dialog.choices.changed(),
        }
    }

    const fn dropped(&mut self) -> Option<&mut Dropped> {
        match self {
            Self::View(dialog) => Some(&mut dialog.dropped),
            Self::Sheet(dialog) => Some(&mut dialog.dropped),
            Self::Title(_) | Self::Dimension(_) | Self::Note(_) => None,
        }
    }

    /// Closes the open list, `false` without one.
    fn close_list(&mut self) -> bool {
        (self.dropped()).is_some_and(|dropped| dropped.list.take().is_some())
    }

    /// Whether what is being typed can't be taken.
    fn refuses(&self) -> bool {
        self.refuses_scale() || matches!(self, Self::Sheet(dialog) if dialog.refuses_side())
    }

    /// Whether the scale being typed is none.
    fn refuses_scale(&self) -> bool {
        let dropped = match self {
            Self::View(dialog) => &dialog.dropped,
            Self::Sheet(dialog) => &dialog.dropped,
            Self::Title(_) | Self::Dimension(_) | Self::Note(_) => return false,
        };
        dropped.list == Some(List::Scales) && refused(&dropped.typed)
    }

    /// Takes the scale `typed` so far.
    fn type_scale(&mut self, typed: String) {
        let scale = read_scale(&typed);
        match self {
            Self::View(dialog) => {
                let now = dialog.choices.now;
                let choice = scale.map(|_| view_dialog::Choice { scale, ..now });
                dialog.choices.type_in(choice);
            }
            Self::Sheet(dialog) => {
                let now = dialog.choices.now;
                let choice = scale.map(|scale| sheet_dialog::Choice { scale, ..now });
                dialog.choices.type_in(choice);
            }
            Self::Title(_) | Self::Dimension(_) | Self::Note(_) => {}
        }
        if let Some(dropped) = self.dropped() {
            dropped.typed = typed;
        }
    }

    /// Ends the typing of a scale, taking it unless it is to `keep` none of it.
    fn end_typing(&mut self, keep: bool) {
        match (self, keep) {
            (Self::View(dialog), true) => dialog.choices.end_typing(),
            (Self::View(dialog), false) => dialog.choices.drop_typing(),
            (Self::Sheet(dialog), true) => dialog.choices.end_typing(),
            (Self::Sheet(dialog), false) => dialog.choices.drop_typing(),
            (Self::Title(_) | Self::Dimension(_) | Self::Note(_), _) => {}
        }
    }

    fn set_scale(&mut self, scale: Option<Scale>) {
        match self {
            Self::View(dialog) => {
                let mut choice = dialog.choices.now;
                choice.scale = scale;
                dialog.choices.set(choice);
            }
            Self::Sheet(dialog) => {
                let mut choice = dialog.choices.now;
                choice.scale = scale.unwrap_or(choice.scale);
                dialog.choices.set(choice);
            }
            Self::Title(_) | Self::Dimension(_) | Self::Note(_) => {}
        }
    }
}

impl DrawingWorkspace {
    /// Whether a dialog keeps the rest of the workspace waiting.
    pub(crate) fn busy(&self) -> bool {
        self.dialog.as_ref().is_some_and(|dialog| !dialog.idle())
    }

    pub(crate) fn update_dialog(&mut self, cx: &mut Cx<'_>, message: DialogMessage) {
        if let DialogMessage::View(ViewMessage::Of(of)) = message {
            self.change_parent(&cx.read(), of);
            return;
        }
        if let DialogMessage::Dimension(message) = message {
            self.update_dimension(message);
            return;
        }
        let before = self.side_chosen();
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match message {
            DialogMessage::List(list) => {
                if let Some(dropped) = dialog.dropped() {
                    dropped.list = (dropped.list != Some(list)).then_some(list);
                    dropped.typed.clear();
                }
                dialog.end_typing(true);
            }
            // The list stays open with what is wrong.
            DialogMessage::SubmitScale if dialog.refuses_scale() => {}
            DialogMessage::SubmitScale => {
                dialog.close_list();
                dialog.end_typing(true);
            }
            DialogMessage::Scale(scale) => {
                dialog.close_list();
                dialog.set_scale(scale);
            }
            DialogMessage::TypeScale(typed) => dialog.type_scale(typed),
            DialogMessage::View(message) => {
                dialog.close_list();
                if let Dialog::View(dialog) = dialog {
                    dialog.update(message);
                }
            }
            DialogMessage::Sheet(message) => {
                dialog.close_list();
                if let Dialog::Sheet(dialog) = dialog {
                    dialog.update(message);
                }
            }
            DialogMessage::Title(field, text) => {
                if let Dialog::Title(dialog) = dialog {
                    dialog.type_in(field, text);
                }
            }
            DialogMessage::Note(line, text) => {
                if let Dialog::Note(dialog) = dialog {
                    dialog.type_in(line, &text);
                }
            }
            DialogMessage::Dimension(_) => {}
            DialogMessage::Cancel => self.dialog = None,
            DialogMessage::Accept => self.accept(cx),
        }
        if self.side_chosen() != before {
            self.make_room(&cx.read());
        }
    }

    /// Esc in the dialog, which keeps one with changes open.
    pub(crate) fn escape_dialog(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(dialog) = &mut self.dialog else {
            return false;
        };
        if dialog.close_list() {
            dialog.end_typing(false);
            return true;
        }
        if let Dialog::Dimension(dimension) = dialog {
            // The next Esc closes it.
            if dimension.drop_picks() {
                return true;
            }
        }
        if dialog.idle() {
            self.dialog = None;
        } else if dialog.changed() {
            cx.request(workspace::Request::Notice(KEEPS_CHANGES.into()));
        } else {
            self.dialog = None;
        }
        true
    }

    /// What Accept writes now.
    fn changes(&self, cx: &ViewCx<'_>) -> Vec<DrawingTransaction> {
        match &self.dialog {
            Some(Dialog::View(dialog)) => self.view_changes(cx, dialog),
            Some(Dialog::Title(dialog)) => dialog.changes(),
            Some(Dialog::Dimension(dialog)) => self.dimension_changes(cx, dialog),
            Some(Dialog::Note(dialog)) => dialog.changes(),
            Some(Dialog::Sheet(dialog)) => dialog.changes(Self::drawing(cx.view, self.data)),
            None => Vec::new(),
        }
    }

    /// The drawing with the choices of the open dialog.
    pub(crate) fn preview<'a>(&self, cx: &ViewCx<'a>) -> Cow<'a, Drawing> {
        let saved = Self::drawing(cx.view, self.data);
        let changes = self.changes(cx);
        if changes.is_empty() {
            return Cow::Borrowed(saved);
        }
        let mut drawing = saved.clone();
        for change in changes {
            drawing.apply(change);
        }
        Cow::Owned(drawing)
    }

    fn can_accept(&self, cx: &ViewCx<'_>) -> bool {
        match &self.dialog {
            Some(Dialog::Dimension(dialog)) if !self.measures_something(cx, dialog) => {
                return false;
            }
            Some(Dialog::Note(dialog)) if dialog.is_empty() => return false,
            _ => {}
        }
        self.blocker(cx).is_none() && !self.dialog.as_ref().is_some_and(Dialog::refuses)
    }

    /// Accept or Enter, which puts the number of a new dimension beside its view.
    fn accept(&mut self, cx: &mut Cx<'_>) {
        if let Some(Dialog::Dimension(dialog)) = &mut self.dialog {
            dialog.pointer = None;
        }
        self.write(cx);
    }

    /// Writes what the dialog chose and closes it.
    pub(crate) fn write(&mut self, cx: &mut Cx<'_>) {
        let read = cx.read();
        if !self.can_accept(&read) {
            return;
        }
        let changes = self.changes(&read);
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        if !changes.is_empty() {
            let mut cb = ChangeBuilder::from(&**cx.view);
            let drawing = (cx.view.open_data_by_id::<DrawingModule>(self.data))
                .expect("the tab closes with its data");
            for change in changes {
                drawing.apply_persistent(change, &mut cb);
            }
            cx.commit(cb);
        }
        match &dialog {
            // The view a new side view belongs to stays selected, so the next one is its side too.
            Dialog::View(view) => Self::select(cx, view.new_side_of().or(Some(view.id))),
            Dialog::Dimension(dimension) if dimension.new => self.next_dimension(dimension),
            _ => {}
        }
    }

    pub(crate) fn dialog_panel<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.dialog.as_ref()?;
        let (key, body, below) = match dialog {
            Dialog::View(dialog) => {
                let (body, below) = self.view_body(cx, dialog);
                (dialog.id, body, below)
            }
            Dialog::Sheet(dialog) => {
                let misplaced = self.misplaced(cx, None).map(icara::StatusLine::warning);
                let below = misplaced.map(|line| icara::status_block([line]));
                (dialog.id, self.sheet_body(cx, dialog), below)
            }
            Dialog::Dimension(dialog) => {
                let (body, below) = self.dimension_body(cx, dialog);
                (dialog.key, body, below)
            }
            Dialog::Note(dialog) => {
                let (body, below) = Self::note_body(dialog);
                (dialog.id, body, below)
            }
            Dialog::Title(dialog) => (
                dialog.id,
                self.title_body(cx, dialog),
                lines(dialog.full().into_iter().chain(dialog.missing())),
            ),
        };
        let accept = Message::Dialog(DialogMessage::Accept);
        let content = icara::Dialog::new(dialog.title(), body)
            .hint(below)
            .actions(
                ("Cancel", Some(Message::Dialog(DialogMessage::Cancel))),
                ("Accept", self.can_accept(cx).then_some(accept)),
            )
            .hold(&key);
        Some(workspace::Dialog::measured(content, &key, |size| {
            Message::DialogResized(size.height)
        }))
    }
}

/// `field` that opens `list`, with `rows` and `foot` below it while it is `open`.
pub fn drop_list<'a>(
    field: icara::SelectionField<'a, Message>,
    list: List,
    open: Option<List>,
    rows: impl FnOnce() -> Vec<Element<'a, Message>>,
    foot: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let toggle = DialogMessage::List(list).into();
    drop_down(field, toggle, open == Some(list), rows, foot)
}

/// `field` that sends `toggle`, with `rows` and `foot` below it while they are `open`.
pub fn drop_down<'a>(
    field: icara::SelectionField<'a, Message>,
    toggle: Message,
    open: bool,
    rows: impl FnOnce() -> Vec<Element<'a, Message>>,
    foot: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let dropped = open.then(|| {
        let rows =
            container(icara::scrollable(column(rows())).height(Length::Shrink)).max_height(230);
        container(column![rows].push(foot).spacing(4))
            .style(icara::theme::panel_style)
            .padding(4)
            .into()
    });
    icara::drop_below(field.on_activate(toggle), dropped)
}

/// The Scale row of a dialog, which shows `now`. `follows` names what it takes its scale from
/// without one of its own.
pub fn scale_field(
    now: Option<Scale>,
    follows: Option<String>,
    open: Option<List>,
    typed: &str,
) -> Element<'_, Message> {
    let choose = |scale| Message::Dialog(DialogMessage::Scale(scale));
    let label = now.map(scale_name).or_else(|| follows.clone());
    let field = icara::selection_field("Scale", label, "Pick a scale");
    let other = icara::value_field("Other", typed, "")
        .on_input(|typed| Message::Dialog(DialogMessage::TypeScale(typed)))
        .on_submit(Message::Dialog(DialogMessage::SubmitScale))
        .error(refused(typed).then_some(REFUSED));
    let rows = || {
        let row = |name: String, chosen, scale| {
            icara::tree_row(icara::RowIcon::Icon(icara::Icon::Drawing), name)
                .selected(chosen)
                .on_press(choose(scale))
                .into()
        };
        let own = follows.map(|name| row(name, now.is_none(), None));
        let standard = start::SCALES.iter().filter_map(|&(paper, model)| {
            let scale = Scale::new(paper, model)?;
            Some(row(scale_name(scale), now == Some(scale), Some(scale)))
        });
        own.into_iter().chain(standard).collect()
    };
    drop_list(field, List::Scales, open, rows, Some(other.into()))
}

/// The scale a person typed, paper first. A decimal like 1:2.5 is the same in whole numbers, 2:5.
pub fn read_scale(typed: &str) -> Option<Scale> {
    // The digits as a whole number, and the 1 with zeros it is to be divided by.
    let read = |number: &str| {
        let (whole, part) = number
            .trim()
            .split_once('.')
            .unwrap_or_else(|| (number.trim(), ""));
        let digits = format!("{whole}{part}");
        let is_number = digits.bytes().all(|digit| digit.is_ascii_digit());
        let unit = 10_u64.checked_pow(u32::try_from(part.len()).ok()?)?;
        Some((digits.parse::<u64>().ok().filter(|_| is_number)?, unit))
    };
    let (paper, model) = typed.split_once([':', '/'])?;
    let ((paper, paper_unit), (model, model_unit)) = (read(paper)?, read(model)?);
    let (mut paper, mut model) = (
        paper.checked_mul(model_unit)?,
        model.checked_mul(paper_unit)?,
    );
    if paper_unit.max(model_unit) > 1 {
        let (mut shared, mut rest) = (paper, model);
        while rest > 0 {
            (shared, rest) = (rest, shared % rest);
        }
        (paper, model) = (paper.checked_div(shared)?, model.checked_div(shared)?);
    }
    let whole = |number| u32::try_from(number).ok().filter(|n| *n <= LARGEST);
    Scale::new(whole(paper)?, whole(model)?)
}

/// Whether `typed` holds a text that is no scale.
fn refused(typed: &str) -> bool {
    !typed.trim().is_empty() && read_scale(typed).is_none()
}

/// A captioned row of buttons of which one is chosen, one without a message being off.
pub fn segments<'a, T: Copy + PartialEq, M: Into<Message>>(
    label: &'static str,
    now: T,
    choices: impl IntoIterator<Item = (&'static str, T)>,
    message: impl Fn(T) -> Option<M>,
) -> Element<'a, Message> {
    let buttons = choices.into_iter().map(|(name, choice)| {
        let pressed = message(choice).map(Into::into);
        icara::segment_button(name, now == choice, pressed).into()
    });
    icara::caption(
        label,
        row(buttons.collect::<Vec<Element<'a, Message>>>()).wrap(),
    )
}

/// `notes` below each other, `None` without any.
pub fn lines<'a>(notes: impl IntoIterator<Item = String>) -> Option<Element<'a, Message>> {
    let said = |line: String| note(icara::pointer::tap_word(&line).into_owned());
    let notes: Vec<_> = notes.into_iter().map(said).collect();
    (!notes.is_empty()).then(|| column(notes).spacing(4).into())
}
