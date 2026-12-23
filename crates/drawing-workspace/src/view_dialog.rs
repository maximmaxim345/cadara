//! The View dialog: what a view shows, from where and how, previewed on the sheet until Accept
//! writes it.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, lines, scale_field, segments, Dialog, List, Steps};
use crate::lines::{Subject, Trouble};
use crate::panels::{note, scale_name, view_name};
use crate::place::{clear_place, inside, Taken};
use crate::sheet_view::UNKNOWN;
use crate::{start, Cx, DrawingWorkspace, Message, ViewCx};
use assembly_module::AssemblyModule;
use drawing_module::{
    Direction, Drawing, DrawingModule, DrawingTransaction, Finite, Scale, Sheet, Shows, Side, View,
    ViewChange,
};
use iced::widget::{column, container, text};
use iced::Element;
use model_cache::Soon;
use project::DataId;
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

/// In the order a new side view tries them.
pub const SIDES: [(&str, Side); 4] = [
    ("Right", Side::Right),
    ("Above", Side::Above),
    ("Left", Side::Left),
    ("Below", Side::Below),
];

/// Millimeters of paper between a view and a new side view of it, which leave room for dimensions.
const GAP: f64 = 20.0;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    Model {
        source: Option<DataId>,
        direction: Direction,
        /// Where the view lies, `None` for a place clear of the other views.
        at: Option<[Finite; 2]>,
    },
    Side {
        of: Uuid,
        side: Side,
        gap: Finite,
    },
}

/// The inputs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub showing: Showing,
    pub scale: Option<Scale>,
    pub hidden: bool,
    pub smooth: bool,
    /// Whether [`Self::hidden`] and [`Self::smooth`] were set in the dialog, so a new side view
    /// keeps them when it goes to another view.
    pub lines_set: [bool; 2],
}

impl Choice {
    /// Without hidden and smooth lines, at the scale it takes on its own.
    const fn new(showing: Showing) -> Self {
        Self {
            showing,
            scale: None,
            hidden: false,
            smooth: false,
            lines_set: [false; 2],
        }
    }

    /// With the hidden and smooth lines of `parent` where the dialog set none.
    const fn taking_after(mut self, parent: &View) -> Self {
        let [hidden, smooth] = self.lines_set;
        self.hidden = if hidden { self.hidden } else { parent.hidden };
        self.smooth = if smooth { self.smooth } else { parent.smooth };
        self
    }
}

/// Messages of the View dialog.
#[derive(Debug, Clone, Copy)]
pub enum ViewMessage {
    Show(DataId),
    From(Direction),
    Of(Uuid),
    Side(Side),
    Hidden(bool),
    Smooth(bool),
}

#[derive(Debug)]
pub struct ViewDialog {
    pub id: Uuid,
    /// The sheet a first view brings along.
    sheet: Uuid,
    /// The view is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
    pub list: Option<List>,
    /// The scale being typed.
    pub typed: String,
    title: String,
}

impl ViewDialog {
    fn new(id: Uuid, new: bool, title: String, choice: Choice) -> Self {
        Self {
            id,
            sheet: Uuid::new_v4(),
            new,
            choices: Steps::new(choice),
            list: None,
            typed: String::new(),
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

    pub fn applies_to(&self, drawing: &Drawing) -> bool {
        match self.choices.now.showing {
            _ if !self.new => drawing.view(self.id).is_some(),
            Showing::Side { of, .. } => has_sides(drawing, of),
            Showing::Model { .. } => true,
        }
    }

    pub fn update(&mut self, message: ViewMessage) {
        let mut choice = self.choices.now;
        match (message, &mut choice.showing) {
            (ViewMessage::Show(new), Showing::Model { source, .. }) => *source = Some(new),
            (ViewMessage::From(new), Showing::Model { direction, .. }) => *direction = new,
            (ViewMessage::Side(new), Showing::Side { side, .. }) => *side = new,
            (ViewMessage::Hidden(hidden), _) if hidden != choice.hidden => {
                choice.hidden = hidden;
                choice.lines_set[0] = true;
            }
            (ViewMessage::Smooth(smooth), _) if smooth != choice.smooth => {
                choice.smooth = smooth;
                choice.lines_set[1] = true;
            }
            _ => {}
        }
        self.choices.set(choice);
    }

    /// Takes the place or the gap a drag gave the view.
    pub fn place(&mut self, change: &ViewChange) {
        let mut choice = self.choices.now;
        match (change, &mut choice.showing) {
            (ViewChange::SetPlace(new), Showing::Model { at, .. }) => *at = Some(*new),
            (ViewChange::SetGap(new), Showing::Side { gap, .. }) => *gap = *new,
            _ => {}
        }
        self.choices.set(choice);
    }

    /// The changes from what the view on the sheet was when the dialog opened.
    fn edits(&self) -> Vec<DrawingTransaction> {
        let Steps { now, opened, .. } = &self.choices;
        let mut changes = Vec::new();
        match (now.showing, opened.showing) {
            (
                Showing::Model {
                    source,
                    direction,
                    at,
                },
                Showing::Model {
                    source: old_source,
                    direction: old_direction,
                    at: old_at,
                },
            ) => {
                let source = source.filter(|_| source != old_source);
                changes.extend(source.map(ViewChange::SetSource));
                changes.extend(
                    (direction != old_direction).then_some(ViewChange::SetDirection(direction)),
                );
                changes.extend(at.filter(|_| at != old_at).map(ViewChange::SetPlace));
            }
            (
                Showing::Side { side, gap, .. },
                Showing::Side {
                    side: old_side,
                    gap: old_gap,
                    ..
                },
            ) => {
                changes.extend((side != old_side).then_some(ViewChange::SetSide(side)));
                changes.extend((gap != old_gap).then_some(ViewChange::SetGap(gap)));
            }
            _ => {}
        }
        changes.extend((now.scale != opened.scale).then_some(ViewChange::SetScale(now.scale)));
        changes.extend((now.hidden != opened.hidden).then_some(ViewChange::SetHidden(now.hidden)));
        changes.extend((now.smooth != opened.smooth).then_some(ViewChange::SetSmooth(now.smooth)));
        let id = self.id;
        (changes.into_iter())
            .map(|change| DrawingTransaction::EditView { id, change })
            .collect()
    }
}

impl DrawingWorkspace {
    fn open_dialog(&mut self, cx: &mut Cx<'_>, dialog: ViewDialog) {
        self.dialog = Some(Dialog::View(dialog));
        cx.request(workspace::Request::ShowView);
    }

    /// Opens the dialog for a new view, of what the views on the sheet show.
    pub(crate) fn add_view(&mut self, cx: &mut Cx<'_>) {
        if self.dialog.is_some() {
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
        });
        let mut dialog = ViewDialog::new(Uuid::new_v4(), true, "Base view".into(), choice);
        dialog.list = source.is_none().then_some(List::Sources);
        self.open_dialog(cx, dialog);
    }

    /// The view a new side view belongs to: the selected one, else the first that has sides.
    pub(crate) fn side_parent(&self, cx: &ViewCx<'_>) -> Option<Uuid> {
        let drawing = Self::drawing(cx.view, self.data);
        if let Some(selected) = Self::selected(cx) {
            return Some(selected).filter(|id| has_sides(drawing, *id));
        }
        let mut views = self.sheet(cx)?.views().iter().map(|view| view.id);
        views.find(|id| has_sides(drawing, *id))
    }

    /// Why no side view can be added, `None` when one can.
    pub(crate) fn no_parent_tip(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if self.side_parent(cx).is_some() {
            return None;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let views = self.sheet(cx).map_or(&[][..], Sheet::views);
        Some(if views.is_empty() {
            "Add a base view first"
        } else if views.iter().any(|view| has_sides(drawing, view.id)) {
            "Select a view that is not Iso first"
        } else {
            "Add a base view that is not Iso first"
        })
    }

    /// Opens the dialog for a new side view.
    pub(crate) fn add_side(&mut self, cx: &mut Cx<'_>) {
        if self.dialog.is_some() {
            return;
        }
        let read = cx.read();
        let Some(of) = self.side_parent(&read) else {
            return;
        };
        let Some((_, parent)) = Self::drawing(read.view, self.data).view(of) else {
            return;
        };
        let gap = Finite::try_from(GAP).unwrap_or_default();
        let side = self.free_side(&read, of, gap, None);
        let choice = Choice::new(Showing::Side { of, side, gap }).taking_after(parent);
        let dialog = ViewDialog::new(Uuid::new_v4(), true, "Side view".into(), choice);
        self.open_dialog(cx, dialog);
    }

    /// Makes the new side view of the open dialog one of the view `of`, on the side it would take
    /// there.
    pub(crate) fn change_parent(&mut self, cx: &ViewCx<'_>, of: Uuid) {
        let drawing = Self::drawing(cx.view, self.data);
        let Some((_, parent)) = drawing.view(of).filter(|_| has_sides(drawing, of)) else {
            return;
        };
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return;
        };
        let mut choice = dialog.choices.now;
        let Showing::Side { of: old, gap, .. } = choice.showing else {
            return;
        };
        if dialog.new && of != old {
            let side = self.free_side(cx, of, gap, choice.scale);
            choice.showing = Showing::Side { of, side, gap };
            choice = choice.taking_after(parent);
        }
        if let Some(Dialog::View(dialog)) = &mut self.dialog {
            dialog.list = None;
            dialog.choices.set(choice);
        }
    }

    /// The first side of the view `of` without a view where a new one at `scale`, `gap` away, lies
    /// inside the border and clear of the others, else the first without a view.
    fn free_side(&self, cx: &ViewCx<'_>, of: Uuid, gap: Finite, scale: Option<Scale>) -> Side {
        let drawing = Self::drawing(cx.view, self.data);
        let Some((sheet, _)) = drawing.view(of) else {
            return Side::Right;
        };
        let taken = |side: Side| {
            (sheet.views().iter()).any(
                |view| matches!(view.shows, Shows::Side { of: o, side: s, .. } if o == of && s == side),
            )
        };
        let fits = |side: Side| {
            let view = View {
                scale,
                ..View::new(Shows::Side { of, side, gap })
            };
            let id = view.id;
            let mut tried = drawing.clone();
            module::DataSection::apply(
                &mut tried,
                DrawingTransaction::AddView {
                    sheet: sheet.id,
                    view,
                },
            );
            let size = |view: &View| self.estimate(cx, &tried, view);
            let mut others = Vec::new();
            let mut own = None;
            for (placed, at) in tried.places(sheet.id, size) {
                let size = tried.view(placed).map_or(UNKNOWN, |(_, view)| size(view));
                if placed == id {
                    own = Some(Taken { at, size });
                } else {
                    others.push(Taken { at, size });
                }
            }
            own.is_some_and(|own| {
                inside(sheet.size(), own.at, own.size) && !others.iter().any(|o| o.covers(&own))
            })
        };
        let free: Vec<_> = (SIDES.iter())
            .map(|(_, side)| *side)
            .filter(|side| !taken(*side))
            .collect();
        (free.iter().copied().find(|side| fits(*side)))
            .or_else(|| free.first().copied())
            .unwrap_or(Side::Right)
    }

    /// Opens the dialog of the view `id`.
    pub(crate) fn edit_view(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.dialog.is_some() {
            return;
        }
        let drawing = Self::drawing(cx.view, self.data);
        let Some((_, view)) = drawing.view(id) else {
            return;
        };
        let showing = match view.shows {
            Shows::Model {
                source,
                direction,
                at,
            } => Showing::Model {
                source: Some(source),
                direction,
                at: Some(at),
            },
            Shows::Side { of, side, gap } => Showing::Side { of, side, gap },
        };
        let choice = Choice {
            showing,
            scale: view.scale,
            hidden: view.hidden,
            smooth: view.smooth,
            lines_set: [false; 2],
        };
        let title = format!("{} view", view_name(drawing, view));
        self.open_dialog(cx, ViewDialog::new(id, false, title, choice));
    }

    /// Why Accept is off.
    pub(crate) fn blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return None;
        };
        let Showing::Model {
            source, direction, ..
        } = dialog.choices.now.showing
        else {
            return None;
        };
        let Some(source) = source else {
            return Some("Pick what the view shows.");
        };
        if cx.view.module_of(source).is_none() {
            return Some("What this view showed was deleted. Pick something else.");
        }
        // The scale of the first sheet comes from what its view shows.
        (self.sheet(cx).is_none() && self.first_sheet(cx, source, direction).is_none())
            .then_some("It has no shape to draw yet, or is still being built.")
    }

    /// The sheet a drawing without sheets starts with.
    fn first_sheet(&self, cx: &ViewCx<'_>, source: DataId, direction: Direction) -> Option<Sheet> {
        let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, source) else {
            return None;
        };
        Some(
            start::first_sheet(source, direction, self.lines.sizes.of(&model))
                .ok()?
                .0,
        )
    }

    /// What Accept of `dialog` writes.
    pub(crate) fn view_changes(
        &self,
        cx: &ViewCx<'_>,
        dialog: &ViewDialog,
    ) -> Vec<DrawingTransaction> {
        if !dialog.new {
            return dialog.edits();
        }
        let choice = dialog.choices.now;
        let mut changes = Vec::new();
        let (sheet, shows) = match choice.showing {
            Showing::Model { source: None, .. } => return changes,
            Showing::Model {
                source: Some(source),
                direction,
                at,
            } => {
                let (sheet, free) = if let Some(sheet) = self.sheet(cx) {
                    let free = || self.default_place(cx, sheet, source, choice);
                    (sheet.id, at.unwrap_or_else(free))
                } else if let Some(mut sheet) = self.first_sheet(cx, source, direction) {
                    sheet.id = dialog.sheet;
                    let place = (dialog.sheet, at.unwrap_or_else(|| start::middle(&sheet)));
                    changes.push(DrawingTransaction::AddSheet(sheet));
                    place
                } else {
                    return changes;
                };
                let shows = Shows::Model {
                    source,
                    direction,
                    at: free,
                };
                (sheet, shows)
            }
            Showing::Side { of, side, gap } => {
                let Some((sheet, _)) = Self::drawing(cx.view, self.data).view(of) else {
                    return changes;
                };
                (sheet.id, Shows::Side { of, side, gap })
            }
        };
        let view = View {
            id: dialog.id,
            shows,
            scale: choice.scale,
            hidden: choice.hidden,
            smooth: choice.smooth,
        };
        changes.push(DrawingTransaction::AddView { sheet, view });
        changes
    }

    /// Width and height on paper of `view` of `drawing`, [`UNKNOWN`] until its model is built.
    pub(crate) fn size_of(&self, drawing: &Drawing, view: &View) -> [f64; 2] {
        (Self::subject(drawing, view).zip(drawing.scale_of(view.id)))
            .and_then(|(subject, scale)| self.lines.size_of(subject, scale))
            .unwrap_or(UNKNOWN)
    }

    /// [`Self::size_of`] for a view whose lines nobody asked for yet.
    fn estimate(&self, cx: &ViewCx<'_>, drawing: &Drawing, view: &View) -> [f64; 2] {
        let known = || {
            let (subject, scale) = Self::subject(drawing, view).zip(drawing.scale_of(view.id))?;
            if let Some(size) = self.lines.size_of(subject, scale) {
                return Some(size);
            }
            let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, subject.source) else {
                return None;
            };
            let [width, height, _] = start::extent(self.lines.sizes.of(&model)?, subject.seen);
            Some([width, height].map(|side| side * scale.factor()))
        };
        known().unwrap_or(UNKNOWN)
    }

    /// What the lines of `view` of `drawing` are of.
    pub(crate) fn subject(drawing: &Drawing, view: &View) -> Option<Subject> {
        let (source, seen) = drawing.seen(view.id)?;
        Some(Subject {
            source,
            seen,
            smooth: view.smooth,
        })
    }

    /// Where a new view of `source` lies on `sheet` until it is dragged.
    fn default_place(
        &self,
        cx: &ViewCx<'_>,
        sheet: &Sheet,
        source: DataId,
        choice: Choice,
    ) -> [Finite; 2] {
        let drawing = Self::drawing(cx.view, self.data);
        let Showing::Model { direction, .. } = choice.showing else {
            return start::middle(sheet);
        };
        let subject = Subject {
            source,
            seen: direction.into(),
            smooth: choice.smooth,
        };
        let scale = choice.scale.unwrap_or(sheet.scale);
        let size = self.lines.size_of(subject, scale).unwrap_or(UNKNOWN);
        let size_of = |view: &View| self.size_of(drawing, view);
        let taken: Vec<_> = (drawing.places(sheet.id, size_of).into_iter())
            .filter_map(|(id, at)| {
                let size = size_of(drawing.view(id)?.1);
                Some(Taken { at, size })
            })
            .collect();
        clear_place(sheet.size(), &taken, size).map(|at| Finite::try_from(at).unwrap_or_default())
    }

    /// The parts and assemblies of the project by name, which a view can show, each assembly
    /// followed by the parts modeled inside it.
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
        let by_name = |rows: &mut Vec<Drawable>| {
            rows.sort_by(|a, b| workspace_kit::ui::library::name_order(&a.name, &b.name));
        };
        let mut documents: Vec<_> = (cx.view.documents())
            .filter_map(|document| listed(document.name().into_owned(), document.primary(), false))
            .collect();
        by_name(&mut documents);
        (documents.into_iter())
            .flat_map(|document| {
                let assembly = cx.view.open_data_by_id::<AssemblyModule>(document.data);
                let mut parts: Vec<_> = (assembly.iter())
                    .flat_map(|assembly| assembly.persistent.parts())
                    .filter_map(|part| listed(part.name.clone(), part.data, true))
                    .collect();
                by_name(&mut parts);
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
        let choice = dialog.choices.now;
        let (what, scale) = match choice.showing {
            Showing::Model {
                source, direction, ..
            } => {
                let sheet = self.sheet(cx).map(|sheet| scale_name(sheet.scale));
                let follows = sheet.map_or_else(|| "Fits the sheet".into(), of_the("Sheet's"));
                (
                    self.model_rows(cx, dialog, source, direction),
                    Some(follows),
                )
            }
            Showing::Side { of, side, .. } => {
                let parent = drawing.view(of).map(|(_, view)| view_name(drawing, view));
                let parent = parent.unwrap_or("View");
                let follows = drawing.scale_of(of).map(scale_name);
                let field = if dialog.new {
                    self.parent_field(cx, drawing, dialog.list, of, parent)
                } else {
                    text(format!("Side of {parent}"))
                        .size(icara::theme::TEXT_BODY)
                        .into()
                };
                let sides = segments("Seen from", side, SIDES, |side| {
                    Some(DialogMessage::View(ViewMessage::Side(side)))
                });
                (
                    column![field, sides].spacing(8).into(),
                    follows.map(of_the(&format!("As {parent}"))),
                )
            }
        };
        let switch = [("Off", false), ("On", true)];
        let body = column![
            what,
            scale_field(choice.scale, scale, dialog.list, &dialog.typed),
            segments("Hidden lines", choice.hidden, switch, |on| {
                Some(DialogMessage::View(ViewMessage::Hidden(on)))
            }),
            segments("Tangent edges", choice.smooth, switch, |on| {
                Some(DialogMessage::View(ViewMessage::Smooth(on)))
            }),
        ]
        .spacing(8);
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
            let have_sides = views.filter(|view| has_sides(drawing, view.id));
            let row = |view: &View| {
                let icon = match view.shows {
                    Shows::Model { .. } => icara::Icon::BaseView,
                    Shows::Side { .. } => icara::Icon::SideView,
                };
                let pick = DialogMessage::View(ViewMessage::Of(view.id));
                let name = view_name(drawing, view).to_owned();
                icara::tree_row(icara::RowIcon::Icon(icon), name)
                    .selected(view.id == of)
                    .on_press(Message::Dialog(pick))
                    .into()
            };
            have_sides.map(row).collect()
        };
        let field = icara::selection_field("Side of", Some(parent.to_owned()), "");
        drop_list(field, List::Views, open, rows, None)
    }

    /// The Shows and Direction rows of a view of a model.
    fn model_rows<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ViewDialog,
        source: Option<DataId>,
        direction: Direction,
    ) -> Element<'a, Message> {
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
        let shows = drop_list(field, List::Sources, dialog.list, rows, None);
        let views = Self::drawing(cx.view, self.data).sheets().iter();
        let has_sides = (views.flat_map(Sheet::views)).any(|v| v.side_of() == Some(dialog.id));
        let directions = segments("Direction", direction, DIRECTIONS, |direction| {
            (direction != Direction::Iso || !has_sides)
                .then_some(DialogMessage::View(ViewMessage::From(direction)))
        });
        column![shows, directions]
            .push(has_sides.then(|| note("Iso is off, since this view has side views.")))
            .spacing(8)
            .into()
    }

    /// Says which view passes the border of the sheet, the first among `of` and the side views
    /// that move with it, or among all without one.
    pub(crate) fn outside(&self, cx: &ViewCx<'_>, of: Option<Uuid>) -> Option<String> {
        let state = Self::state(cx)?;
        let mut along: Vec<Uuid> = of.into_iter().collect();
        let passes = state.sheet.views.iter().find(|view| {
            // A view comes before its sides.
            if view.rail.is_some_and(|rail| along.contains(&rail.of)) {
                along.push(view.id);
            }
            (of.is_none() || along.contains(&view.id))
                && !inside(state.sheet.size, view.at, view.size)
        })?;
        if of == Some(passes.id) {
            return Some("It passes the border of the sheet.".into());
        }
        let preview = self.preview(cx);
        let name = view_name(&preview, preview.view(passes.id)?.1);
        Some(format!("{name} passes the border of the sheet."))
    }

    /// What is wrong with the view of `dialog`, and why Accept is off.
    fn view_notes<'a>(&self, cx: &ViewCx<'a>, dialog: &ViewDialog) -> Option<Element<'a, Message>> {
        let trouble = self.status(dialog.id);
        let status = trouble.map(|trouble| {
            let preview = self.preview(cx);
            let source = preview.seen(dialog.id).map(|(source, _)| source);
            let name = source.map(|source| workspace_kit::documents::source_name(cx.view, source));
            icara::StatusLine::error(trouble.text(&name.unwrap_or_default(), cx.view))
        });
        // The status already says that what it showed is gone.
        let hint = (self.blocker(cx)).filter(|_| trouble != Some(Trouble::Gone));
        let outside = self.outside(cx, Some(dialog.id));
        // Above the footer, so the inputs stay in place when a line comes or goes.
        let below = lines(hint.map(str::to_owned).into_iter().chain(outside));
        (status.is_some() || below.is_some())
            .then(|| column![icara::status_block(status)].push(below).into())
    }
}

/// The name of the assembly `source` is modeled inside, `None` for one with its own document.
fn assembly_around(view: &project::ProjectView, source: DataId) -> Option<String> {
    let (assembly, _) = workspace_kit::documents::inline_host(view, source)?;
    Some(workspace_kit::documents::source_name(view, assembly))
}

/// Whether the view `id` can have side views, which no Iso view has.
fn has_sides(drawing: &Drawing, id: Uuid) -> bool {
    let seen = drawing.seen(id);
    seen.is_some_and(|(_, seen)| seen.side(Side::Left).is_some())
}

/// Puts `name` before the scale a view takes from it.
fn of_the(name: &str) -> impl Fn(String) -> String + use<'_> {
    move |scale| format!("{name}, {scale}")
}
