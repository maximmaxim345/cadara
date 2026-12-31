//! The dialog of a section: the line it cuts a view along, drawn with two clicks on the sheet, the
//! way it looks and which parts of an assembly it leaves whole.

use crate::boundary::DialogMessage;
use crate::dialog::{drop_list, Dialog, List};
use crate::lines::{Subject, Trouble};
use crate::panels::{name_of, note};
use crate::place::{fine, snapped};
use crate::sheet_view::{Place, PlacedView, SheetState};
use crate::view_dialog::{Choice, Showing, ViewDialog, ViewMessage};
use crate::{says, Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::tool::{middle, DrawingTool, Refusal, Writes};
use drawing_module::{Area, Cut, Drawing, Finite, Shows, View};
use iced::widget::{column, container, row, text};
use iced::Element;
use model_io::sheet::circles;
use uuid::Uuid;
use workspace::Read;

/// How far from a view, in millimeters of paper, a line drawn on it can start.
const BESIDE: f64 = 20.0;
/// How near, in pixels of the mouse and of a finger, a place snaps to a middle.
const REACH: [f64; 2] = [10.0, 20.0];
/// The shortest line in millimeters of paper, so a double click draws none.
const SHORTEST: f64 = 1.0;
/// Pixels from the middle of the cross at an end of the line to its tips.
const CROSS: f64 = 6.0;

/// A line being drawn.
#[derive(Debug, Clone, Default)]
pub struct Aim {
    /// Where it starts on which view, in millimeters of the model.
    pub first: Option<(Uuid, [Finite; 2])>,
}

/// A view a line is drawn on.
struct Target {
    id: Uuid,
    /// Where its middle lies on the sheet.
    at: Place,
    /// What of the model lies there.
    middle: Place,
    /// Millimeters of paper for one of the model.
    factor: f64,
}

impl Target {
    fn on_model(&self, at: Place) -> Place {
        [0, 1].map(|axis| (at[axis] - self.at[axis]) / self.factor + self.middle[axis])
    }

    /// Where `place` of the model lies on paper, from the middle of the view.
    fn on_paper(&self, place: [Finite; 2]) -> Place {
        [0, 1].map(|axis| (place[axis].get() - self.middle[axis]) * self.factor)
    }
}

/// Millimeters from `at` to the box of `view`, 0 inside.
fn beside(view: &PlacedView, at: Place) -> f64 {
    let area = Area::around(view.at, view.size);
    let off = |axis: usize| {
        (area.low[axis] - at[axis])
            .max(at[axis] - area.high[axis])
            .max(0.0)
    };
    off(0).hypot(off(1))
}

impl DrawingWorkspace {
    /// Why no section can be added.
    pub(crate) fn no_section(&self, cx: &ViewCx<'_>) -> Option<Refusal> {
        (self.tool(cx)).side_parent(self.sheet(cx), None).err()
    }

    /// Opens the dialog for a new section, which waits for its line.
    pub(crate) fn add_section(&mut self, cx: &mut Cx<'_>) {
        if self.busy() || self.no_section(&cx.read()).is_some() {
            return;
        }
        let choice = Choice::new(Showing::Section {
            letter: String::new(),
            cut: None,
            at: None,
        });
        let title = says::drawing_section().to_owned();
        self.open_dialog(cx, ViewDialog::new(Uuid::new_v4(), true, title, choice));
    }

    /// Whether a click on the sheet is an end of a line.
    pub(crate) const fn draws_cut(&self) -> bool {
        matches!(&self.dialog, Some(Dialog::View(dialog)) if dialog.aim.is_some())
    }

    /// The view `id` of `drawing` as `state` places it, `None` until its lines are there.
    fn target(&self, state: &SheetState, drawing: &Drawing, id: Uuid) -> Option<Target> {
        let subject = Subject::of(drawing, drawing.view(id)?.1)?;
        Some(Target {
            id,
            at: state.sheet.views.iter().find(|view| view.id == id)?.at,
            middle: self.lines.middle_of(&subject)?,
            factor: drawing.scale_of(id)?.factor(),
        })
    }

    /// The view a click `at` a place of the sheet draws a line on, and the place of the model it
    /// gives, near the middle of a circle or of the view that one.
    fn aimed(&self, cx: &ViewCx<'_>, at: Place) -> Option<(Target, [Finite; 2])> {
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return None;
        };
        let first = dialog.aim.as_ref()?.first;
        let state = Self::state(cx)?;
        let drawing = self.preview(cx);
        let tool = DrawingTool::new(&drawing);
        // A saved section stays one of its view.
        let only = match &dialog.choices.now.showing {
            Showing::Section {
                cut: Some((of, _)), ..
            } if !dialog.new => Some(*of),
            _ => first.map(|(view, _)| view),
        };
        let can = |view: &&PlacedView| {
            only.map_or_else(
                || tool.takes_sides(view.id) && beside(view, at) <= BESIDE,
                |only| view.id == only,
            )
        };
        // The topmost of those as near.
        let views = state.sheet.views.iter().rev().filter(can);
        let view = views.min_by(|a, b| beside(a, at).total_cmp(&beside(b, at)))?;
        let target = self.target(&state, &drawing, view.id)?;
        let (_, view) = drawing.view(view.id)?;
        let (lines, _) = self.lines.settled(&Subject::of(&drawing, view)?).ok()?;
        let mut marks: Vec<Place> = circles(&lines?, view.hidden)
            .into_iter()
            .map(|(middle, _)| middle)
            .collect();
        marks.push(target.middle);
        let [mouse, finger] = REACH;
        let reach = match icara::pointer::last_kind() {
            icara::pointer::Kind::Mouse => mouse,
            icara::pointer::Kind::Touch => finger,
        } / state.looking().zoom;
        let free = target.on_model(at).map(|along| fine(along).get());
        let first = first.map(|(_, first)| first.map(Finite::get));
        let place = snapped(free, &marks, first, reach / target.factor);
        let [x, y] = place.map(|along| Finite::try_from(along).ok());
        Some((target, [x?, y?]))
    }

    /// Takes a click `at` a place of the sheet as the start of the line, or as its end.
    pub(crate) fn draw_cut(&mut self, cx: &ViewCx<'_>, at: Place) {
        let Some((target, place)) = self.aimed(cx, at) else {
            return;
        };
        let Some(Dialog::View(dialog)) = &mut self.dialog else {
            return;
        };
        let Some(aim) = &mut dialog.aim else {
            return;
        };
        let Some((_, first)) = aim.first else {
            aim.first = Some((target.id, place));
            return;
        };
        if Cut::along([first, place]).length() * target.factor >= SHORTEST {
            self.set_cut(cx, target.id, [first, place]);
        }
    }

    /// Cuts the view `of` along `line` in the open dialog. A new section takes the lines that view
    /// shows, a saved one stays one of the view it cuts.
    pub(crate) fn set_cut(&mut self, cx: &ViewCx<'_>, of: Uuid, line: [[Finite; 2]; 2]) {
        let tool = self.tool(cx);
        let Some(Dialog::View(dialog)) = &mut self.dialog else {
            return;
        };
        let mut choice = dialog.choices.now.clone();
        let Showing::Section { cut, .. } = &mut choice.showing else {
            return;
        };
        let old = cut.take().filter(|(view, _)| *view == of);
        if !dialog.new && old.is_none() {
            return;
        }
        let new = match old {
            Some((_, old)) => Cut { line, ..old },
            None => Cut::along(line),
        };
        let Ok(view) = tool.section_view(dialog.id, of, new.clone()) else {
            return;
        };
        *cut = Some((of, new));
        if dialog.new {
            choice = choice.taking_after(&view);
        }
        dialog.aim = None;
        dialog.choices.set(choice);
    }

    /// What the sheet shows of the line being drawn, from the middle of its view.
    pub(crate) fn marked_cut(&self, cx: &ViewCx<'_>) -> Option<(Uuid, Vec<Vec<Place>>)> {
        let Some(Dialog::View(dialog)) = &self.dialog else {
            return None;
        };
        let state = Self::state(cx)?;
        let first = dialog.aim.as_ref()?.first;
        let next = state.cursor.and_then(|at| self.aimed(cx, at));
        let on = match (&next, first) {
            (Some((target, _)), _) => target,
            (None, Some((view, _))) => &self.target(&state, &self.preview(cx), view)?,
            (None, None) => return None,
        };
        let ends: Vec<Place> = (first.map(|(_, place)| place).into_iter())
            .chain(next.as_ref().map(|(_, place)| *place))
            .map(|place| on.on_paper(place))
            .collect();
        let tip = CROSS / state.looking().zoom;
        let cross = |[x, y]: Place| {
            [
                vec![[x - tip, y], [x + tip, y]],
                vec![[x, y - tip], [x, y + tip]],
            ]
        };
        let mut lines: Vec<_> = ends.iter().copied().flat_map(cross).collect();
        if ends.len() == 2 {
            lines.push(ends);
        }
        Some((on.id, lines))
    }

    /// What Accept of the `dialog` of a new section writes with `tool`, nothing without a line.
    pub(crate) fn new_section(
        &self,
        cx: &ViewCx<'_>,
        tool: DrawingTool<'_>,
        dialog: &ViewDialog,
    ) -> Result<Writes, Refusal> {
        let choice = &dialog.choices.now;
        let Showing::Section {
            cut: Some((of, cut)),
            at,
            ..
        } = &choice.showing
        else {
            return Ok(Writes::new());
        };
        let drawing = tool.drawing();
        let (sheet, _) = drawing.view(*of).ok_or(Refusal::Gone)?;
        let mut view = View {
            scale: choice.scale,
            hidden: choice.hidden,
            smooth: choice.smooth,
            centers: choice.centers,
            axes: choice.axes,
            ..tool.section_view(dialog.id, *of, cut.clone())?
        };
        let place = at.unwrap_or_else(|| {
            let size_of = |drawing: &Drawing, view: &View| self.estimate(cx, drawing, view);
            let marks = self.marks(drawing, sheet, &tool.areas(sheet.id, &size_of));
            let free = tool.section_place(&view, &size_of, &marks);
            free.unwrap_or_else(|| middle(sheet))
        });
        if let Shows::Section { at, .. } = &mut view.shows {
            *at = place;
        }
        tool.add_view(sheet.id, view, None)
    }

    /// What to click for the line being drawn, `None` while none is.
    fn next_end(dialog: &ViewDialog) -> Option<&'static str> {
        let aim = dialog.aim.as_ref()?;
        Some(if aim.first.is_some() {
            says::drawing_section_end()
        } else {
            says::drawing_section_start()
        })
    }

    /// Why Accept of the `dialog` of a section is off.
    pub(crate) fn section_blocker(&self, dialog: &ViewDialog) -> Option<&'static str> {
        let misses = || self.status(dialog.id) == Some(Trouble::NotCut);
        Self::next_end(dialog).or_else(|| misses().then(|| Refusal::CutsNothing.text()))
    }

    /// The dialog of a new section before its line is drawn.
    pub(crate) fn line_hint<'a>(dialog: &ViewDialog) -> Element<'a, Message> {
        text(Self::next_end(dialog).unwrap_or_default())
            .size(icara::theme::TEXT_BODY)
            .into()
    }

    /// The rows only a section has, one of the view `of` along `cut`.
    pub(crate) fn section_rows<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ViewDialog,
        of: Uuid,
        cut: &Cut,
    ) -> Element<'a, Message> {
        let parent = name_of(Self::drawing(cx.view, self.data), of);
        let send = |message| Message::Dialog(DialogMessage::View(message));
        let still = |message| dialog.aim.is_none().then(|| send(message));
        let buttons = row![
            icara::pill_button(says::drawing_section_flip(), still(ViewMessage::Flip)),
            icara::pill_button(says::drawing_section_draw(), still(ViewMessage::Draw)),
        ]
        .spacing(8);
        column![
            text(says::drawing_section_of(&parent)).size(icara::theme::TEXT_BODY),
            buttons.wrap(),
        ]
        .push(self.cut_parts(cx, dialog, of, cut))
        .spacing(8)
        .into()
    }

    /// The row that says which parts of an assembly `cut` cuts, `None` for a part.
    fn cut_parts<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &ViewDialog,
        of: Uuid,
        cut: &Cut,
    ) -> Option<Element<'a, Message>> {
        let drawing = Self::drawing(cx.view, self.data);
        let (source, _) = drawing.seen(of)?;
        let mut parts = self.parts_of(cx, source);
        parts.retain(|(id, _)| !drawing.left_out(of).contains(id));
        if parts.is_empty() {
            return None;
        }
        let send = |message| Message::Dialog(DialogMessage::View(message));
        let is_whole = |(id, _): &&(Uuid, String)| cut.whole.contains(id);
        let label = match parts.iter().filter(is_whole).count() {
            0 => says::drawing_parts_all().to_owned(),
            count => says::drawing_cut_parts_whole(count),
        };
        let any = parts.iter().any(|part| is_whole(&part));
        let foot = column![
            container(note(says::drawing_cut_parts_hint())).padding([2, 6]),
            icara::pill_button(
                says::drawing_cut_all_parts(),
                any.then(|| send(ViewMessage::AllParts))
            ),
        ]
        .spacing(4);
        let rows = || {
            let row = |(id, name): (Uuid, String)| {
                let toggle = move |_| send(ViewMessage::Part(id));
                container(icara::checkbox(name, !cut.whole.contains(&id), toggle))
                    .padding([3, 6])
                    .into()
            };
            parts.into_iter().map(row).collect()
        };
        let field = icara::selection_field(says::drawing_cut_parts(), Some(label), "");
        let open = dialog.dropped.list;
        Some(drop_list(field, List::Parts, open, rows, Some(foot.into())))
    }
}
