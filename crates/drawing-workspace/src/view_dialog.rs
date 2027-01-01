//! The View dialog: what a view shows, from where and how, previewed on the sheet until Accept
//! writes it.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, lines, scale_field, segments, Dialog, Dropped, List, Steps};
use crate::explosion::{explosion_of, explosions_of, GONE};
use crate::lines::{Subject, Trouble};
use crate::panels::{misfit_text, name_of, note, view_icon, view_name};
use crate::place::{clear_place, fine, over, Over};
use crate::section::Aim;
use crate::sheet_view::{PlacedView, UNKNOWN};
use crate::{says, Cx, DrawingWorkspace, Message, ViewCx};
use assembly_module::AssemblyModule;
use design_tools::layout::extent;
use drawing_module::tool::{middle, DrawingTool, Moved, Refusal, Writes, SIDE_GAP};
use drawing_module::{
    Area, Cut, Direction, Drawing, DrawingModule, Finite, Scale, Sheet, Shows, Side, View,
};
use iced::widget::{column, container, text};
use iced::Element;
use model_cache::Soon;
use model_io::sheet::{label_below, scale_name};
use project::DataId;
use std::borrow::Cow;
use std::collections::BTreeSet;
use uuid::Uuid;
use workspace::Read;

pub const DIRECTIONS: [(&str, Direction); 7] = [
    ("Front", Direction::Front),
    ("Back", Direction::Back),
    ("Top", Direction::Top),
    ("Bottom", Direction::Bottom),
    ("Left", Direction::Left),
    ("Right", Direction::Right),
    ("Iso", Direction::Iso),
];

pub const SIDES: [(&str, Side); 4] = [
    ("Right", Side::Right),
    ("Above", Side::Above),
    ("Left", Side::Left),
    ("Below", Side::Below),
];

/// What the options of the dialog do, for the words a label can't explain.
const HELP: &[icara::OptionHelp] = &[
    icara::OptionHelp::new(
        "Tangent edges",
        "Lines where a rounding runs into a face. Most drawings leave them out.",
    )
    .frames(&[icara::drawings::DRAWING_TANGENT_EDGES]),
    icara::OptionHelp::new(
        "Center marks",
        "Small crosses in the middle of the circles, to measure from.",
    ),
    icara::OptionHelp::new(
        "Center lines",
        "Chain lines through the middle of holes and round parts seen from the side. Those inside a part show without its hidden lines too.",
    ),
];

#[must_use]
pub fn direction_name(direction: Direction) -> &'static str {
    DIRECTIONS
        .iter()
        .find(|(_, known)| *known == direction)
        .map_or("View", |(name, _)| name)
}

/// A part or an assembly a view can show.
#[derive(Debug, Clone)]
pub struct Drawable {
    pub name: String,
    pub data: DataId,
    icon: icara::Icon,
    /// It is modeled inside the assembly listed before it.
    inline: bool,
}

/// What the view of the dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Showing {
    Model {
        source: Option<DataId>,
        direction: Direction,
        /// Where the view lies, `None` for a place clear of the other views.
        at: Option<[Finite; 2]>,
        /// The exploded view it shows its assembly as.
        explosion: Option<Uuid>,
        /// The instances of its assembly it leaves out.
        left_out: BTreeSet<Uuid>,
    },
    Side {
        of: Uuid,
        side: Side,
        gap: Finite,
    },
    Section {
        /// That of a saved one. A new one gets the next free letter when it is written.
        letter: String,
        /// The view it cuts and where, `None` until the line of a new one is drawn.
        cut: Option<(Uuid, Cut)>,
        /// Where it lies, `None` for the place beside the view it cuts.
        at: Option<[Finite; 2]>,
    },
}

/// The inputs of the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each says whether some of the lines are drawn"
)]
pub struct Choice {
    pub showing: Showing,
    /// What moves for a new side view.
    pub moved: Option<Moved>,
    pub scale: Option<Scale>,
    pub hidden: bool,
    pub smooth: bool,
    pub centers: bool,
    pub axes: bool,
    /// Whether the last four were set in the dialog, so a new side view keeps them when it goes to
    /// another view.
    pub lines_set: [bool; 4],
}

impl Choice {
    /// With center marks and without hidden and smooth lines, at the scale it takes on its own.
    pub(crate) const fn new(showing: Showing) -> Self {
        Self {
            showing,
            moved: None,
            scale: None,
            hidden: false,
            smooth: false,
            centers: true,
            axes: false,
            lines_set: [false; 4],
        }
    }

    /// What `view` is on the sheet.
    fn of(view: &View) -> Self {
        let showing = match view.shows {
            Shows::Model {
                source,
                direction,
                at,
                explosion,
                ref left_out,
            } => Showing::Model {
                source: Some(source),
                direction,
                at: Some(at),
                explosion,
                left_out: left_out.clone(),
            },
            Shows::Side { of, side, gap } => Showing::Side { of, side, gap },
            Shows::Section {
                of,
                ref letter,
                ref cut,
                at,
            } => Showing::Section {
                letter: letter.clone(),
                cut: Some((of, cut.clone())),
                at: Some(at),
            },
        };
        Self {
            showing,
            moved: None,
            scale: view.scale,
            hidden: view.hidden,
            smooth: view.smooth,
            centers: view.centers,
            axes: view.axes,
            lines_set: [false; 4],
        }
    }

    /// The view `id` of these inputs, in the `free` place unless it has one. `None` while it shows
    /// nothing.
    fn view(&self, id: Uuid, free: impl FnOnce() -> [Finite; 2]) -> Option<View> {
        let shows = match self.showing {
            Showing::Model {
                source,
                direction,
                at,
                explosion,
                ref left_out,
            } => Shows::Model {
                source: source?,
                direction,
                at: at.unwrap_or_else(free),
                explosion,
                left_out: left_out.clone(),
            },
            Showing::Side { of, side, gap } => Shows::Side { of, side, gap },
            Showing::Section {
                ref letter,
                ref cut,
                at,
            } => {
                let (of, cut) = cut.clone()?;
                Shows::Section {
                    of,
                    letter: letter.clone(),
                    cut,
                    at: at.unwrap_or_else(free),
                }
            }
        };
        Some(View {
            id,
            shows,
            scale: self.scale,
            hidden: self.hidden,
            smooth: self.smooth,
            centers: self.centers,
            axes: self.axes,
        })
    }

    /// Takes what `message` says of the lines that are drawn.
    const fn choose_lines(&mut self, message: ViewMessage) {
        let (line, now, on) = match message {
            ViewMessage::Hidden(on) => (0, &mut self.hidden, on),
            ViewMessage::Smooth(on) => (1, &mut self.smooth, on),
            ViewMessage::Centers(on) => (2, &mut self.centers, on),
            ViewMessage::Axes(on) => (3, &mut self.axes, on),
            _ => return,
        };
        if *now != on {
            *now = on;
            self.lines_set[line] = true;
        }
    }

    /// With the hidden and smooth lines, center marks and center lines of `parent` where the dialog set none.
    pub(crate) const fn taking_after(mut self, parent: &View) -> Self {
        let [hidden, smooth, centers, axes] = self.lines_set;
        self.hidden = if hidden { self.hidden } else { parent.hidden };
        self.smooth = if smooth { self.smooth } else { parent.smooth };
        self.centers = if centers {
            self.centers
        } else {
            parent.centers
        };
        self.axes = if axes { self.axes } else { parent.axes };
        self
    }
}

/// Messages of the View dialog.
#[derive(Debug, Clone, Copy)]
pub enum ViewMessage {
    Show(DataId),
    /// The exploded view to show, `None` for the parts together.
    Explode(Option<Uuid>),
    /// Leaves the instance out, or shows it again. A section keeps it whole, or cuts it again.
    Part(Uuid),
    /// Shows every part again, or cuts them all.
    AllParts,
    /// Turns the arrows of a section around.
    Flip,
    /// Waits for the line of a section to be drawn anew.
    Draw,
    /// Cuts the view along a line, in millimeters of the model.
    Line(Uuid, [[Finite; 2]; 2]),
    From(Direction),
    Of(Uuid),
    Side(Side),
    Hidden(bool),
    Smooth(bool),
    Centers(bool),
    Axes(bool),
}

#[derive(Debug)]
pub struct ViewDialog {
    pub id: Uuid,
    /// The sheet the first view of it brings along.
    sheet: Uuid,
    /// The view comes with that sheet although the drawing has others.
    on_new_sheet: bool,
    /// The view is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
    pub dropped: Dropped,
    /// The line of a section being drawn, `None` while clicks draw none.
    pub aim: Option<Aim>,
    title: String,
}

impl ViewDialog {
    pub(crate) fn new(id: Uuid, new: bool, title: String, choice: Choice) -> Self {
        let aim = matches!(choice.showing, Showing::Section { cut: None, .. });
        Self {
            id,
            sheet: Uuid::new_v4(),
            on_new_sheet: false,
            new,
            choices: Steps::new(choice),
            dropped: Dropped::default(),
            aim: aim.then(Aim::default),
            title,
        }
    }

    /// The view a new side view belongs to.
    pub const fn new_side_of(&self) -> Option<Uuid> {
        match self.choices.now.showing {
            Showing::Side { of, .. } if self.new => Some(of),
            _ => None,
        }
    }

    pub fn title(&self) -> String {
        self.title.clone()
    }

    /// The sheet that comes with the view.
    pub fn new_sheet(&self) -> Option<Uuid> {
        self.on_new_sheet.then_some(self.sheet)
    }

    /// The view it edits, or the one a new side view or section belongs to. A new view of a model
    /// needs none, also one that comes with its sheet, and neither does a section without its line.
    pub const fn stands_on(&self) -> Option<Uuid> {
        match self.choices.now.showing {
            _ if !self.new => Some(self.id),
            Showing::Side { of, .. }
            | Showing::Section {
                cut: Some((of, _)), ..
            } => Some(of),
            Showing::Model { .. } | Showing::Section { cut: None, .. } => None,
        }
    }

    pub fn applies_to(&self, drawing: &Drawing) -> bool {
        match self.choices.now.showing {
            _ if !self.new => drawing.view(self.id).is_some(),
            Showing::Side { of, .. }
            | Showing::Section {
                cut: Some((of, _)), ..
            } => DrawingTool::new(drawing).takes_sides(of),
            Showing::Model { .. } | Showing::Section { cut: None, .. } => true,
        }
    }

    pub fn update(&mut self, message: ViewMessage) {
        let mut choice = self.choices.now.clone();
        match (message, &mut choice.showing) {
            (
                ViewMessage::Show(new),
                Showing::Model {
                    source,
                    explosion,
                    left_out,
                    ..
                },
            ) => {
                if *source != Some(new) {
                    *explosion = None;
                    left_out.clear();
                }
                *source = Some(new);
            }
            (ViewMessage::Explode(new), Showing::Model { explosion, .. }) => *explosion = new,
            (ViewMessage::Part(id), Showing::Model { left_out, .. }) => {
                if !left_out.remove(&id) {
                    left_out.insert(id);
                }
            }
            (ViewMessage::AllParts, Showing::Model { left_out, .. }) => left_out.clear(),
            (ViewMessage::Draw, Showing::Section { .. }) => self.aim = Some(Aim::default()),
            (
                message,
                Showing::Section {
                    cut: Some((_, cut)),
                    ..
                },
            ) => match message {
                ViewMessage::Flip => cut.flipped = !cut.flipped,
                ViewMessage::Part(id) => {
                    if !cut.whole.remove(&id) {
                        cut.whole.insert(id);
                    }
                }
                ViewMessage::AllParts => cut.whole.clear(),
                _ => choice.choose_lines(message),
            },
            (ViewMessage::From(new), Showing::Model { direction, .. }) => *direction = new,
            (ViewMessage::Side(new), Showing::Side { side, .. }) => *side = new,
            (message, _) => choice.choose_lines(message),
        }
        self.choices.set(choice);
    }

    /// Takes the place a drag gave a view of a model, or the `gap` it gave a side view.
    pub fn place(&mut self, at: [Finite; 2], gap: Option<Finite>) {
        let mut choice = self.choices.now.clone();
        match (&mut choice.showing, gap) {
            (Showing::Model { at: old, .. } | Showing::Section { at: old, .. }, None) => {
                *old = Some(at);
            }
            (Showing::Side { gap: old, .. }, Some(gap)) => *old = gap,
            _ => {}
        }
        self.choices.set(choice);
    }

    /// Undoes or redoes a choice, `false` without one. A section without a line waits for one.
    pub fn step(&mut self, redo: bool) -> bool {
        let stepped = self.choices.step(redo);
        let waits = matches!(self.choices.now.showing, Showing::Section { cut: None, .. });
        self.aim = waits.then(Aim::default);
        stepped
    }

    /// Drops the start of the line being drawn, else the drawing of one in place of the last.
    /// `false` when there is nothing to drop.
    pub const fn drop_line(&mut self) -> bool {
        let Some(aim) = &mut self.aim else {
            return false;
        };
        let waits = matches!(self.choices.now.showing, Showing::Section { cut: None, .. });
        if aim.first.take().is_none() {
            if waits {
                return false;
            }
            self.aim = None;
        }
        true
    }

    /// The changes from what the view on the sheet was when the dialog opened.
    fn edits(&self, tool: DrawingTool<'_>) -> Result<Writes, Refusal> {
        let Steps { now, opened, .. } = &self.choices;
        let view = |choice: &Choice| choice.view(self.id, <[Finite; 2]>::default);
        let (Some(opened), Some(now)) = (view(opened), view(now)) else {
            return Ok(Writes::new());
        };
        tool.change_view(&opened, &now)
    }
}

impl DrawingWorkspace {
    pub(crate) fn open_dialog(&mut self, cx: &mut Cx<'_>, dialog: ViewDialog) {
        self.dialog = Some(Dialog::View(Box::new(dialog)));
        cx.request(workspace::Request::ShowView);
    }

    /// Opens the dialog for a new view, of what the views on the sheet show.
    pub(crate) fn add_view(&mut self, cx: &mut Cx<'_>) {
        self.open_new_view(cx, false);
    }

    /// Opens the dialog for the first view of a new sheet.
    pub(crate) fn add_sheet(&mut self, cx: &mut Cx<'_>) {
        self.open_new_view(cx, true);
    }

    fn open_new_view(&mut self, cx: &mut Cx<'_>, on_new_sheet: bool) {
        if self.busy() {
            return;
        }
        let read = cx.read();
        let shown = Self::drawing(read.view, self.data).sources();
        let source = shown.last().copied().or_else(|| {
            let drawable = Self::drawable(&read);
            let mut documents = drawable.iter().filter(|listed| !listed.inline);
            let first = documents.next()?.data;
            documents.next().is_none().then_some(first)
        });
        let choice = Choice::new(Showing::Model {
            source,
            direction: Direction::Front,
            at: None,
            explosion: None,
            left_out: BTreeSet::new(),
        });
        let title = if on_new_sheet {
            says::drawing_new_sheet()
        } else {
            "Base view"
        };
        let mut dialog = ViewDialog::new(Uuid::new_v4(), true, title.into(), choice);
        dialog.on_new_sheet = on_new_sheet;
        dialog.dropped.list = source.is_none().then_some(List::Sources);
        self.open_dialog(cx, dialog);
    }

    /// The view a new side view belongs to: the selected one, else the first that has sides.
    pub(crate) fn side_parent(&self, cx: &ViewCx<'_>) -> Result<Uuid, Refusal> {
        (self.tool(cx)).side_parent(self.sheet(cx), Self::selected(cx))
    }

    /// Opens the dialog for a new side view.
    pub(crate) fn add_side(&mut self, cx: &mut Cx<'_>) {
        if self.busy() {
            return;
        }
        let read = cx.read();
        let tool = self.tool(&read);
        let Ok(of) = self.side_parent(&read) else {
            return;
        };
        let gap = Finite::try_from(SIDE_GAP).unwrap_or_default();
        let size_of = |drawing: &Drawing, view: &View| self.estimate(&read, drawing, view);
        let (side, moved) = tool.free_side(of, gap, None, &size_of);
        let Ok(view) = tool.side_view(Uuid::new_v4(), of, side, gap) else {
            return;
        };
        let choice = Choice {
            moved,
            ..Choice::of(&view)
        };
        let dialog = ViewDialog::new(view.id, true, "Side view".into(), choice);
        self.open_dialog(cx, dialog);
    }

    /// Makes the new side view of the open dialog one of the view `of`, on the side it would take
    /// there.
    pub(crate) fn change_parent(&mut self, cx: &ViewCx<'_>, of: Uuid) {
        let tool = self.tool(cx);
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return;
        };
        let mut choice = dialog.choices.now.clone();
        let Showing::Side { of: old, gap, .. } = choice.showing else {
            return;
        };
        if dialog.new && of != old {
            let size_of = |drawing: &Drawing, view: &View| self.estimate(cx, drawing, view);
            let (side, moved) = tool.free_side(of, gap, choice.scale, &size_of);
            let Ok(view) = tool.side_view(dialog.id, of, side, gap) else {
                return;
            };
            choice = Choice {
                showing: Showing::Side { of, side, gap },
                moved,
                ..choice.taking_after(&view)
            };
        }
        if let Some(Dialog::View(dialog)) = &mut self.dialog {
            dialog.dropped.list = None;
            dialog.choices.set(choice);
        }
    }

    /// What decides where the new side view of the open dialog lies until it is dragged.
    pub(crate) const fn side_chosen(&self) -> Option<(Side, Option<Scale>)> {
        match &self.dialog {
            Some(Dialog::View(dialog)) if dialog.new => match &dialog.choices.now {
                &Choice {
                    showing: Showing::Side { side, .. },
                    scale,
                    ..
                } => Some((side, scale)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Moves the views the new side view of the open dialog belongs to for it, as part of the
    /// choice that asks for it.
    pub(crate) fn make_room(&mut self, cx: &ViewCx<'_>) {
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return;
        };
        let Choice {
            ref showing, scale, ..
        } = dialog.choices.now;
        let &Showing::Side { of, side, gap } = showing else {
            return;
        };
        let size_of = |drawing: &Drawing, view: &View| self.estimate(cx, drawing, view);
        let fit = (self.tool(cx)).fit_side(of, side, gap, scale, &size_of);
        if let Some(Dialog::View(dialog)) = &mut self.dialog {
            dialog.choices.now.moved = fit.moved();
        }
    }

    /// Opens the dialog of the view `id`.
    pub(crate) fn edit_view(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.busy() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let Some((_, view)) = drawing.view(id) else {
            return;
        };
        let name = view_name(drawing, view);
        let title = match view.section() {
            Some(_) => name.into_owned(),
            None => format!("{name} view"),
        };
        self.open_dialog(cx, ViewDialog::new(id, false, title, Choice::of(view)));
    }

    /// Why Accept is off.
    pub(crate) fn blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return None;
        };
        let (source, direction) = match dialog.choices.now.showing {
            Showing::Model {
                source, direction, ..
            } => (source, direction),
            Showing::Side { .. } => return None,
            Showing::Section { .. } => return self.section_blocker(dialog),
        };
        let known = source.map(|source| cx.view.module_of(source).is_some());
        let extent = || self.extent(cx, source?, direction);
        let first = dialog.on_new_sheet || self.sheet(cx).is_none();
        let blocker = DrawingTool::source_blocker(known, first, extent);
        let left = || {
            self.leaves_nothing(cx, dialog)
                .then_some(Refusal::NothingLeft)
        };
        blocker.or_else(left).map(Refusal::text)
    }

    /// Width, height and depth of `source` as a view from that `direction` sees it, `None` until
    /// it is built.
    fn extent(&self, cx: &ViewCx<'_>, source: DataId, direction: Direction) -> Option<[f64; 3]> {
        let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, source) else {
            return None;
        };
        Some(extent(self.lines.sizes.of(&model)?, direction.into()))
    }

    /// What Accept of `dialog` writes with `tool`, nothing while the view shows nothing.
    pub(crate) fn view_changes(
        &self,
        cx: &ViewCx<'_>,
        tool: DrawingTool<'_>,
        dialog: &ViewDialog,
    ) -> Result<Writes, Refusal> {
        if !dialog.new {
            return dialog.edits(tool);
        }
        let choice = &dialog.choices.now;
        let none = || Ok(Writes::new());
        match choice.showing {
            Showing::Model { source: None, .. } => none(),
            Showing::Model {
                source: Some(source),
                direction,
                ..
            } => {
                if let Some(sheet) = self.sheet(cx).filter(|_| !dialog.on_new_sheet) {
                    let free = || self.default_place(cx, sheet, source, choice);
                    let view = choice.view(dialog.id, free);
                    return view.map_or_else(none, |view| tool.add_view(sheet.id, view, None));
                }
                let seen = self.extent(cx, source, direction);
                let sheet = tool.new_sheet(dialog.sheet, None, seen)?;
                let view = choice.view(dialog.id, || middle(&sheet));
                view.map_or_else(none, |view| tool.add_sheet(sheet, view))
            }
            Showing::Side { of, .. } => {
                let (sheet, _) = tool.drawing().view(of).ok_or(Refusal::Gone)?;
                let view = choice.view(dialog.id, <[Finite; 2]>::default);
                view.map_or_else(none, |view| tool.add_view(sheet.id, view, choice.moved))
            }
            Showing::Section { .. } => self.new_section(cx, tool, dialog),
        }
    }

    /// [`Lines::size_on_paper`](crate::lines::Lines::size_on_paper) for a view whose lines nobody asked for yet.
    pub(crate) fn estimate(&self, cx: &ViewCx<'_>, drawing: &Drawing, view: &View) -> [f64; 2] {
        let known = || {
            let (subject, scale) = Subject::of(drawing, view).zip(drawing.scale_of(view.id))?;
            if let Some(size) = self.lines.size_of(&subject, scale) {
                return Some(size);
            }
            let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, subject.source) else {
                return None;
            };
            let [width, height, _] = extent(self.lines.sizes.of(&model)?, subject.seen);
            Some([width, height].map(|side| side * scale.factor()))
        };
        known().unwrap_or(UNKNOWN)
    }

    /// Where a new view of `source` lies on `sheet` until it is dragged.
    fn default_place(
        &self,
        cx: &ViewCx<'_>,
        sheet: &Sheet,
        source: DataId,
        choice: &Choice,
    ) -> [Finite; 2] {
        let drawing = Self::drawing(cx.view, self.data);
        let Showing::Model {
            direction,
            explosion,
            ref left_out,
            ..
        } = choice.showing
        else {
            return middle(sheet);
        };
        let subject = Subject {
            source,
            seen: direction.into(),
            smooth: choice.smooth,
            axes: choice.axes,
            explosion,
            left_out: left_out.clone(),
            cut: None,
        };
        let scale = choice.scale.unwrap_or(sheet.scale);
        let size = self.lines.size_of(&subject, scale).unwrap_or(UNKNOWN);
        let size_of = |drawing: &Drawing, view: &View| self.lines.size_on_paper(drawing, view);
        let areas = self.tool(cx).areas(sheet.id, &size_of);
        let taken: Vec<_> = areas.iter().map(|(_, area)| *area).collect();
        let mut marks = self.marks(drawing, sheet, &areas);
        // The scale written below the view keeps clear of them too.
        if let Some(label) = label_below(None, scale, sheet.scale, size) {
            for mark in &mut marks {
                mark.high[1] -= label.at[1] + size[1] / 2.0;
            }
        }
        clear_place(sheet, &taken, &marks, size).map(fine)
    }

    /// What the notes, the dimensions, the scales below the views and the parts lists of `sheet`
    /// take of it.
    pub(crate) fn marks(
        &self,
        drawing: &Drawing,
        sheet: &Sheet,
        areas: &[(Uuid, Area)],
    ) -> Vec<Area> {
        let mut marks = self.fixed_marks(drawing, sheet, areas);
        marks.extend(self.lists.taken(sheet.id));
        marks
    }

    /// [`Self::marks`] without the parts lists and their numbers.
    pub(crate) fn fixed_marks(
        &self,
        drawing: &Drawing,
        sheet: &Sheet,
        areas: &[(Uuid, Area)],
    ) -> Vec<Area> {
        let middle = |id| {
            let (_, view) = drawing.view(id)?;
            self.lines.middle_of(&Subject::of(drawing, view)?)
        };
        model_io::sheet::marks(drawing, sheet, areas, middle, |dimension| {
            let measured = self.dimensions.last(dimension.id)?;
            Some(measured.mark(dimension.at.map(Finite::get)))
        })
    }

    /// The assemblies and parts of the project, which a view can show, in the order of the project
    /// page, each assembly followed by the parts modeled inside it.
    pub(crate) fn drawable(cx: &ViewCx<'_>) -> Vec<Drawable> {
        let own = project::ModuleId::from_module::<DrawingModule>();
        let listed = |name: String, data: DataId, inline: bool| {
            let kind = cx.shared.kinds.of(cx.view.module_of(data)?)?;
            (kind.module() != own).then(|| Drawable {
                name,
                data,
                icon: kind.icon(),
                inline,
            })
        };
        let placed = workspace_kit::document_order::Placed::of(cx.view);
        let mut documents: Vec<_> = (cx.view.documents())
            .filter_map(|document| {
                let group = placed.group(document.kind(), document.primary());
                let row = listed(document.name().into_owned(), document.primary(), false)?;
                Some((group, row))
            })
            .collect();
        documents.sort_by(|(a_group, a), (b_group, b)| {
            workspace_kit::document_order::document_order((*a_group, &a.name), (*b_group, &b.name))
        });
        (documents.into_iter())
            .flat_map(|(_, document)| {
                let assembly = cx.view.open_data_by_id::<AssemblyModule>(document.data);
                let mut parts: Vec<_> = (assembly.iter())
                    .flat_map(|assembly| assembly.persistent.parts())
                    .filter_map(|part| listed(part.name.clone(), part.data, true))
                    .collect();
                parts.sort_by(|a, b| workspace_kit::ui::library::name_order(&a.name, &b.name));
                std::iter::once(document).chain(parts)
            })
            .collect()
    }

    /// The inputs of the dialog, and what it says below them.
    pub(crate) fn view_body<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        dialog: &'a ViewDialog,
    ) -> (Element<'a, Message>, Option<Element<'a, Message>>) {
        let drawing = Self::drawing(cx.view, self.data);
        let choice = &dialog.choices.now;
        let (what, scale) = match choice.showing {
            Showing::Model { .. } => {
                let sheet = self.sheet(cx).filter(|_| !dialog.on_new_sheet);
                let sheet = sheet.map(|sheet| scale_name(sheet.scale));
                let follows = sheet.map_or_else(|| "Fits the sheet".into(), of_the("Sheet's"));
                (self.model_rows(cx, dialog), Some(follows))
            }
            Showing::Side { of, side, .. } => {
                let parent = drawing.view(of).map(|(_, view)| view_name(drawing, view));
                let parent = parent.unwrap_or(Cow::Borrowed("View"));
                let follows = drawing.scale_of(of).map(scale_name);
                let field = if dialog.new {
                    self.parent_field(cx, drawing, dialog.dropped.list, of, &parent)
                } else {
                    text(format!("Side of {parent}"))
                        .size(icara::theme::TEXT_BODY)
                        .into()
                };
                let sides = segments("Seen from", side, SIDES, |side| {
                    Some(DialogMessage::View(ViewMessage::Side(side)))
                });
                (
                    // A short sheet shows the choice each new side view is about.
                    column![field, icara::short_end(sides)].spacing(8).into(),
                    follows.map(of_the(&format!("As {parent}"))),
                )
            }
            Showing::Section { ref cut, .. } => {
                let Some((of, cut)) = cut else {
                    // The rest comes with the line, which is all there is to do first.
                    return (Self::line_hint(dialog), None);
                };
                let parent = name_of(drawing, *of);
                let follows = drawing.scale_of(*of).map(scale_name);
                (
                    self.section_rows(cx, dialog, *of, cut),
                    follows.map(of_the(&format!("As {parent}"))),
                )
            }
        };
        let body = column![
            what,
            scale_field(
                choice.scale,
                scale,
                dialog.dropped.list,
                &dialog.dropped.typed
            ),
            icara::checkbox("Hidden lines", choice.hidden, |on| {
                Message::Dialog(DialogMessage::View(ViewMessage::Hidden(on)))
            }),
            icara::checkbox("Tangent edges", choice.smooth, |on| {
                Message::Dialog(DialogMessage::View(ViewMessage::Smooth(on)))
            }),
            icara::checkbox("Center marks", choice.centers, |on| {
                Message::Dialog(DialogMessage::View(ViewMessage::Centers(on)))
            }),
            icara::checkbox("Center lines", choice.axes, |on| {
                Message::Dialog(DialogMessage::View(ViewMessage::Axes(on)))
            }),
        ]
        .spacing(8);
        let body = icara::option_help(body, HELP);
        (body.into(), self.view_notes(cx, dialog))
    }

    /// The field picking the view a new side view belongs to, now `of`, which is called `parent`.
    fn parent_field<'a>(
        &self,
        cx: &ViewCx<'a>,
        drawing: &'a Drawing,
        open: Option<List>,
        of: Uuid,
        parent: &str,
    ) -> Element<'a, Message> {
        let rows = || {
            let views = self.sheet(cx).into_iter().flat_map(Sheet::views);
            let tool = DrawingTool::new(drawing);
            let have_sides = views.filter(|view| tool.takes_sides(view.id));
            let row = |view: &View| {
                let pick = DialogMessage::View(ViewMessage::Of(view.id));
                let name = view_name(drawing, view).into_owned();
                icara::tree_row(icara::RowIcon::Icon(view_icon(view)), name)
                    .selected(view.id == of)
                    .on_press(Message::Dialog(pick))
                    .into()
            };
            have_sides.map(row).collect()
        };
        let field = icara::selection_field("Side of", Some(parent.to_owned()), "");
        drop_list(field, List::Views, open, rows, None)
    }

    /// The row picking the exploded view `shown` of the assembly `source`, `None` when it has none
    /// and the view shows none.
    fn explosion_field<'a>(
        cx: &ViewCx<'a>,
        open: Option<List>,
        source: DataId,
        shown: Option<Uuid>,
    ) -> Option<Element<'a, Message>> {
        const TOGETHER: &str = "Assembled";
        let explosions = explosions_of(cx.view, source);
        if explosions.is_empty() && shown.is_none() {
            return None;
        }
        let row = |icon, name: String, id: Option<Uuid>| {
            let pick = DialogMessage::View(ViewMessage::Explode(id));
            icara::tree_row(icara::RowIcon::Icon(icon), name)
                .selected(shown == id)
                .on_press(Message::Dialog(pick))
                .into()
        };
        let rows = || {
            let apart =
                (explosions.iter()).map(|e| row(icara::Icon::Explode, e.name.clone(), Some(e.id)));
            std::iter::once(row(icara::Icon::Assembly, TOGETHER.into(), None))
                .chain(apart)
                .collect()
        };
        let name = shown.map_or(TOGETHER, |id| {
            explosion_of(cx.view, source, id).map_or("Gone", |shown| &shown.name)
        });
        let field = icara::selection_field("Exploded view", Some(name.to_owned()), "");
        Some(drop_list(field, List::Explosions, open, rows, None))
    }

    /// The Shows, Exploded view and Direction rows of a view of a model.
    fn model_rows<'a>(&self, cx: &ViewCx<'a>, dialog: &ViewDialog) -> Element<'a, Message> {
        let Showing::Model {
            source,
            direction,
            explosion,
            ref left_out,
            ..
        } = dialog.choices.now.showing
        else {
            return column![].into();
        };
        let name = source.map(|source| {
            let name = workspace_kit::documents::source_name(cx.view, source);
            // Two assemblies can each hold a part of one name.
            match assembly_around(cx.view, source) {
                Some(assembly) => format!("{name} in {assembly}"),
                None => name,
            }
        });
        let field = icara::selection_field("Shows", name, "Pick a part or an assembly");
        let rows = || {
            let documents = Self::drawable(cx);
            if documents.is_empty() {
                return vec![note("This project has no part or assembly yet.")];
            }
            (documents.into_iter())
                .map(|listed| {
                    let pick = Message::Dialog(DialogMessage::View(ViewMessage::Show(listed.data)));
                    let row = icara::tree_row(icara::RowIcon::Icon(listed.icon), listed.name)
                        .selected(source == Some(listed.data))
                        .on_press(pick);
                    let indent = if listed.inline { 16.0 } else { 0.0 };
                    container(row)
                        .padding(iced::Padding::ZERO.left(indent))
                        .into()
                })
                .collect()
        };
        let shows = drop_list(field, List::Sources, dialog.dropped.list, rows, None);
        let has_sides = self.tool(cx).has_sides(dialog.id);
        let directions = segments("Direction", direction, DIRECTIONS, |direction| {
            (direction != Direction::Iso || !has_sides)
                .then_some(DialogMessage::View(ViewMessage::From(direction)))
        });
        let explosions = source
            .filter(|source| cx.view.module_of(*source).is_some())
            .and_then(|of| Self::explosion_field(cx, dialog.dropped.list, of, explosion));
        column![shows]
            .push(explosions)
            .push(source.and_then(|of| self.parts_field(cx, dialog.dropped.list, of, left_out)))
            .push(icara::short_end(directions))
            .push(has_sides.then(|| note(Refusal::HasSides.text())))
            .spacing(8)
            .into()
    }

    /// What the view `id` of `drawing` lies on, and what helps, unless the sheet has no room for it.
    fn lies_on(cx: &ViewCx<'_>, drawing: &Drawing, id: Uuid) -> Option<String> {
        let state = Self::state(cx)?;
        // Without its lines the size of a view is a guess.
        let mut views = (state.sheet.views.iter()).filter(|view| view.picture.0.is_some());
        let view =
            (views.clone()).find(|view| view.id == id && misfit_text(drawing, view).is_none())?;
        let area = view.area();
        let below = views.find(|view| view.id != id && view.area().overlaps(&area))?;
        let [name, below] = [id, below.id].map(|id| name_of(drawing, id));
        Some(format!(
            "{name} lies on {below}. Choose a smaller scale or drag it."
        ))
    }

    /// What keeps a view from its place on the sheet, the first among `of` and the side views that
    /// move with it, or among all without one: that the sheet has no room for it, else that it
    /// passes the border or lies on the title block.
    pub(crate) fn misplaced(&self, cx: &ViewCx<'_>, of: Option<Uuid>) -> Option<String> {
        let preview = self.preview(cx);
        let (state, sheet) = Self::state(cx).zip(self.sheet_of(&preview))?;
        misplaced_on(&preview, sheet, &state.sheet.views, of)
    }

    /// What is wrong with the view of `dialog`, and why Accept is off.
    fn view_notes<'a>(&self, cx: &ViewCx<'a>, dialog: &ViewDialog) -> Option<Element<'a, Message>> {
        let trouble = self.status(dialog.id);
        let preview = self.preview(cx);
        let nothing = if self.leaves_nothing(cx, dialog) {
            Some(Refusal::NothingLeft)
        } else {
            (trouble == Some(Trouble::NotCut) && !self.draws_cut()).then_some(Refusal::CutsNothing)
        };
        let left = nothing.map(|why| icara::StatusLine::error(why.text()));
        let shown_already = [Trouble::LeftOut, Trouble::NotCut];
        let trouble = trouble.filter(|trouble| !shown_already.contains(trouble));
        let status = trouble.map(|trouble| {
            let source = preview.seen(dialog.id).map(|(source, _)| source);
            let name = source.map(|source| workspace_kit::documents::source_name(cx.view, source));
            icara::StatusLine::error(trouble.text(&name.unwrap_or_default(), cx.view))
        });
        let gone = matches!(dialog.choices.now.showing, Showing::Model { .. })
            && Self::misses_explosion(cx.view, &preview, dialog.id);
        let gone = gone.then(|| icara::StatusLine::warning(GONE));
        // The status already says that what it showed is gone.
        let hint =
            (self.blocker(cx)).filter(|_| nothing.is_none() && trouble != Some(Trouble::Gone));
        let covers = Self::lies_on(cx, &preview, dialog.id).map(icara::StatusLine::warning);
        let misplaced = (self.misplaced(cx, Some(dialog.id))).map(icara::StatusLine::warning);
        // Above the footer, so the inputs stay in place when a line comes or goes.
        let below = lines(hint.map(str::to_owned));
        let lines = (left.into_iter())
            .chain(status)
            .chain(gone)
            .chain(covers)
            .chain(misplaced);
        let status: Vec<_> = lines.collect();
        (!status.is_empty() || below.is_some())
            .then(|| column![icara::status_block(status)].push(below).into())
    }
}

/// [`DrawingWorkspace::misplaced`] for the views of `sheet` of `drawing`, placed as `views`.
pub fn misplaced_on(
    drawing: &Drawing,
    sheet: &Sheet,
    views: &[PlacedView],
    of: Option<Uuid>,
) -> Option<String> {
    let mut along: Vec<Uuid> = of.into_iter().collect();
    let mut views: Vec<_> = views.iter().collect();
    views.retain(|view| {
        // A view comes before its sides.
        if view.rail.is_some_and(|rail| along.contains(&rail.of)) {
            along.push(view.id);
        }
        of.is_none() || along.contains(&view.id)
    });
    if let Some(text) = views.iter().find_map(|view| misfit_text(drawing, view)) {
        return Some(text);
    }
    let (id, over) = (views.iter()).find_map(|view| Some((view.id, over(sheet, &view.area())?)))?;
    let name = if of == Some(id) {
        "It".into()
    } else {
        name_of(drawing, id)
    };
    let does = match over {
        Over::Border => "passes the border of the sheet",
        Over::TitleBlock => "lies on the title block",
    };
    Some(format!("{name} {does}."))
}

/// The name of the assembly `source` is modeled inside, `None` for one with its own document.
fn assembly_around(view: &project::ProjectView, source: DataId) -> Option<String> {
    let (assembly, _) = workspace_kit::documents::inline_host(view, source)?;
    Some(workspace_kit::documents::source_name(view, assembly))
}

/// Puts `name` before the scale a view takes from it.
fn of_the(name: &str) -> impl Fn(String) -> String + use<'_> {
    move |scale| format!("{name}, {scale}")
}
