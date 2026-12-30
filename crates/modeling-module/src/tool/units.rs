//! The units a part shows its numbers in.

use super::Writes;
use crate::expression::Units;
use crate::persistent_data::ModelingTransaction;

/// Shows the numbers of a part in `units`. A part inside an assembly follows the units of the
/// assembly, which its own tool changes.
#[must_use]
pub fn switch(units: Units) -> Writes {
    let mut writes = Writes::new();
    writes.persistent(ModelingTransaction::SetUnits(units));
    writes
}
