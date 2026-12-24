//! The rows of the Thread dialog and what they change.

use crate::numbers::Number;
use crate::params::DraftMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::thread_step::{
    ByHand, RoundWall, ThreadKind, ThreadLength, ThreadSize, ThreadStep,
};
use modeling_module::operation::ModelingOperation;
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
                    thread.play = cx.shared.last_sizes.play(kind);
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
            "Kind",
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
