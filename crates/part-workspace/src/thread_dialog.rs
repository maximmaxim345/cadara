//! The rows of the Thread dialog and what they change.

use crate::numbers::Number;
use crate::params::DraftMessage;
use crate::selection::{fit_thread, PickField};
use crate::step_kind::StepKind;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::thread_step::{
    ByHand, RoundWall, ThreadKind, ThreadLength, ThreadSize, ThreadStep,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::topo::name::TopoRef;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::Read;

/// A change the Thread dialog makes besides its faces and numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadEdit {
    /// Makes it a screw or a jar lid, with the numbers that fit its first face.
    Kind(ThreadKind),
    /// Sizes the thread for the metric screw, or makes it a custom one.
    Size(Option<&'static str>),
    /// Threads the whole face, or only a distance of it.
    WholeFace(bool),
    /// Starts the thread at the other end of its faces.
    Flip,
    LeftHand,
}

/// A model with a Hole step and how many of its walls have no thread there.
pub type Unthreaded = Option<(Weak<BuiltModel>, Uuid, usize)>;

/// The screw `hole` is threaded for, where `thread` was sized for another one. A thread with numbers of its
/// own and a jar lid stay as chosen.
fn other_size(thread: &ThreadStep, hole: &Hole) -> Option<ThreadSize> {
    let marked = hole.thread.as_ref()?;
    let size = ThreadSize {
        standard: marked.standard,
        designation: marked.designation.clone(),
    };
    let sized = thread.size.as_ref()?;
    (thread.kind == ThreadKind::Screw && *sized != size && size.row().is_some()).then_some(size)
}

/// At how many places `hole` drills.
fn places(hole: &Hole) -> usize {
    let points = hole.points.as_ref();
    points.map_or(hole.centers.len(), |on| on.points.len())
}

impl PartWorkspace {
    fn drafted_thread(cx: &ViewCx<'_>) -> Option<ThreadStep> {
        match &Self::draft(cx)?.item.operation {
            ModelingOperation::Thread(thread) => Some(thread.clone()),
            _ => None,
        }
    }

    pub(crate) fn edit_thread(&mut self, cx: &mut Cx<'_>, edit: ThreadEdit) {
        let Some(mut thread) = Self::drafted_thread(&cx.read()) else {
            return;
        };
        let mut by_hand = self.thread_by_hand(&cx.read());
        let mut fitted = Vec::new();
        match edit {
            ThreadEdit::Kind(kind) if kind == thread.kind => return,
            ThreadEdit::Kind(kind) => {
                self.size_list = None;
                thread.kind = kind;
                let wall = self.thread_walls(&cx.read(), &thread).into_iter().next();
                (by_hand.kind, by_hand.size) = (true, false);
                fitted.extend([Number::Diameter, Number::Pitch]);
                if !by_hand.play {
                    fitted.push(Number::Play);
                    thread.play = cx
                        .shared
                        .last_sizes
                        .of(Self::rounding(&cx.read()))
                        .play(kind);
                }
                if !by_hand.length {
                    fitted.push(Number::ThreadLength);
                }
                let wall = wall.unwrap_or(RoundWall {
                    diameter: thread.diameter,
                    length: f64::INFINITY,
                    boss: true,
                    marked: None,
                });
                thread.fit_wall(&wall, by_hand);
            }
            ThreadEdit::Size(size) => {
                self.size_list = None;
                by_hand.size = true;
                thread.pick_size(size.map(ThreadSize::metric));
            }
            ThreadEdit::WholeFace(whole) => {
                by_hand.length = true;
                let distance = matches!(thread.length, ThreadLength::Distance { .. });
                if whole {
                    thread.length = ThreadLength::WholeFace;
                } else if !distance {
                    thread.length =
                        Self::typed_length(&cx.read()).unwrap_or(ThreadLength::Distance {
                            length: thread.diameter,
                        });
                }
            }
            ThreadEdit::Flip => thread.flipped = !thread.flipped,
            ThreadEdit::LeftHand => thread.left_handed = !thread.left_handed,
        }
        let tool = Self::tool(&cx.read());
        let mut edits = tool.edits(&ModelingOperation::Thread(thread));
        edits.extend(tool.dropped_expressions(&fitted));
        self.write_draft_edits(cx, None, edits);
        self.choose_by_hand(cx, by_hand);
        self.load_numbers();
    }

    /// What the user chose for the open thread.
    pub(crate) fn thread_by_hand(&self, cx: &ViewCx<'_>) -> ByHand {
        let depth = Self::draft(cx).map_or(0, |draft| draft.history.len());
        self.dialog.thread_by_hand.at(depth)
    }

    /// Holds `by_hand` until the edit it came with is undone.
    pub(crate) fn choose_by_hand(&mut self, cx: &Cx<'_>, by_hand: ByHand) {
        let depth = Self::draft(&cx.read()).map_or(0, |draft| draft.history.len());
        self.dialog.thread_by_hand.choose(depth, by_hand);
    }

    /// The open thread with the values its expressions have now.
    fn resolved_thread(cx: &ViewCx<'_>) -> Option<ThreadStep> {
        match Self::resolved_draft(cx)? {
            ModelingOperation::Thread(thread) => Some(thread),
            _ => None,
        }
    }

    /// The Thread step after the hole `hole` that cuts its thread, but for a suppressed one.
    fn thread_of_hole(cx: &ViewCx<'_>, hole: Uuid) -> Option<Step> {
        let cuts = |step: &Step| match &step.operation {
            ModelingOperation::Thread(thread) if !step.suppressed => {
                let mut faces = thread.faces.iter();
                faces.any(|face| face.name.bored_by() == Some(hole))
            }
            _ => false,
        };
        Self::steps(cx).into_iter().find(cuts)
    }

    /// The button under Threaded that leads to the real thread of a hole, with the line about it.
    pub(crate) fn printable_rows<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
        hole: &Hole,
    ) -> Vec<iced::Element<'a, Message>> {
        let Some(id) = Self::draft(cx).map(|draft| draft.item.id) else {
            return Vec::new();
        };
        if hole.thread.is_none() {
            return Vec::new();
        }
        let thread = Self::thread_of_hole(cx, id);
        let below_bar = thread.is_none() && Self::below_bar(cx, id);
        let label = if thread.is_some() {
            "Edit printable thread"
        } else {
            "Make printable"
        };
        let line = if below_bar {
            Some("The tree is rolled back to before this hole. Roll to end first.".to_string())
        } else {
            thread.and_then(|thread| self.outdated_line(cx, hole, &thread))
        };
        let ready = !below_bar
            && self.accept_blocker(operation).is_none()
            && !self.has_invalid_number(cx, operation);
        let press = ready.then_some(Message::Draft(DraftMessage::MakePrintable));
        let line = line.map(|line| {
            iced::widget::text(line)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
                .into()
        });
        std::iter::once(icara::pill_button(label, press).into())
            .chain(line)
            .collect()
    }

    /// Whether a new step would go before `step`, which the rolled back tree leaves out.
    fn below_bar(cx: &ViewCx<'_>, step: Uuid) -> bool {
        let Some(next) = Self::new_step_position(cx) else {
            return false;
        };
        let steps = Self::steps(cx);
        let mut left_out = steps.iter().skip_while(|other| other.id != next);
        left_out.any(|other| other.id == step)
    }

    /// The line for a hole `thread` no longer matches in its size or its walls.
    fn outdated_line(&self, cx: &ViewCx<'_>, hole: &Hole, thread: &Step) -> Option<String> {
        let ModelingOperation::Thread(cut) = &thread.operation else {
            return None;
        };
        let size = other_size(cut, hole).and(cut.size.as_ref());
        let size = size.map(|size| format!("is still {}", size.designation));
        let draft = &Self::draft(cx)?.item;
        let saved = Self::steps(cx).into_iter().find(|step| step.id == draft.id);
        let added = saved.map_or(0, |saved| match &saved.operation {
            ModelingOperation::Hole(saved) => places(hole).saturating_sub(places(saved)),
            _ => 0,
        });
        let missing = match added + self.unthreaded_walls(cx, draft.id) {
            0 => None,
            1 => Some("leaves out a hole".to_string()),
            more => Some(format!("leaves out {more} holes")),
        };
        let differs: Vec<String> = size.into_iter().chain(missing).collect();
        let differs = (!differs.is_empty()).then(|| differs.join(" and "))?;
        Some(format!("The printable thread {differs}. Edit it to match."))
    }

    /// How many walls of the hole `hole` have no thread in the model built to its end.
    fn unthreaded_walls(&self, cx: &ViewCx<'_>, hole: Uuid) -> usize {
        let Some(model) = self.cache.built_ready(cx.view, cx.data) else {
            return 0;
        };
        let mut counted = self.unthreaded.borrow_mut();
        if let Some((of, step, walls)) = &*counted {
            if *step == hole && std::ptr::eq(of.as_ptr(), Arc::as_ptr(&model)) {
                return *walls;
            }
        }
        let walls = model.unthreaded_walls(hole);
        *counted = Some((Arc::downgrade(&model), hole, walls));
        walls
    }

    /// Accepts the open threaded hole and opens the Thread step that cuts its thread. The step takes the
    /// walls and the size of the hole once the model holds them.
    pub(crate) fn make_printable(&mut self, cx: &mut Cx<'_>) {
        let hole = match Self::draft(&cx.read()).map(|draft| &draft.item) {
            Some(step) if matches!(&step.operation, ModelingOperation::Hole(h) if h.thread.is_some()) => {
                step.id
            }
            _ => return,
        };
        let thread = Self::thread_of_hole(&cx.read(), hole);
        if thread.is_none() && Self::below_bar(&cx.read(), hole) {
            return;
        }
        self.accept_draft(cx);
        if Self::draft(&cx.read()).is_some() {
            return;
        }
        if let Some(thread) = thread {
            self.open_edit_draft(cx, thread);
        } else {
            self.body_selected = None;
            self.rows = crate::row_selection::RowSelection::default();
            self.add_step(cx, StepKind::Thread, None);
        }
        self.printable = Self::draft(&cx.read()).map(|draft| (draft.item.id, hole));
    }

    /// Gives the Thread step [`Self::make_printable`] opened the walls and the size of its hole, unless it
    /// was changed before they were built.
    pub(crate) fn fill_printable(&mut self, cx: &mut Cx<'_>) {
        let Some((step, hole)) = self.printable else {
            return;
        };
        let edits = Self::steps(&cx.read()).iter().any(|other| other.id == step);
        let changed = Self::draft(&cx.read())
            .filter(|draft| draft.item.id == step)
            .map(|draft| !draft.history.is_empty());
        let thread = Self::drafted_thread(&cx.read()).filter(|thread| match changed {
            Some(changed) if edits => !changed,
            Some(_) => thread.faces.is_empty(),
            None => false,
        });
        match thread {
            Some(thread) if edits => self.match_printable(cx, hole, thread),
            Some(thread) => self.fill_new_printable(cx, hole, thread),
            None => self.printable = None,
        }
    }

    /// Fills the new Thread step from the hole `hole`.
    fn fill_new_printable(&mut self, cx: &mut Cx<'_>, hole: Uuid, mut thread: ThreadStep) {
        // A thread without a face has no preview, so the view shows the model it starts from.
        let shown = self.shown_ready(&cx.read());
        let landed = match Self::placed(&cx.read()) {
            Some(placed) => self.cache.placed_landed(cx.view, cx.data, placed),
            None => self.cache.shown_landed(cx.view, cx.data),
        };
        let Some(shown) = shown.filter(|_| landed) else {
            return;
        };
        let model = shown.model();
        self.printable = None;
        thread.faces = model.marked_walls(hole);
        if thread.faces.is_empty() {
            let line = "The hole left no wall to thread. Pick a round face.";
            cx.request(workspace::Request::Notice(line.into()));
            return;
        }
        let by_hand = self.thread_by_hand(&cx.read());
        let last = cx.shared.last_sizes.of(Self::rounding(&cx.read()));
        fit_thread(model, &mut thread, by_hand, last);
        self.write_printable(cx, thread);
    }

    /// Brings the Thread step opened to edit in line with the hole `hole` changed after it.
    fn match_printable(&mut self, cx: &mut Cx<'_>, hole: Uuid, mut thread: ThreadStep) {
        let placed = Self::placed(&cx.read());
        let before = self
            .cache
            .before_draft_placed_ready(cx.view, cx.data, placed);
        let Some(model) = before else { return };
        self.printable = None;
        let before = thread.clone();
        let walls = model.marked_walls(hole);
        let (own, mut faces): (Vec<TopoRef>, Vec<TopoRef>) =
            (thread.faces.iter().cloned()).partition(|face| face.name.bored_by() == Some(hole));
        let known = |wall: &TopoRef| own.iter().any(|face| face.name == wall.name);
        let same = own.len() == walls.len() && walls.iter().all(known);
        if !walls.is_empty() && !same {
            faces.extend(walls);
            thread.faces = faces;
        }
        if let Some(ModelingOperation::Hole(hole)) =
            Self::step(&cx.read(), hole).map(|step| step.operation)
        {
            if let Some(size) = other_size(&thread, &hole) {
                thread.pick_size(Some(size));
            }
        }
        if thread != before {
            self.write_printable(cx, thread);
        }
    }

    /// Writes the filled in `thread` as one edit of the draft.
    fn write_printable(&mut self, cx: &mut Cx<'_>, thread: ThreadStep) {
        self.edit_draft(cx, |op| *op = ModelingOperation::Thread(thread));
        self.load_numbers();
        self.activate_field(cx, PickField::Faces);
    }

    /// The walls the faces of `thread` name, as they are without it. Empty while that model isn't built yet.
    fn thread_walls(&self, cx: &ViewCx<'_>, thread: &ThreadStep) -> Vec<RoundWall> {
        let model = self
            .cache
            .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx));
        let wall = |face| model.as_ref()?.round_wall(face);
        thread.faces.iter().filter_map(wall).collect()
    }

    /// The line under Size for a hole that looks like another size than it takes.
    pub(crate) fn wide_hole_hint(&self, cx: &ViewCx<'_>) -> Option<String> {
        let thread = Self::resolved_thread(cx)?;
        thread.wide_hole_hint(self.thread_walls(cx, &thread).first()?, Self::units(cx))
    }

    /// The last line of the dialog, none while its faces need different other halves.
    fn other_half_line(&self, cx: &ViewCx<'_>) -> Option<String> {
        let thread = Self::resolved_thread(cx)?;
        let mut lines = self
            .thread_walls(cx, &thread)
            .into_iter()
            .map(|wall| thread.other_half(&wall, Self::units(cx)));
        let line = lines.next()?;
        lines.all(|other| other == line).then_some(line)
    }

    /// The newest distance the open draft had, so switching to the whole face and back keeps it.
    fn typed_length(cx: &ViewCx<'_>) -> Option<ThreadLength> {
        let mut states = Self::draft(cx)?.history.iter().rev();
        states.find_map(|state| match &state.snapshot.operation {
            ModelingOperation::Thread(thread) => {
                Some(thread.length).filter(|length| *length != ThreadLength::WholeFace)
            }
            _ => None,
        })
    }

    /// The rows under the faces of the Thread dialog, a number its size or length sets greyed in its place.
    pub(crate) fn thread_rows<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        thread: &ThreadStep,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        let send = |edit| Message::Draft(DraftMessage::Thread(edit));
        let whole = thread.length == ThreadLength::WholeFace;
        let number = |number: Number, value: f64| -> iced::Element<'a, Message> {
            if thread.size.is_none() {
                return self.step_number_field(cx, operation, number);
            }
            icara::value_field::<Message>(
                number.label(),
                format!("= {}", Self::value_text(cx, number.unit(), value)),
                Self::units(cx).suffix(number.unit()),
            )
            .into()
        };
        let extent = |label, on| {
            icara::segment_button(label, whole == on, Some(send(ThreadEdit::WholeFace(on))))
        };
        let length = if whole {
            icara::value_field::<Message>(Number::ThreadLength.label(), "Whole face", "").into()
        } else {
            self.step_number_field(cx, operation, Number::ThreadLength)
        };
        let kind = |label, kind| {
            icara::segment_button(
                label,
                thread.kind == kind,
                Some(send(ThreadEdit::Kind(kind))),
            )
        };
        let small = |line: String| {
            text(line)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
        };
        let screw = thread.kind == ThreadKind::Screw;
        let size = screw.then(|| {
            column![
                self.size_list_field(cx, operation),
                number(Number::Diameter, thread.diameter),
            ]
            .spacing(4)
        });
        let play = if screw {
            "Give both halves the same play. With a bought screw or nut enter double."
        } else {
            "Give both halves the same play."
        };
        column![caption(
            "Type",
            row![
                kind("Screw", ThreadKind::Screw),
                kind("Jar lid", ThreadKind::JarLid)
            ],
        ),]
        .push(size)
        .extend([
            number(Number::Pitch, thread.pitch),
            caption(
                "Extent",
                row![
                    row![extent("Whole face", true), extent("Distance", false)],
                    icara::segment_button("Flip", thread.flipped, Some(send(ThreadEdit::Flip))),
                ]
                .spacing(8),
            ),
            length,
            self.step_number_field(cx, operation, Number::Play),
            small(play.into()).into(),
            icara::checkbox("Left hand", thread.left_handed, move |_| {
                send(ThreadEdit::LeftHand)
            }),
        ])
        .push(self.other_half_line(cx).map(small))
        .spacing(4)
        .into()
    }
}
