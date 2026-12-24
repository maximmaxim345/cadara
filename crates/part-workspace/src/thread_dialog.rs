//! The rows of the Thread dialog and what they change.

use crate::numbers::Number;
use crate::params::DraftMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::thread_step::{ThreadLength, ThreadSize, ThreadStep};
use modeling_module::operation::ModelingOperation;
use workspace::Read;

/// A change the Thread dialog makes besides its faces and numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadEdit {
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
        match edit {
            ThreadEdit::Size(size) => {
                self.size_list = None;
                self.dialog.thread_by_hand.size = true;
                thread.pick_size(size.map(ThreadSize::metric));
            }
            ThreadEdit::WholeFace(whole) => {
                self.dialog.thread_by_hand.length = true;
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
        self.edit_draft(cx, |op| *op = ModelingOperation::Thread(thread));
        self.load_numbers();
    }

    /// The line under Size for a hole that looks like another size than it takes.
    pub(crate) fn wide_hole_hint(&self, cx: &ViewCx<'_>, thread: &ThreadStep) -> Option<String> {
        // The thread in the view has cut up the wall.
        let model = self
            .cache
            .before_draft_placed_ready(cx.view, cx.data, Self::placed(cx))?;
        thread.wide_hole_hint(&model.round_wall(thread.faces.first()?)?, Self::units(cx))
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
        column![
            self.size_list_field(cx, operation),
            number(Number::Diameter, thread.diameter),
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
            text("Give both halves the same play. With a bought screw or nut enter double.")
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK),
            icara::checkbox("Left hand", thread.left_handed, move |_| send(
                ThreadEdit::LeftHand
            )),
        ]
        .spacing(4)
        .into()
    }
}
