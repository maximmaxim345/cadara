//! Add missing dimensions: what a sketch still lacks to be fully defined, added in one step.

use crate::numbers::Input;
use crate::sketch::SketchMessage;
use crate::{Cx, Message, PartWorkspace};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::sketch_define::{define_rest, DefineError, DefinedRest};
use std::collections::HashSet;
use uuid::Uuid;
use workspace::Read;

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

    /// Adds what defines the rest of the edited sketch where it lies, and says what that was.
    pub(crate) fn add_missing(&mut self, cx: &mut Cx<'_>) {
        let Some((step_id, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let bound: HashSet<Uuid> = Self::step(&cx.read(), step_id)
            .into_iter()
            .flat_map(|step| step.expressions)
            .filter_map(|(input, _)| match input {
                Input::Dimension(id) => Some(id),
                _ => None,
            })
            .collect();
        match define_rest(&sketch, &bound) {
            Ok(rest) => {
                self.notify(added(&rest));
                Self::edit_sketch(cx, step_id, rest.changes);
            }
            Err(DefineError::OverDefined(repeated)) => {
                let names: Vec<String> = repeated
                    .iter()
                    .map(|id| Self::conflict_name(&cx.read(), step_id, &sketch, *id))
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
}

/// "Added 4 constraints and 7 dimensions. Nothing moved."
fn added(rest: &DefinedRest) -> String {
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
    let then = match rest.left {
        0 => "Nothing moved.".to_string(),
        1 => "1 direction can still move. Add that dimension by hand.".to_string(),
        n => format!("{n} directions can still move. Add those dimensions by hand."),
    };
    format!("Added {}. {then}", parts.join(" and "))
}
