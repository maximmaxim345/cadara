//! What fails in an assembly, kept on the model it builds to, so that whoever places, draws or
//! exports the model knows of it.

use project::DataId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What fails in placing, joining or copying the parts of an assembly, by the ids it has there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssemblyFault {
    /// An instance that places nothing, with the failed step that keeps its part from building.
    Unplaced {
        instance: Uuid,
        step: Option<(DataId, Uuid)>,
    },
    /// A joint that holds nothing.
    Joint(Uuid),
    /// A joint or motion link that holds in its own document but not at the positions of a flexible
    /// instance, with the instances from that one down to the assembly it is in.
    Position { path: Vec<Uuid>, joint: Uuid },
    /// A motion link that holds nothing.
    Link(Uuid),
    /// A pattern that places no copies.
    Pattern(Uuid),
    /// An instance, joint or pattern that keeps a stored value, since its expression gives none.
    Input(Uuid),
    /// A joint with a snap found by its position, which may be the wrong one.
    JointSnap(Uuid),
    /// A pattern whose axis was found by its position, which may be the wrong one.
    PatternAxis(Uuid),
}
