//! What is written onto a sheet beside its views: dimensions and notes.

use crate::Finite;
use modeling_module::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A dimension of a view. It stores what it measures, and the number follows the model.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Dimension {
    pub id: Uuid,
    /// The view it measures in and moves along with.
    pub view: Uuid,
    pub measures: Measures,
    /// Where its number lies, in millimeters of paper from the middle of what it measures, for an
    /// angle from its corner.
    pub at: [Finite; 2],
    /// The most digits after the point, `None` for as many as the unit usually has.
    pub decimals: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Measures {
    /// Between two items as the view shows them, or from end to end of one straight edge.
    Distance {
        from: ItemRef,
        to: Option<ItemRef>,
        along: Along,
    },
    Radius(ItemRef),
    Diameter(ItemRef),
    /// Between two straight edges as the view shows them.
    Angle {
        from: ItemRef,
        to: ItemRef,
        /// Which way it leaves the corner along either edge.
        rays: [Ray; 2],
    },
}

/// One of the two ways from the corner of an angle along the line an edge lies on, with its
/// direction in the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ray {
    /// To the middle of an edge that ended at the corner or before it. Only when the corner has
    /// moved into the edge does the direction tell the way.
    Toward([Finite; 3]),
    /// Off the middle of such an edge.
    Away([Finite; 3]),
    /// Along an edge that lay on both sides of the corner.
    Along([Finite; 3]),
}

/// Which way on the sheet a distance is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Along {
    Horizontal,
    Vertical,
    /// The shortest way.
    Aligned,
}

/// An edge or a face of what a view shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ItemRef {
    /// The instances leading to its part, from the assembly the view shows down. Empty in a view
    /// of a part.
    pub path: Vec<Uuid>,
    /// The item by its name in that part and where the part has it, so moving the part in an
    /// assembly changes nothing.
    pub on: TopoRef,
    /// How many items of that part its name fit but for its position in an order when it was
    /// picked, itself among them. Another number now says that an edit may have given its name to
    /// another one.
    pub alike: u32,
    /// Which way the items before and after it in that order lay from it, at length 1. One that
    /// lies the other way now says that an edit may have swapped them.
    #[serde(default, skip_serializing_if = "is_alone")]
    pub beside: [Option<[Finite; 3]>; 2],
    /// Where the holes its name counts stood when it was picked, in the order the name lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<HoleSpot>,
}

fn is_alone(beside: &[Option<[Finite; 3]>; 2]) -> bool {
    beside.iter().all(Option::is_none)
}

/// Where one of the holes of a step stood. Its name counts the centers of the step, so it goes to
/// the next hole when one before it is removed, while its axis stays.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HoleSpot {
    /// How many holes the step had.
    pub count: u32,
    /// The points closest to the origin on the axes of the hole before it, itself and the hole
    /// after it.
    pub axes: [Option<[Finite; 3]>; 3],
}

/// A text on a sheet.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Note {
    pub id: Uuid,
    /// Where its first line starts, in millimeters of paper from the lower left corner.
    pub at: [Finite; 2],
    /// Its lines, parted by line breaks.
    pub text: String,
}

impl Measures {
    /// What it measures, one or two items.
    pub fn items(&self) -> impl Iterator<Item = &ItemRef> {
        let (first, second) = match self {
            Self::Distance { from, to, .. } => (from, to.as_ref()),
            Self::Radius(of) | Self::Diameter(of) => (of, None),
            Self::Angle { from, to, .. } => (from, Some(to)),
        };
        std::iter::once(first).chain(second)
    }

    /// The same measure of the items `change` gives in place of its own, in the order of
    /// [`Self::items`].
    #[must_use]
    pub fn with_items(&self, mut change: impl FnMut(&ItemRef) -> ItemRef) -> Self {
        match self {
            Self::Distance { from, to, along } => Self::Distance {
                from: change(from),
                to: to.as_ref().map(&mut change),
                along: *along,
            },
            Self::Radius(of) => Self::Radius(change(of)),
            Self::Diameter(of) => Self::Diameter(change(of)),
            Self::Angle { from, to, rays } => Self::Angle {
                from: change(from),
                to: change(to),
                rays: *rays,
            },
        }
    }
}
