//! What a view of a sheet shows and where it lies.

use crate::{Finite, Scale};
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each says whether some of the lines are drawn"
)]
pub struct View {
    pub id: Uuid,
    pub shows: Shows,
    /// `None` takes the scale of the view it is a side of, else that of the sheet.
    pub scale: Option<Scale>,
    /// Whether the lines behind material are drawn, dashed.
    pub hidden: bool,
    /// Whether the edges between faces that run into each other smoothly are drawn, thin.
    pub smooth: bool,
    /// Whether the middles of circles seen face on are marked.
    #[serde(default)]
    pub centers: bool,
    /// Whether the axes of holes and round bodies seen from the side are drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub axes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shows {
    /// A part or an assembly.
    Model {
        /// The primary data of its document, or a part modeled inside an assembly.
        source: DataId,
        direction: Direction,
        /// Where the middle of the box around its visible lines lies on the sheet.
        at: [Finite; 2],
        /// The exploded view of the assembly it shows the parts apart as, together without one or
        /// once the assembly has none of that id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        explosion: Option<Uuid>,
        /// The instances of the assembly it shows nothing of, each with all it places.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        left_out: BTreeSet<Uuid>,
    },
    /// What another view of the sheet shows, seen from one of its sides and in line with it.
    ///
    /// Where it lies follows from the side and the [`crate::ProjectionAngle`].
    Side {
        of: Uuid,
        side: Side,
        /// Millimeters of paper between the boxes around the visible lines of the two views.
        gap: Finite,
    },
}

/// Where a model is looked at from, with Z up and the front toward -Y.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    Front,
    Back,
    Top,
    Bottom,
    Left,
    Right,
    /// From the corner between front, right and top, all three axes shortened alike.
    Iso,
}

/// The side of a view its neighbor looks at it from, as the first view lies on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl View {
    /// A view at the scale of its sheet, with center marks and without hidden and smooth lines
    /// and axes, under a new id.
    #[must_use]
    pub fn new(shows: Shows) -> Self {
        Self {
            id: Uuid::new_v4(),
            shows,
            scale: None,
            hidden: false,
            smooth: false,
            centers: true,
            axes: false,
        }
    }

    /// The view it is a side of.
    #[must_use]
    pub const fn side_of(&self) -> Option<Uuid> {
        match self.shows {
            Shows::Side { of, .. } => Some(of),
            Shows::Model { .. } => None,
        }
    }

    pub(crate) const fn is_iso(&self) -> bool {
        matches!(
            self.shows,
            Shows::Model {
                direction: Direction::Iso,
                ..
            }
        )
    }
}
