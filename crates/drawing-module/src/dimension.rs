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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Read through [`Self::applied_tolerance`].
    pub tolerance: Option<GivenTolerance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<DimensionText>,
}

/// A tolerance with what it was given for.
///
/// The same numbers would allow something else of another quantity, which a dimension can come to
/// measure when two people edit it at once.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GivenTolerance {
    pub on: Quantity,
    pub off: Tolerance,
}

/// What a tolerance is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Quantity {
    /// A distance or a diameter, from one side to the other.
    Size,
    /// Half of a diameter, so half as far off.
    Radius,
    Angle,
}

/// How far a size may be off, in millimeters of the model, for an angle in degrees.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tolerance {
    /// As much above the number as below it.
    Symmetric(Finite),
    /// Up to `upper` above the number and `lower` above it, which is below it when negative.
    Limits { upper: Finite, lower: Finite },
    /// The code of a fit, like `H7`, or of a hole with its shaft, like `H7/g6`.
    Fit(String),
}

/// The own text of a dimension.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DimensionText {
    /// Written right before and after the measured number and its tolerance.
    Around { before: String, after: String },
    /// Written in place of the number, so it does not follow the model.
    Instead(String),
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
    /// Of an item a section cuts, that it is measured where the plane of the cut runs. `None`
    /// measures the item as a whole, a round one from its middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<CutSide>,
}

/// Where a section measures what it cuts: along one side of a round face, or in a place on an edge.
///
/// It is the way there from the middle of a round one, at length 1, and zero on an edge that does
/// not bend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CutSide {
    /// As the part of the item has it.
    pub in_part: [Finite; 3],
    /// As the model the view shows had it when it was picked, for a distance to another part. Once
    /// the two lead to different sides, one of the parts was turned, and neither side is surely the
    /// one that was meant. `None` within one part, which turns as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_model: Option<[Finite; 3]>,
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

impl Dimension {
    /// The tolerance of what it measures now. One given for another quantity does not count, nor
    /// one beside a text in place of the number.
    #[must_use]
    pub fn applied_tolerance(&self) -> Option<&Tolerance> {
        let given = self.tolerance.as_ref()?;
        let instead = matches!(self.text, Some(DimensionText::Instead(_)));
        (given.on == self.measures.quantity() && !instead).then_some(&given.off)
    }

    /// Gives what it measures now this tolerance, or none.
    pub fn give(&mut self, tolerance: Option<Tolerance>) {
        let on = self.measures.quantity();
        self.tolerance = tolerance.map(|off| GivenTolerance { on, off });
    }
}

impl Measures {
    #[must_use]
    pub const fn quantity(&self) -> Quantity {
        match self {
            Self::Distance { .. } | Self::Diameter(_) => Quantity::Size,
            Self::Radius(_) => Quantity::Radius,
            Self::Angle { .. } => Quantity::Angle,
        }
    }

    /// Whether it is written in degrees.
    #[must_use]
    pub const fn is_angle(&self) -> bool {
        matches!(self, Self::Angle { .. })
    }

    /// Whether a fit goes with it, which is made for lengths and diameters.
    #[must_use]
    pub const fn takes_fit(&self) -> bool {
        matches!(self.quantity(), Quantity::Size)
    }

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
