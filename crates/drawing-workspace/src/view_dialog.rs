//! The View dialog: what a view shows, from where and how, previewed on the sheet until Accept
//! writes it.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, lines, scale_field, segments, Dialog, Dropped, List, Steps};
use crate::explosion::{explosion_of, explosions_of, GONE};
use crate::layout::subject;
use crate::lines::{Subject, Trouble};
use crate::panels::{misfit_text, name_of, note, view_name};
use crate::place::{clear_place, fine, over, way_clear, Over};
use crate::sheet_view::UNKNOWN;
use crate::{start, Cx, DrawingWorkspace, Message, ViewCx};
use assembly_module::AssemblyModule;
use drawing_module::{
    Area, Direction, Drawing, DrawingModule, DrawingTransaction, Finite, Scale, Sheet, Shows, Side,
    View, ViewChange,
};
use iced::widget::{column, container, text};
use iced::Element;
use model_cache::Soon;
use model_io::sheet::{scale_below, scale_name};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Showing {
    Model {
        source: Option<DataId>,
        direction: Direction,
        /// Where the view lies, `None` for a place clear of the other views.
        at: Option<[Finite; 2]>,
        /// The exploded view it shows its assembly as.
        explosion: Option<Uuid>,
    },
    Side {
        of: Uuid,
        side: Side,
        gap: Finite,
    },
}

/// The place a view moves to, with its sides, so that a new side view finds room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    view: Uuid,
    at: [Finite; 2],
}

/// Whether a new side view finds room on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    AsIs,
    /// Once the views it belongs to moved.
    Moved(Moved),
    Not,
}

/// The inputs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub showing: Showing,
    /// What moves for a new side view.
    pub moved: Option<Moved>,
    pub scale: Option<Scale>,
    pub hidden: bool,
    pub smooth: bool,
    pub centers: bool,
    /// Whether the last three were set in the dialog, so a new side view keeps them when it goes to
    /// another view.
    pub lines_set: [bool; 3],
}

impl Choice {
    /// With center marks and without hidden and smooth lines, at the scale it takes on its own.
    const fn new(showing: Showing) -> Self {
        Self {
            showing,
            moved: None,
            scale: None,
            hidden: false,
            smooth: false,
            centers: true,
            lines_set: [false; 3],
        }
    }

    /// With the hidden and smooth lines and center marks of `parent` where the dialog set none.
    const fn taking_after(mut self, parent: &View) -> Self {
        let [hidden, smooth, centers] = self.lines_set;
        self.hidden = if hidden { self.hidden } else { parent.hidden };
        self.smooth = if smooth { self.smooth } else { parent.smooth };
        self.centers = if centers {
            self.centers
        } else {
            parent.centers
        };
        self
    }
}

/// Messages of the View dialog.
#[derive(Debug, Clone, Copy)]
pub enum ViewMessage {
    Show(DataId),
    /// The exploded view to show, `None` for the parts together.
    Explode(Option<Uuid>),
    From(Direction),
    Of(Uuid),
    Side(Side),
    Hidden(bool),
    Smooth(bool),
    Centers(bool),
}

#[derive(Debug)]
pub struct ViewDialog {
    pub id: Uuid,
    /// The sheet a first view brings along.
    sheet: Uuid,
    /// The view is not on the sheet yet.
    pub new: bool,
    pub choices: Steps<Choice>,
    pub dropped: Dropped,
    title: String,
}

impl ViewDialog {
    fn new(id: Uuid, new: bool, title: String, choice: Choice) -> Self {
        Self {
            id,
            sheet: Uuid::new_v4(),
            new,
            choices: Steps::new(choice),
            dropped: Dropped::default(),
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

    /// The view it edits, or the one a new side view belongs to. A new view of a model needs none.
    pub const fn stands_on(&self) -> Option<Uuid> {
        match self.choices.now.showing {
            _ if !self.new => Some(self.id),
            Showing::Side { of, .. } => Some(of),
            Showing::Model { .. } => None,
        }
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
            (
                ViewMessage::Show(new),
                Showing::Model {
                    source, explosion, ..
                },
            ) => {
                explosion.take_if(|_| *source != Some(new));
                *source = Some(new);
            }
            (ViewMessage::Explode(new), Showing::Model { explosion, .. }) => *explosion = new,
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
            (ViewMessage::Centers(centers), _) if centers != choice.centers => {
                choice.centers = centers;
                choice.lines_set[2] = true;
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
                    explosion,
                },
                Showing::Model {
                    source: old_source,
                    direction: old_direction,
                    at: old_at,
                    explosion: old_explosion,
                },
            ) => {
                let source = source.filter(|_| source != old_source);
                changes.extend(source.map(ViewChange::SetSource));
                changes.extend(
                    (explosion != old_explosion).then_some(ViewChange::SetExplosion(explosion)),
                );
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
        changes
            .extend((now.centers != opened.centers).then_some(ViewChange::SetCenters(now.centers)));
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
        });
        let mut dialog = ViewDialog::new(Uuid::new_v4(), true, "Base view".into(), choice);
        dialog.dropped.list = source.is_none().then_some(List::Sources);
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
        if self.busy() {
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
        let (side, moved) = self.free_side(&read, of, gap, None);
        let choice = Choice {
            moved,
            ..Choice::new(Showing::Side { of, side, gap }).taking_after(parent)
        };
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
            let side;
            (side, choice.moved) = self.free_side(cx, of, gap, choice.scale);
            choice.showing = Showing::Side { of, side, gap };
            choice = choice.taking_after(parent);
        }
        if let Some(Dialog::View(dialog)) = &mut self.dialog {
            dialog.dropped.list = None;
            dialog.choices.set(choice);
        }
    }

    /// The side of the view `of` a new one at `scale`, `gap` away, takes, and where the views it
    /// belongs to move for it.
    ///
    /// It is the first side without a view where the new one lies inside the border, clear of the
    /// title block and the others, else the first where it does once they moved, else the first
    /// without a view.
    fn free_side(
        &self,
        cx: &ViewCx<'_>,
        of: Uuid,
        gap: Finite,
        scale: Option<Scale>,
    ) -> (Side, Option<Moved>) {
        let drawing = Self::drawing(cx.view, self.data);
        let Some((sheet, _)) = drawing.view(of) else {
            return (Side::Right, None);
        };
        let taken = |side: Side| {
            (sheet.views().iter()).any(
                |view| matches!(view.shows, Shows::Side { of: o, side: s, .. } if o == of && s == side),
            )
        };
        let free: Vec<_> = (SIDES.iter())
            .map(|(_, side)| *side)
            .filter(|side| !taken(*side))
            .map(|side| (side, self.fit_side(cx, of, side, gap, scale)))
            .collect();
        let moved = |fit: Fit| match fit {
            Fit::Moved(moved) => Some(moved),
            Fit::AsIs | Fit::Not => None,
        };
        (free.iter().find(|(_, fit)| *fit == Fit::AsIs))
            .or_else(|| free.iter().find(|(_, fit)| *fit != Fit::Not))
            .or_else(|| free.first())
            .map_or((Side::Right, None), |(side, fit)| (*side, moved(*fit)))
    }

    /// Whether a new view of the `side` of `of` finds room on the sheet, `gap` away from it.
    fn fit_side(
        &self,
        cx: &ViewCx<'_>,
        of: Uuid,
        side: Side,
        gap: Finite,
        scale: Option<Scale>,
    ) -> Fit {
        /// Each move may give the gap back what the edge of the paper took from it, so the next
        /// one goes a little further.
        const TRIES: usize = 4;
        let drawing = Self::drawing(cx.view, self.data);
        let Some((sheet, _)) = drawing.view(of) else {
            return Fit::Not;
        };
        let view = View {
            scale,
            ..View::new(Shows::Side { of, side, gap })
        };
        let new = view.id;
        let mut tried = drawing.clone();
        module::DataSection::apply(
            &mut tried,
            DrawingTransaction::AddView {
                sheet: sheet.id,
                view,
            },
        );
        let Some(root) = root_of(&tried, new) else {
            return Fit::Not;
        };
        let mut moved = None;
        for _ in 0..TRIES {
            let on_paper = |view: &View| self.estimate(cx, &tried, view);
            let areas: Vec<_> = (tried.places(sheet.id, on_paper).into_iter())
                .map(|(id, at)| {
                    let known = tried.view(id).map(|(_, view)| on_paper(view));
                    (id, Area::around(at, known.unwrap_or(UNKNOWN)))
                })
                .collect();
            let clear = |(id, area): &(Uuid, Area)| {
                over(sheet, area).is_none()
                    && !(areas.iter()).any(|(other, beside)| other != id && beside.overlaps(area))
            };
            let (along, others): (Vec<_>, Vec<_>) =
                (areas.iter().copied()).partition(|(id, _)| root_of(&tried, *id) == Some(root));
            // What was in the way before is not for the new view to clear.
            let fits = match moved {
                None => along.iter().filter(|(id, _)| *id == new).all(clear),
                Some(_) => along.iter().all(clear),
            };
            if fits {
                return moved.map_or(Fit::AsIs, Fit::Moved);
            }
            let only = |views: &[(Uuid, Area)]| -> Vec<Area> {
                views.iter().map(|(_, area)| *area).collect()
            };
            let Some(way) = way_clear(sheet, &only(&along), &only(&others)) else {
                return Fit::Not;
            };
            let Some((_, area)) = along.iter().find(|(id, _)| *id == root) else {
                return Fit::Not;
            };
            let middle = area.middle();
            let at = [0, 1].map(|axis| fine(middle[axis] + way[axis]));
            moved = Some(Moved { view: root, at });
            module::DataSection::apply(
                &mut tried,
                DrawingTransaction::EditView {
                    id: root,
                    change: ViewChange::SetPlace(at),
                },
            );
        }
        Fit::Not
    }

    /// What decides where the new side view of the open dialog lies until it is dragged.
    pub(crate) const fn side_chosen(&self) -> Option<(Side, Option<Scale>)> {
        match &self.dialog {
            Some(Dialog::View(dialog)) if dialog.new => match dialog.choices.now {
                Choice {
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
        let Choice { showing, scale, .. } = dialog.choices.now;
        let Showing::Side { of, side, gap } = showing else {
            return;
        };
        let moved = match self.fit_side(cx, of, side, gap, scale) {
            Fit::Moved(moved) => Some(moved),
            Fit::AsIs | Fit::Not => None,
        };
        if let Some(Dialog::View(dialog)) = &mut self.dialog {
            dialog.choices.now.moved = moved;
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
        let showing = match view.shows {
            Shows::Model {
                source,
                direction,
                at,
                explosion,
            } => Showing::Model {
                source: Some(source),
                direction,
                at: Some(at),
                explosion,
            },
            Shows::Side { of, side, gap } => Showing::Side { of, side, gap },
        };
        let choice = Choice {
            showing,
            moved: None,
            scale: view.scale,
            hidden: view.hidden,
            smooth: view.smooth,
            centers: view.centers,
            lines_set: [false; 3],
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
                explosion,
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
                    explosion,
                };
                (sheet, shows)
            }
            Showing::Side { of, side, gap } => {
                let Some((sheet, _)) = Self::drawing(cx.view, self.data).view(of) else {
                    return changes;
                };
                changes.extend(choice.moved.map(|moved| DrawingTransaction::EditView {
                    id: moved.view,
                    change: ViewChange::SetPlace(moved.at),
                }));
                (sheet.id, Shows::Side { of, side, gap })
            }
        };
        let view = View {
            id: dialog.id,
            shows,
            scale: choice.scale,
            hidden: choice.hidden,
            smooth: choice.smooth,
            centers: choice.centers,
        };
        changes.push(DrawingTransaction::AddView { sheet, view });
        changes
    }

    /// [`Lines::size_on_paper`](crate::lines::Lines::size_on_paper) for a view whose lines nobody asked for yet.
    fn estimate(&self, cx: &ViewCx<'_>, drawing: &Drawing, view: &View) -> [f64; 2] {
        let known = || {
            let (subject, scale) = subject(drawing, view).zip(drawing.scale_of(view.id))?;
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

    /// Where a new view of `source` lies on `sheet` until it is dragged.
    fn default_place(
        &self,
        cx: &ViewCx<'_>,
        sheet: &Sheet,
        source: DataId,
        choice: Choice,
    ) -> [Finite; 2] {
        let drawing = Self::drawing(cx.view, self.data);
        let Showing::Model {
            direction,
            explosion,
            ..
        } = choice.showing
        else {
            return start::middle(sheet);
        };
        let subject = Subject {
            source,
            seen: direction.into(),
            smooth: choice.smooth,
            explosion,
        };
        let scale = choice.scale.unwrap_or(sheet.scale);
        let size = self.lines.size_of(subject, scale).unwrap_or(UNKNOWN);
        let size_of = |view: &View| self.lines.size_on_paper(drawing, view);
        let taken: Vec<_> = (drawing.places(sheet.id, size_of).into_iter())
            .filter_map(|(id, at)| Some(Area::around(at, size_of(drawing.view(id)?.1))))
            .collect();
        let mut marks = self.marks(drawing, sheet);
        // The scale written below the view keeps clear of them too.
        if let Some(label) = scale_below(scale, sheet.scale, size) {
            for mark in &mut marks {
                mark.high[1] -= label.at[1] + size[1] / 2.0;
            }
        }
        clear_place(sheet, &taken, &marks, size).map(|at| Finite::try_from(at).unwrap_or_default())
    }

    /// What the notes and the dimensions of `sheet` take of it.
    pub(crate) fn marks(&self, drawing: &Drawing, sheet: &Sheet) -> Vec<Area> {
        let notes = (sheet.notes().iter()).flat_map(|note| {
            model_io::sheet::note(note, note.at.map(Finite::get))
                .into_iter()
                .filter_map(|line| Area::of(line.corners()))
        });
        let places = drawing.places(sheet.id, |view| self.lines.size_on_paper(drawing, view));
        let dimensions = (sheet.dimensions().iter()).filter_map(|dimension| {
            let (_, middle) = *places.iter().find(|(id, _)| *id == dimension.view)?;
            let measured = self.dimensions.last(dimension.id)?;
            let mark = measured.mark(dimension.at.map(Finite::get)).moved(middle);
            Area::of(mark.points())
        });
        notes.chain(dimensions).collect()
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
            Showing::Model { .. } => {
                let sheet = self.sheet(cx).map(|sheet| scale_name(sheet.scale));
                let follows = sheet.map_or_else(|| "Fits the sheet".into(), of_the("Sheet's"));
                (self.model_rows(cx, dialog), Some(follows))
            }
            Showing::Side { of, side, .. } => {
                let parent = drawing.view(of).map(|(_, view)| view_name(drawing, view));
                let parent = parent.unwrap_or("View");
                let follows = drawing.scale_of(of).map(scale_name);
                let field = if dialog.new {
                    self.parent_field(cx, drawing, dialog.dropped.list, of, parent)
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
        let views = Self::drawing(cx.view, self.data).sheets().iter();
        let has_sides = (views.flat_map(Sheet::views)).any(|v| v.side_of() == Some(dialog.id));
        let directions = segments("Direction", direction, DIRECTIONS, |direction| {
            (direction != Direction::Iso || !has_sides)
                .then_some(DialogMessage::View(ViewMessage::From(direction)))
        });
        let explosions = source
            .filter(|source| cx.view.module_of(*source).is_some())
            .and_then(|of| Self::explosion_field(cx, dialog.dropped.list, of, explosion));
        column![shows]
            .push(explosions)
            .push(icara::short_end(directions))
            .push(has_sides.then(|| note("Iso is off, since this view has side views.")))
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
        let mut along: Vec<Uuid> = of.into_iter().collect();
        let mut views = state.sheet.views.clone();
        views.retain(|view| {
            // A view comes before its sides.
            if view.rail.is_some_and(|rail| along.contains(&rail.of)) {
                along.push(view.id);
            }
            of.is_none() || along.contains(&view.id)
        });
        if let Some(text) = views.iter().find_map(|view| misfit_text(&preview, view)) {
            return Some(text);
        }
        let (id, over) =
            (views.iter()).find_map(|view| Some((view.id, over(sheet, &view.area())?)))?;
        let name = if of == Some(id) {
            "It"
        } else {
            name_of(&preview, id)
        };
        let does = match over {
            Over::Border => "passes the border of the sheet",
            Over::TitleBlock => "lies on the title block",
        };
        Some(format!("{name} {does}."))
    }

    /// Why each view the sheet on screen has no room for does not fit.
    pub(crate) fn misfits(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let preview = self.preview(cx);
        let state = Self::state(cx);
        (state.iter().flat_map(|state| &state.sheet.views))
            .filter_map(|view| misfit_text(&preview, view))
            .collect()
    }

    /// What is wrong with the view of `dialog`, and why Accept is off.
    fn view_notes<'a>(&self, cx: &ViewCx<'a>, dialog: &ViewDialog) -> Option<Element<'a, Message>> {
        let trouble = self.status(dialog.id);
        let preview = self.preview(cx);
        let status = trouble.map(|trouble| {
            let source = preview.seen(dialog.id).map(|(source, _)| source);
            let name = source.map(|source| workspace_kit::documents::source_name(cx.view, source));
            icara::StatusLine::error(trouble.text(&name.unwrap_or_default(), cx.view))
        });
        let gone = matches!(dialog.choices.now.showing, Showing::Model { .. })
            && Self::misses_explosion(cx.view, &preview, dialog.id);
        let gone = gone.then(|| icara::StatusLine::warning(GONE));
        // The status already says that what it showed is gone.
        let hint = (self.blocker(cx)).filter(|_| trouble != Some(Trouble::Gone));
        let covers = Self::lies_on(cx, &preview, dialog.id).map(icara::StatusLine::warning);
        let misplaced = (self.misplaced(cx, Some(dialog.id))).map(icara::StatusLine::warning);
        // Above the footer, so the inputs stay in place when a line comes or goes.
        let below = lines(hint.map(str::to_owned));
        let lines = status
            .into_iter()
            .chain(gone)
            .chain(covers)
            .chain(misplaced);
        let status: Vec<_> = lines.collect();
        (!status.is_empty() || below.is_some())
            .then(|| column![icara::status_block(status)].push(below).into())
    }
}

/// The name of the assembly `source` is modeled inside, `None` for one with its own document.
fn assembly_around(view: &project::ProjectView, source: DataId) -> Option<String> {
    let (assembly, _) = workspace_kit::documents::inline_host(view, source)?;
    Some(workspace_kit::documents::source_name(view, assembly))
}

/// The view of a model that the view `id` moves with, itself unless it is a side view.
fn root_of(drawing: &Drawing, id: Uuid) -> Option<Uuid> {
    let (sheet, mut view) = drawing.view(id)?;
    while let Some(of) = view.side_of() {
        view = sheet.views().iter().find(|view| view.id == of)?;
    }
    Some(view.id)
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
