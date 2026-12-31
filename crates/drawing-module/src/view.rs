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
    /// `None` takes the scale of the view it belongs to, else that of the sheet.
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
    /// What another view of the sheet shows, cut open along a line across it.
    Section {
        of: Uuid,
        /// Stands at both ends of the line, and below the section as in "A-A".
        letter: String,
        cut: Cut,
        /// As for [`Self::Model`].
        at: [Finite; 2],
    },
}

/// Where a section cuts the model that the view it belongs to shows.
///
/// The plane of the cut goes through the line, square to the sheet, however short the line is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cut {
    /// Two places on that view, in millimeters of the model from the origin of the model. The
    /// middle of a view moves with its model, and these stay where they are in it.
    pub line: [[Finite; 2]; 2],
    /// Whether the section looks to the right of the line, going from its first place to the
    /// second, and not to the left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
    /// The instances of the assembly that are not cut, such as bolts and shafts.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub whole: BTreeSet<Uuid>,
}

/// Farther from the origin, in millimeters of the model, no line of a section goes.
const FARTHEST_CUT: f64 = 1e9;

impl Cut {
    /// Along `line`, looking to the left of it, through every part.
    #[must_use]
    pub const fn along(line: [[Finite; 2]; 2]) -> Self {
        Self {
            line,
            flipped: false,
            whole: BTreeSet::new(),
        }
    }

    /// How long the line is, in millimeters of the model.
    #[must_use]
    pub fn length(&self) -> f64 {
        let [from, to] = self.line.map(|end| end.map(Finite::get));
        (to[0] - from[0]).hypot(to[1] - from[1])
    }

    /// Whether its line has a length and lies where a model can.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let near = |along: &Finite| along.get().abs() <= FARTHEST_CUT;
        self.line.iter().flatten().all(near) && self.ways().is_some()
    }

    /// The way the line runs and the way the section looks, on the view it cuts, both at length 1.
    /// `None` for a line without length and one too long to have a number for it.
    #[must_use]
    pub fn ways(&self) -> Option<[[f64; 2]; 2]> {
        let [from, to] = self.line.map(|end| end.map(Finite::get));
        let length = self.length();
        let along = [0, 1].map(|axis| (to[axis] - from[axis]) / length);
        let left = [-along[1], along[0]];
        let look = if self.flipped {
            left.map(|side| -side)
        } else {
            left
        };
        (length > 0.0
            && length.is_finite()
            && look.iter().chain(&along).all(|side| side.is_finite()))
        .then_some([along, look])
    }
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

    /// The view it is a side of, which it stays in line with.
    #[must_use]
    pub const fn side_of(&self) -> Option<Uuid> {
        match self.shows {
            Shows::Side { of, .. } => Some(of),
            Shows::Model { .. } | Shows::Section { .. } => None,
        }
    }

    /// The view it belongs to, whose model it shows: the one it is a side of or cuts.
    #[must_use]
    pub const fn parent(&self) -> Option<Uuid> {
        match self.shows {
            Shows::Side { of, .. } | Shows::Section { of, .. } => Some(of),
            Shows::Model { .. } => None,
        }
    }

    /// Its letter and where it cuts, `None` for one that is no section.
    #[must_use]
    pub const fn section(&self) -> Option<(&str, &Cut)> {
        match &self.shows {
            Shows::Section { letter, cut, .. } => Some((letter.as_str(), cut)),
            Shows::Model { .. } | Shows::Side { .. } => None,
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
