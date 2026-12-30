//! Whether an assistant may call a command.
use crate::Operation;

/// The host checks this itself and refuses what is reserved. The schema and
/// the discovery of a client only leave reserved commands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exposure {
    /// An assistant with write access may call the command.
    Open,
    /// Only the windows of the app may use it, for this reason.
    Reserved(&'static str),
}

impl Exposure {
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }
}

impl Operation {
    /// The exposure of the command inside, which holds for the whole operation.
    #[must_use]
    pub const fn exposure(&self) -> Exposure {
        match self {
            Self::PartEdit { edit, .. } => edit.action().exposure(),
            Self::SketchEdit { edit, .. } => edit.action().exposure(),
            Self::AssemblyEdit { edit, .. } => edit.action().exposure(),
            Self::DrawingEdit { edit, .. } => edit.action().exposure(),
            Self::ChangeExtrude { .. } => Exposure::Open,
        }
    }
}
