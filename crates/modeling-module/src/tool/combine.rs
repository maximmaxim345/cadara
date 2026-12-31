//! The inputs of the Combine dialog: the body it keeps and the other ones.

use super::inputs::words;
use crate::body::BodyId;
use crate::built_model::BuiltModel;
use crate::operation::combine::Combine;

/// An input of a Combine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombineInput {
    Target,
    Tools,
}

impl CombineInput {
    /// Every input, in the order the step asks for them.
    pub const ALL: [Self; 2] = [Self::Target, Self::Tools];

    /// The sentence asking for this input's picks.
    #[must_use]
    pub fn hint(self) -> &'static str {
        match self {
            Self::Target => words::inputs_combine_target(),
            Self::Tools => words::inputs_combine_tools(),
        }
    }
}

/// The first input `combine` still needs before Accept.
#[must_use]
pub const fn missing(combine: &Combine) -> Option<CombineInput> {
    if combine.target.is_none() {
        Some(CombineInput::Target)
    } else if combine.tools.is_empty() {
        Some(CombineInput::Tools)
    } else {
        None
    }
}

/// Keeps `body` of `model`, which then is none of the other bodies any more.
pub fn take_target(combine: &mut Combine, body: BodyId, model: &BuiltModel) {
    let is_target = |tool: &BodyId| model.body(tool).is_some_and(|tool| tool.id == body);
    combine.tools.retain(|tool| !is_target(tool));
    combine.target = Some(body);
}

/// Empties `input`.
pub fn clear(combine: &mut Combine, input: CombineInput) {
    match input {
        CombineInput::Target => combine.target = None,
        CombineInput::Tools => combine.tools.clear(),
    }
}
