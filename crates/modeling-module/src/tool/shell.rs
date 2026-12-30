//! How a new Shell starts from the part.

use super::last_sizes::StartSizes;
use crate::operation::shell::Shell;

/// Starts a new Shell with the thickness accepted last, else a wall inside the body that suits the part.
pub fn start(shell: &mut Shell, from: &StartSizes) {
    shell.thickness = from.last.shell.unwrap_or_else(|| {
        let wall = from.fraction(0.05);
        -wall.unwrap_or_else(|| from.rounding.size(0.1, 0.005))
    });
}

/// Hollows the body out to a wall of `thickness` within its faces.
pub const fn wall_inside(shell: &mut Shell, thickness: f64) {
    shell.thickness = -thickness;
}
