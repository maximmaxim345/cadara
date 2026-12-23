//! Add missing dimensions: what a sketch still lacks to be fully defined, added in one step.

use crate::numbers::Input;
use crate::sketch::SketchMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::sketch_define::{define_rest, DefineError, DefinedRest};
use std::collections::HashSet;
use uuid::Uuid;
use workspace::Read;

/// The most dimensions added without asking, about what a drawing can show and stay readable.
const MOST_UNASKED: usize = 50;

pub const LABEL: &str = "Add missing dimensions";
const TIP: &str = "Adds the constraints and dimensions the sketch still lacks, with the sizes it has now. Nothing moves.";

impl PartWorkspace {
    /// The dialog's button, greyed while nothing is missing.
    pub(crate) fn add_missing_button(&self, sketch: &Sketch) -> iced::Element<'static, Message> {
        let press = self
            .under_defined(sketch)
            .then_some(Message::Sketch(SketchMessage::AddMissing));
        icara::tooltip(icara::pill_button(LABEL, press), TIP)
    }

    /// The edited sketch, its step and its dimensions that hold an expression.
    fn missing_inputs(cx: &ViewCx<'_>) -> Option<Inputs> {
        let (step, sketch) = Self::active_sketch(cx)?;
        let bound = Self::step(cx, step)
            .into_iter()
            .flat_map(|step| step.expressions)
            .filter_map(|(input, _)| match input {
                Input::Dimension(id) => Some(id),
                _ => None,
            })
            .collect();
        Some(Inputs {
            step,
            sketch,
            bound,
        })
    }

    /// Adds what defines the rest of the edited sketch where it lies and says what that was, asking first when it is too much to read.
    pub(crate) fn add_missing(&mut self, cx: &mut Cx<'_>) {
        let Some(inputs) = Self::missing_inputs(&cx.read()) else {
            return;
        };
        let Inputs {
            step: step_id,
            sketch,
            bound,
        } = &inputs;
        match define_rest(sketch, bound) {
            Ok(rest) if rest.dimensions > MOST_UNASKED => {
                self.missing_question = Some(MissingQuestion {
                    add: format!("Add {} dimensions", rest.dimensions),
                    inputs,
                    rest,
                });
                cx.request(workspace::Request::HideDialogPopover);
                cx.request(workspace::Request::ShowView);
            }
            Ok(rest) => self.add_rest(cx, *step_id, rest),
            Err(DefineError::OverDefined(repeated)) => {
                let names: Vec<String> = repeated
                    .iter()
                    .map(|id| Self::conflict_name(&cx.read(), *step_id, sketch, *id))
                    .collect();
                let first = "Some constraints repeat each other. Remove one first";
                let text = if names.is_empty() {
                    format!("{first}.")
                } else {
                    format!("{first}: {}", names.join(", "))
                };
                self.notify_conflicts(text, repeated);
            }
            Err(DefineError::FullyDefined) => {
                self.notify("Nothing is missing, the sketch is fully defined.".into());
            }
            Err(DefineError::WouldMove) => self.notify(
                "The missing dimensions would move the sketch, so none were added. Add them by hand."
                    .into(),
            ),
        }
    }

    fn add_rest(&mut self, cx: &mut Cx<'_>, step_id: Uuid, rest: DefinedRest) {
        self.notify(added(&rest));
        Self::edit_sketch(cx, step_id, rest.changes);
    }

    /// Adds what the open question named, or starts over when the sketch changed meanwhile.
    pub(crate) fn confirm_missing(&mut self, cx: &mut Cx<'_>) {
        let Some(MissingQuestion { inputs, rest, .. }) = self.missing_question.take() else {
            return;
        };
        if Self::missing_inputs(&cx.read()).as_ref() == Some(&inputs) {
            self.add_rest(cx, inputs.step, rest);
        } else {
            self.add_missing(cx);
        }
    }

    /// Drops the question once its sketch is no longer edited.
    pub(crate) fn catch_up_missing(&mut self, cx: &ViewCx<'_>) {
        let edited = Self::session(cx).active_sketch;
        self.missing_question
            .take_if(|question| Some(question.inputs.step) != edited);
    }

    /// While the question shows, it takes every message that could change something but its answers and Esc, Enter adding the dimensions.
    pub(crate) fn missing_question_takes(&mut self, cx: &mut Cx<'_>, message: &Message) -> bool {
        if self.missing_question.is_none() {
            return false;
        }
        match message {
            Message::Confirm => self.confirm_missing(cx),
            Message::Poll
            | Message::Escape
            | Message::DialogResized(_)
            | Message::HoverNamed(_)
            | Message::Blur
            | Message::PointerPressed
            | Message::Sketch(SketchMessage::ConfirmMissing | SketchMessage::CancelMissing) => {
                return false;
            }
            _ => {}
        }
        true
    }

    /// The question before adding more dimensions than can be read.
    pub(crate) fn many_dialog(&self) -> Option<iced::Element<'_, Message>> {
        let MissingQuestion { rest, add, .. } = self.missing_question.as_ref()?;
        let body = iced::widget::text(format!(
            "This adds {}. That many values cover the drawing and can hardly be read.",
            parts(rest)
        ))
        .size(icara::theme::TEXT_BODY);
        let footer = icara::dialog_footer(
            (
                "Cancel",
                Some(Message::Sketch(SketchMessage::CancelMissing)),
            ),
            (add, Some(Message::Sketch(SketchMessage::ConfirmMissing))),
        );
        Some(iced::widget::opaque(
            iced::widget::container(
                icara::footed_panel(LABEL, body, footer)
                    .style(icara::theme::panel_style)
                    .width(420),
            )
            .center(iced::Length::Fill),
        ))
    }
}

/// What the missing constraints and dimensions of a sketch are worked out from.
#[derive(PartialEq)]
struct Inputs {
    step: Uuid,
    sketch: Sketch,
    bound: HashSet<Uuid>,
}

/// The open question whether to add `rest`.
pub struct MissingQuestion {
    inputs: Inputs,
    rest: DefinedRest,
    /// The label of the button that adds them.
    add: String,
}

/// "4 constraints and 7 dimensions"
fn parts(rest: &DefinedRest) -> String {
    let count = |n: usize, one: &str| {
        (n > 0).then(|| format!("{n} {one}{}", if n == 1 { "" } else { "s" }))
    };
    let parts: Vec<String> = [
        count(rest.constraints, "constraint"),
        count(rest.dimensions, "dimension"),
    ]
    .into_iter()
    .flatten()
    .collect();
    parts.join(" and ")
}

/// "Added 4 constraints and 7 dimensions. Nothing moved."
fn added(rest: &DefinedRest) -> String {
    let then = match rest.left {
        0 => "Nothing moved.".to_string(),
        1 => "1 direction can still move. Add that dimension by hand.".to_string(),
        n => format!("{n} directions can still move. Add those dimensions by hand."),
    };
    format!("Added {}. {then}", parts(rest))
}
