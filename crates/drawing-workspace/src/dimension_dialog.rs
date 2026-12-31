//! The Dimension dialog: clicks on the sheet pick what a dimension measures and where its number
//! goes. A new one is written by the click that places it, and the next one starts.

use crate::boundary::DialogMessage;
use crate::dialog::{lines, segments, Dialog, Steps};
use crate::dimension_text::{with_unit, Part, Written, WrittenMessage};
use crate::lines::Subject;
use crate::place::fine;
use crate::sheet_view::{Place, PlacedView, Tool};
use crate::title_dialog::missing_letters;
use crate::{says, Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::tool::{DimensionEdit, DrawingTool, Refusal, Writes};
use drawing_module::{Area, Dimension, Drawing, Finite, ItemRef, Measures, Ray};
use iced::widget::column;
use iced::Element;
use model_io::dimension::{self, Flat, Kind, Looking, Measured, Pick, Picker, Trust, Writing};
use modeling_module::persistent_data::BuiltModel;
use std::sync::Arc;
use uuid::Uuid;
use view_lines::{Source, ViewLine};
use workspace::Read;

const UNMEASURABLE: &str = "Only straight edges, circles and round faces can be measured.";
const OTHER_VIEW: &str = "Pick in the view the dimension belongs to.";

pub const KINDS: [(&str, Kind); 6] = [
    ("Aligned", Kind::Aligned),
    ("Horizontal", Kind::Horizontal),
    ("Vertical", Kind::Vertical),
    ("Diameter", Kind::Diameter),
    ("Radius", Kind::Radius),
    ("Angle", Kind::Angle),
];

pub const DECIMALS: [(&str, Option<u8>); 6] = [
    ("Auto", None),
    ("0", Some(0)),
    ("1", Some(1)),
    ("2", Some(2)),
    ("3", Some(3)),
    ("4", Some(4)),
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// The view the items were picked in.
    view: Option<Uuid>,
    /// One or two, none before the first pick or for a fragment without named ends.
    items: Vec<ItemRef>,
    /// What the only pick so far measures beside a second one. A cut through a round face is then
    /// measured from its side, and one alone as a circle.
    first: Option<ItemRef>,
    /// `None` for the one that suits the items and the place of the number.
    kind: Option<Kind>,
    /// The sides of a saved angle. A new one takes them from the place of its number.
    rays: Option<[Ray; 2]>,
    /// Where the number lies, from the middle of the items. A new dimension takes it from the
    /// pointer.
    at: Option<[Finite; 2]>,
    decimals: Option<u8>,
    pub written: Written,
    /// Clicks on the sheet pick items.
    picking: bool,
}

impl Choice {
    /// How many lines were clicked for what it measures.
    const fn picks(&self) -> usize {
        match (self.items.is_empty(), &self.first) {
            (_, Some(_)) => 1,
            (true, None) => 0,
            (false, None) => 2,
        }
    }
}

/// Messages of the Dimension dialog.
#[derive(Debug, Clone)]
pub enum DimensionMessage {
    Kind(Kind),
    Decimals(Option<u8>),
    /// Keeps measuring what was found in place of what was picked.
    LooksRight,
    /// Drops the items to pick others.
    PickAgain,
    /// The tolerance and the own text.
    Written(WrittenMessage),
}

#[derive(Debug)]
pub struct DimensionDialog {
    pub id: Uuid,
    /// The same for the new dimensions placed one after the other.
    pub key: Uuid,
    /// The dimension is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
    /// Where the pointer was last over the sheet, which places the number of a new dimension.
    pub pointer: Option<Place>,
    /// The rows of the tolerance and the text show although none is set.
    pub unfolded: bool,
    /// The field typed into last, whose typing is one step.
    pub typed: Option<Part>,
}

impl DimensionDialog {
    fn new(key: Uuid, decimals: Option<u8>, unfolded: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            key,
            new: true,
            choices: Steps::new(Choice {
                decimals,
                picking: true,
                ..Choice::default()
            }),
            pointer: None,
            unfolded,
            typed: None,
        }
    }

    /// Nothing is picked for a new dimension, so nothing is lost with the dialog.
    pub const fn idle(&self) -> bool {
        self.new && self.choices.now.picks() == 0
    }

    /// The view it measures, `None` before the first pick.
    pub const fn view(&self) -> Option<Uuid> {
        self.choices.now.view
    }

    /// The changed texts beside its number or in its place, one on each line.
    pub fn typed_texts(&self) -> String {
        let Steps { now, opened, .. } = &self.choices;
        now.written.typed_since(&opened.written)
    }

    /// What a click on the sheet gives it.
    pub const fn tool(&self) -> Option<Tool> {
        let choice = &self.choices.now;
        match (choice.picking, choice.picks()) {
            (false, _) => None,
            (true, 0 | 1) => Some(Tool::Pick),
            (true, _) => Some(Tool::Place),
        }
    }

    pub fn applies_to(&self, drawing: &Drawing) -> bool {
        let view = self.choices.now.view;
        (self.new || drawing.dimension(self.id).is_some())
            && view.is_none_or(|view| drawing.view(view).is_some())
    }

    /// Drops what was picked for a new dimension, `false` without any.
    pub fn drop_picks(&mut self) -> bool {
        let drops = self.new && self.choices.now.picks() > 0;
        if drops {
            self.pick_again();
        }
        drops
    }

    fn pick_again(&mut self) {
        let now = self.choices.now.clone();
        self.choices.set(Choice {
            view: now.view.filter(|_| !self.new),
            items: Vec::new(),
            first: None,
            kind: None,
            rays: None,
            picking: true,
            ..now
        });
    }

    pub fn place(&mut self, at: [Finite; 2]) {
        let now = self.choices.now.clone();
        self.choices.set(Choice {
            at: Some(at),
            ..now
        });
    }

    /// Where the pointer puts the number of a new dimension, from the middle of its view.
    fn pointed(&self, shown: &Shown<'_>) -> Option<Place> {
        let at = self.pointer.filter(|_| self.new)?;
        Some([0, 1].map(|axis| at[axis] - shown.view.at[axis]))
    }

    /// Whether it measures what it did when it opened.
    fn keeps_measures(&self) -> bool {
        let Steps { now, opened, .. } = &self.choices;
        now.items == opened.items && now.kind == opened.kind
    }
}

/// What a dimension measures as its view shows it.
struct Shown<'a> {
    view: &'a PlacedView,
    model: Arc<BuiltModel>,
    looking: Looking,
    flats: Vec<Flat>,
}

impl DrawingWorkspace {
    /// Opens the dialog for a new dimension, or closes it before the first pick.
    pub(crate) fn add_dimension(&mut self, cx: &mut Cx<'_>) {
        if matches!(&self.dialog, Some(Dialog::Dimension(dialog)) if dialog.idle()) {
            self.dialog = None;
        } else if !self.busy() && self.no_view_tip(&cx.read()).is_none() {
            let dialog = DimensionDialog::new(Uuid::new_v4(), None, false);
            self.dialog = Some(Dialog::Dimension(Box::new(dialog)));
            cx.request(workspace::Request::ShowView);
        }
    }

    /// Starts the next dimension after `last` was placed.
    pub(crate) fn next_dimension(&mut self, last: &DimensionDialog) {
        let dialog = DimensionDialog::new(last.key, last.choices.now.decimals, last.unfolded);
        self.dialog = Some(Dialog::Dimension(Box::new(dialog)));
    }

    /// Why there is nothing to measure or to write on.
    pub(crate) fn no_view_tip(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let measurable = DrawingTool::check_measurable(self.sheet(cx));
        measurable.err().map(Refusal::text)
    }

    /// Opens the dialog of the dimension `id`, to pick what it measures when `again`.
    pub(crate) fn edit_dimension(&mut self, cx: &mut Cx<'_>, id: Uuid, again: bool) {
        if self.busy() {
            return;
        }
        let Some(dimension) = Self::drawing(cx.view, self.data).dimension(id) else {
            return;
        };
        let items: Vec<_> = dimension.measures.items().cloned().collect();
        let choice = Choice {
            view: Some(dimension.view),
            first: items.first().filter(|_| items.len() == 1).cloned(),
            items,
            kind: Some(dimension::kind_of(&dimension.measures)),
            rays: Some(dimension::rays_of(&dimension.measures)),
            at: Some(dimension.at),
            decimals: dimension.decimals,
            written: Written::of(dimension, Self::drawing(cx.view, self.data).length()),
            picking: false,
        };
        let mut dialog = DimensionDialog {
            id,
            key: id,
            new: false,
            choices: Steps::new(choice),
            pointer: None,
            unfolded: false,
            typed: None,
        };
        if again {
            dialog.pick_again();
        }
        self.dialog = Some(Dialog::Dimension(Box::new(dialog)));
        cx.request(workspace::Request::ShowView);
    }

    pub(crate) fn update_dimension(&mut self, cx: &ViewCx<'_>, message: DimensionMessage) {
        let message = match message {
            DimensionMessage::Written(message) => return self.update_written(cx, message),
            message => message,
        };
        let Some(Dialog::Dimension(dialog)) = &self.dialog else {
            return;
        };
        let mut choice = dialog.choices.now.clone();
        match message {
            DimensionMessage::Kind(kind) => choice.kind = Some(kind),
            DimensionMessage::Decimals(decimals) => choice.decimals = decimals,
            DimensionMessage::LooksRight => {
                let Some(items) = self.confirmed(dialog.id, &choice.items) else {
                    return;
                };
                choice.first = items.first().filter(|_| items.len() == 1).cloned();
                choice.items = items;
            }
            DimensionMessage::PickAgain | DimensionMessage::Written(_) => {}
        }
        if let Some(Dialog::Dimension(dialog)) = &mut self.dialog {
            if matches!(message, DimensionMessage::PickAgain) {
                dialog.pick_again();
            } else {
                dialog.choices.set(choice);
            }
        }
    }

    /// `items` of the dimension `id` on the sheet, saved after what was found for them.
    fn confirmed(&self, id: Uuid, items: &[ItemRef]) -> Option<Vec<ItemRef>> {
        let (model, looking) = self.dimensions.model(id)?;
        let anew = |item| dimension::confirmed(&model, looking, item);
        items.iter().map(anew).collect()
    }

    /// Keeps the dimension `id` measuring what was found in place of what was picked.
    pub(crate) fn looks_right(&self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let read = cx.read();
        let tool = self.tool(&read);
        let measures = self.dimensions.model(id).and_then(|(model, looking)| {
            let saved = &tool.drawing().dimension(id)?.measures;
            dimension::confirmed_measures(&model, looking, saved)
        });
        let edit = measures.map(|new| DimensionEdit {
            measures: Some(new),
            ..DimensionEdit::default()
        });
        if let Some(Ok(writes)) = edit.map(|edit| tool.edit_dimension(id, edit)) {
            self.commit(cx, writes);
        }
    }

    /// The model the view `id` on the sheet shows and how it shows it, `None` while its lines are
    /// worked out.
    pub(crate) fn shown_in(
        &self,
        drawing: &Drawing,
        id: Uuid,
    ) -> Option<(Arc<BuiltModel>, Looking)> {
        let (_, view) = drawing.view(id)?;
        let subject = Subject::of(drawing, view)?;
        self.lines.settled(&subject).ok()?.0?;
        self.lines.looking(&subject, drawing.scale_of(id)?)
    }

    /// What the line of `source` that lies nearest to `at`, from the middle of the view `id`, picks.
    /// `None` for nothing a dimension measures.
    fn picked(
        &self,
        drawing: &Drawing,
        id: Uuid,
        source: Source,
        at: Option<Place>,
    ) -> Option<Pick> {
        let (model, looking) = self.shown_in(drawing, id)?;
        let subject = Subject::of(drawing, drawing.view(id)?.1)?;
        let lines = self.lines.settled(&subject).ok()?.0?;
        let at = at.unwrap_or_default();
        let at = [0, 1].map(|axis| at[axis] / looking.factor + looking.middle[axis]);
        let far = |line: &ViewLine| {
            let near = dimension::nearest(&line.curve.points(1.0 / looking.factor), at);
            (near[0] - at[0]).hypot(near[1] - at[1])
        };
        let own = lines.iter().filter(|line| line.from == source);
        let (_, line) = own
            .map(|line| (far(line), line))
            .min_by(|(a, _), (b, _)| a.total_cmp(b))?;
        let (instance, body) = subject.parts().body(&model, source.solid)?;
        Picker::new(&model, &looking).picked((instance, &body), line)
    }

    /// Why no dimension of the view `id` measures `items`, `None` when one does.
    fn refusal(&self, drawing: &Drawing, id: Uuid, choice: &Choice) -> Option<String> {
        if choice.items.is_empty() {
            return Some(UNMEASURABLE.into());
        }
        let shown = self.shown_in(drawing, id).and_then(|(model, looking)| {
            let flats = looking.items(&model, &choice.items)?;
            Some((looking, flats))
        });
        let Some((looking, flats)) = shown else {
            return Some(UNMEASURABLE.into());
        };
        let none = looking.kinds(&flats, choice.decimals).is_empty();
        none.then(|| looking.refused(&flats).to_string())
    }

    /// What `dialog` measures in the view on screen.
    fn shown<'a>(
        &self,
        cx: &ViewCx<'_>,
        views: &'a [PlacedView],
        dialog: &DimensionDialog,
    ) -> Option<Shown<'a>> {
        let choice = &dialog.choices.now;
        let id = choice.view.filter(|_| !choice.items.is_empty())?;
        let (model, looking) = self.shown_in(Self::drawing(cx.view, self.data), id)?;
        let flats = looking.items(&model, &choice.items)?;
        Some(Shown {
            view: views.iter().find(|view| view.id == id)?,
            model,
            looking,
            flats,
        })
    }

    /// A click on the sheet for the open dialog, on that line of that view or on none.
    pub(crate) fn pick(&mut self, cx: &mut Cx<'_>, line: Option<(Uuid, Source)>, at: Place) {
        let Some(Dialog::Dimension(dialog)) = &self.dialog else {
            return;
        };
        let new = dialog.new;
        let mut choice = dialog.choices.now.clone();
        if !choice.picking {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        if let Some((view, source)) = line.filter(|_| choice.picks() < 2) {
            let own = choice.view.is_none_or(|own| own == view);
            let middle = Self::state(&cx.read()).and_then(|state| {
                let mut views = state.sheet.views.iter();
                Some(views.find(|placed| placed.id == view)?.at)
            });
            let from_middle = middle.map(|middle| [0, 1].map(|axis| at[axis] - middle[axis]));
            let mut says = match self.picked(drawing, view, source, from_middle) {
                _ if !own => Some(OTHER_VIEW.into()),
                None => Some(UNMEASURABLE.into()),
                // The second click of a double click.
                Some(pick) if choice.first.as_ref() == Some(&pick.beside) => return,
                Some(pick) => {
                    if let Some(first) = choice.first.take() {
                        choice.items = vec![first, pick.beside];
                    } else {
                        choice.items = pick.alone;
                        choice.first = Some(pick.beside);
                    }
                    None
                }
            };
            // One pick alone is only lacking when another one could complete it.
            if says.is_none() && choice.picks() == 2 {
                says = self.refusal(drawing, view, &choice);
            }
            if let Some(says) = says {
                cx.request(workspace::Request::Notice(says));
                return;
            }
            choice.view = Some(view);
            // Two is all a dimension takes.
            choice.picking = new || choice.picks() < 2;
            if let Some(Dialog::Dimension(dialog)) = &mut self.dialog {
                dialog.choices.set(choice);
            }
            return;
        }
        let placeable =
            (choice.view).is_some_and(|view| self.refusal(drawing, view, &choice).is_none());
        if !placeable {
            return;
        }
        if let Some(Dialog::Dimension(dialog)) = &mut self.dialog {
            if new {
                dialog.pointer = Some(at);
            } else {
                choice.picking = false;
                dialog.choices.set(choice);
            }
        }
        if new {
            self.write(cx);
        }
    }

    /// The kind `dialog` measures now, the one chosen or the one that suits the pointer.
    fn kind(dialog: &DimensionDialog, shown: &Shown<'_>) -> Option<Kind> {
        let decimals = dialog.choices.now.decimals;
        let kinds = shown.looking.kinds(&shown.flats, decimals);
        let chosen = dialog.choices.now.kind.filter(|kind| kinds.contains(kind));
        chosen.or_else(|| {
            let at = dialog.pointed(shown);
            shown.looking.suggested(&shown.flats, decimals, at)
        })
    }

    fn measures(dialog: &DimensionDialog, shown: &Shown<'_>) -> Option<Measures> {
        let kind = Self::kind(dialog, shown)?;
        let choice = &dialog.choices.now;
        if let Some(rays) = choice.rays {
            return dimension::measures(kind, &choice.items, rays);
        }
        let pointed = dialog.pointed(shown);
        let saved = choice.at.filter(|_| !dialog.new);
        (shown.looking).measures(kind, &choice.items, &shown.flats, pointed, saved)
    }

    /// Where the number of a new dimension goes that `read` gives in `view` until it is placed.
    fn beside(
        &self,
        cx: &ViewCx<'_>,
        views: &[PlacedView],
        view: &PlacedView,
        read: &Measured,
    ) -> [Finite; 2] {
        let Some(sheet) = self.sheet(cx) else {
            return read.beside(Area::around([0.0; 2], view.size))[0].map(fine);
        };
        let area = |view: &PlacedView| Area::around(view.at, view.size);
        read.new_place(sheet, area(view), || {
            let areas: Vec<_> = views.iter().map(|view| (view.id, area(view))).collect();
            let mut taken = self.marks(Self::drawing(cx.view, self.data), sheet, &areas);
            let others = areas.into_iter().filter(|(id, _)| *id != view.id);
            taken.extend(others.map(|(_, area)| area));
            taken
        })
    }

    /// What Accept of `dialog` writes with `tool`, nothing while there is nothing to measure.
    pub(crate) fn dimension_changes(
        &self,
        cx: &ViewCx<'_>,
        tool: DrawingTool<'_>,
        dialog: &DimensionDialog,
    ) -> Result<Writes, Refusal> {
        let Some(state) = Self::state(cx) else {
            return Ok(Writes::new());
        };
        let Steps { now, opened, .. } = &dialog.choices;
        let shown = || self.shown(cx, &state.sheet.views, dialog);
        let unit = tool.drawing().length();
        if dialog.new {
            let Some(shown) = shown() else {
                return Ok(Writes::new());
            };
            let Some(mut new) = Self::new_dimension(dialog, &shown) else {
                return Ok(Writes::new());
            };
            now.written.put_on(&mut new, unit, tool.is_preview())?;
            let mut new = tool.settled(new)?;
            let read = shown.looking.read(&shown.model, &new, unit);
            let beside = || self.beside(cx, &state.sheet.views, shown.view, &read);
            new.at = (dialog.pointed(&shown)).map_or_else(beside, |at| read.offset(at));
            return tool.add_dimension(new);
        }
        let saved = tool.drawing().dimension(dialog.id).ok_or(Refusal::Gone)?;
        let again = (!dialog.keeps_measures()).then(shown).flatten();
        let edit = DimensionEdit {
            measures: again.and_then(|shown| Self::measures(dialog, &shown)),
            at: now.at.filter(|_| now.at != opened.at),
            decimals: (now.decimals != opened.decimals).then_some(now.decimals),
            ..DimensionEdit::default()
        };
        if now.written == opened.written {
            // What no longer goes with what it measures leaves with it.
            return tool.edit_dimension(dialog.id, edit);
        }
        let mut new = saved.clone();
        if let Some(measures) = &edit.measures {
            new.measures = measures.clone();
        }
        let written = now.written.clone().beside(new.measures.quantity());
        written.put_on(&mut new, unit, tool.is_preview())?;
        let own = written.is_own();
        let edit = DimensionEdit {
            tolerance: (!own && new.tolerance != saved.tolerance)
                .then(|| new.tolerance.map(|given| given.off)),
            text: (new.text != saved.text).then_some(new.text),
            ..edit
        };
        tool.edit_dimension(dialog.id, edit)
    }

    /// The dimension `dialog` adds, its number in the middle of what it measures.
    fn new_dimension(dialog: &DimensionDialog, shown: &Shown<'_>) -> Option<Dimension> {
        Some(Dimension {
            id: dialog.id,
            view: shown.view.id,
            measures: Self::measures(dialog, shown)?,
            at: [Finite::ZERO; 2],
            decimals: dialog.choices.now.decimals,
            tolerance: None,
            text: None,
        })
    }

    /// The dimension of `dialog` with what it measures now, `None` before the first pick.
    pub(crate) fn measured_now(
        &self,
        cx: &ViewCx<'_>,
        dialog: &DimensionDialog,
    ) -> Option<Dimension> {
        let saved = Self::drawing(cx.view, self.data).dimension(dialog.id);
        if let Some(saved) = saved.filter(|_| dialog.keeps_measures()) {
            return Some(saved.clone());
        }
        let state = Self::state(cx)?;
        let shown = self.shown(cx, &state.sheet.views, dialog)?;
        Self::new_dimension(dialog, &shown)
    }

    /// Whether Accept of `dialog` has something to measure.
    pub(crate) fn measures_something(&self, cx: &ViewCx<'_>, dialog: &DimensionDialog) -> bool {
        if !dialog.new && dialog.keeps_measures() {
            return true;
        }
        Self::state(cx).is_some_and(|state| {
            let shown = self.shown(cx, &state.sheet.views, dialog);
            shown.is_some_and(|shown| Self::kind(dialog, &shown).is_some())
        })
    }

    /// The view `dialog` measures in with the lines of what it measures.
    pub(crate) fn marked(
        &self,
        cx: &ViewCx<'_>,
        dialog: &DimensionDialog,
    ) -> Option<(Uuid, Vec<Vec<Place>>)> {
        let state = Self::state(cx)?;
        let shown = self.shown(cx, &state.sheet.views, dialog)?;
        let lines = shown.flats.iter().flat_map(Flat::outline).collect();
        Some((shown.view.id, lines))
    }

    /// The inputs of the dialog, and what it says below them.
    pub(crate) fn dimension_body<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &'a DimensionDialog,
    ) -> (Element<'a, Message>, Option<Element<'a, Message>>) {
        let send = |message| Message::Dialog(DialogMessage::Dimension(message));
        let choice = &dialog.choices.now;
        let state = Self::state(cx);
        let views = (state.as_ref()).map_or(&[][..], |state| state.sheet.views.as_slice());
        let shown = self.shown(cx, views, dialog);
        let names = shown.as_ref().map(|shown| {
            let names: Vec<_> = shown.flats.iter().map(Flat::name).collect();
            match names.as_slice() {
                [first, second] if first == second => format!("2 {}s", first.to_lowercase()),
                [first, second] => format!("{first}, {}", second.to_lowercase()),
                _ => names.concat(),
            }
        });
        let names = names.or_else(|| {
            if choice.items.is_empty() {
                choice
                    .first
                    .as_ref()
                    .map(|_| says::drawing_cut_piece().into())
            } else {
                Some("Not found".into())
            }
        });
        let mut field = icara::selection_field("Measures", names, "Pick an edge")
            .active(choice.picking)
            .on_activate(send(DimensionMessage::PickAgain));
        if dialog.new {
            field = field.on_clear(send(DimensionMessage::PickAgain));
        }
        let kinds = shown.as_ref().map_or_else(Vec::new, |shown| {
            (shown.looking).kinds(&shown.flats, choice.decimals)
        });
        let kind = shown.as_ref().and_then(|shown| Self::kind(dialog, shown));
        let offered = KINDS.into_iter().filter(|(_, kind)| kinds.contains(kind));
        let kinds = (kinds.len() > 1).then(|| {
            segments(
                "Type",
                kind,
                offered.map(|(name, k)| (name, Some(k))),
                |k| Some(DialogMessage::Dimension(DimensionMessage::Kind(k?))),
            )
        });
        let decimals = segments("Decimals", choice.decimals, DECIMALS, |decimals| {
            Some(DialogMessage::Dimension(DimensionMessage::Decimals(
                decimals,
            )))
        });
        let body = column![field].push(kinds).push(decimals);
        let body = body.push(self.written_rows(cx, dialog)).spacing(8);
        let hint = match choice.picks() {
            _ if !choice.picking => None,
            0 => Some("Click an edge, a circle or the outline of a round face."),
            1 if kind.is_none() => Some("Click a second edge."),
            1 if dialog.new => Some("Click where the number goes, or a second edge."),
            1 => Some("Click a second edge, or Accept."),
            _ => Some("Click where the number goes."),
        };
        let status = self
            .doubt(dialog.id)
            .filter(|_| dialog.keeps_measures())
            .map(|(trust, says)| {
                let again = Some(send(DimensionMessage::PickAgain));
                match trust {
                    Trust::Lost(_) => icara::StatusLine::error(says),
                    _ => icara::StatusLine::warning(says)
                        .action("Looks right", Some(send(DimensionMessage::LooksRight))),
                }
                .action("Pick again", again)
            });
        let unit = Self::drawing(cx.view, self.data).length();
        let long = shown.as_ref().and_then(|shown| {
            let decimals = choice.decimals;
            let long = (shown.looking).true_length(&shown.flats, Writing { unit, decimals })?;
            let long = with_unit(&long, unit);
            Some(format!("Seen at an angle, the edge is {long} long."))
        });
        let warnings = self.written_warnings(cx, unit, dialog);
        let warnings = warnings.into_iter().map(icara::StatusLine::warning);
        let refused = self.written_refused(cx);
        let refused = refused.map(|why| icara::StatusLine::error(why.text()));
        let status: Vec<_> = (refused.into_iter())
            .chain(status)
            .chain(warnings)
            .collect();
        let missing = missing_letters(&choice.written.letters());
        let hint = lines(
            (long.into_iter())
                .chain(missing)
                .chain(hint.map(str::to_owned)),
        );
        let below = (!status.is_empty() || hint.is_some())
            .then(|| column![icara::status_block(status)].push(hint).into());
        (body.into(), below)
    }

    /// Why the number of the dimension `id` can't be trusted, `None` when it can.
    pub(crate) fn doubt(&self, id: Uuid) -> Option<(Trust, String)> {
        let measured = self.dimensions.last(id)?;
        let says = match measured.trust {
            Trust::Sure => return None,
            Trust::Repaired => {
                let words = self.dimensions.words(id)?;
                format!("What it measured changed, so {words} may be of another edge now.")
            }
            Trust::PartTurned => says::drawing_part_turned_check(self.dimensions.words(id)?),
            Trust::Lost(why) => why.to_string(),
        };
        Some((measured.trust, says))
    }
}
