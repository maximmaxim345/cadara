//! Brings the rows a press unfolded into view.

use crate::dialog::{DIALOG_INPUTS, SHEET_INPUTS};
use crate::focus::Mark;
use iced::advanced::widget::operation::{self, Operation, Outcome};
use iced::widget::Id;
use iced::{Rectangle, Vector};
use std::any::Any;

/// Scrolls the inputs of the open dialog or sheet until the rows under its open
/// [`crate::fold_line`] `name`, the last ones, show, at most until the line is at the top.
pub fn show_unfolded<Message: Send + 'static>(name: &'static str) -> iced::Task<Message> {
    iced::advanced::widget::operate(Unfolded {
        name,
        inputs: None,
        line: None,
    })
    .discard()
}

struct Unfolded {
    name: &'static str,
    inputs: Option<(Id, Rectangle)>,
    line: Option<Rectangle>,
}

impl Operation for Unfolded {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        // Only one of them shows.
        let inputs = [DIALOG_INPUTS, Id::new(SHEET_INPUTS)];
        if let Some(id) = id.filter(|id| inputs.contains(id)) {
            self.inputs = Some((id.clone(), bounds));
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        let mark = state.downcast_ref::<Mark>();
        if mark.is_some_and(|mark| mark.name == self.name) {
            self.line = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<()> {
        let (Some((id, inputs)), Some(line)) = (&self.inputs, self.line) else {
            return Outcome::None;
        };
        // The scrollable stops at its end, so rows that fit leave the line where they end.
        let offset = operation::scrollable::AbsoluteOffset {
            x: None,
            y: Some((line.y - inputs.y).max(0.0)),
        };
        Outcome::Chain(Box::new(operation::scrollable::scroll_to(
            id.clone(),
            offset,
        )))
    }
}
