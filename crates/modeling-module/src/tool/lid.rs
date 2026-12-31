//! How a new Lid starts.

use super::last_sizes::StartSizes;
use crate::operation::lid::Lid;

/// Starts a new Lid like the one accepted last, without its rim.
pub fn start(lid: &mut Lid, from: &StartSizes) {
    if let Some(last) = &from.last.lid {
        lid.clone_from(last);
    }
}
