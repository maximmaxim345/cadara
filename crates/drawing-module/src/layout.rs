//! What each view of a sheet looks at, where it lies, and which part of the paper is taken.

use crate::{Direction, Drawing, ProjectionAngle, Sheet, Shows, Side, View};
use project::DataId;
use uuid::Uuid;

/// Millimeters of paper between the left edge of a sheet, where it is bound, and its border.
const BINDING: f64 = 20.0;
/// Millimeters of paper between the other edges of a sheet and its border.
const MARGIN: f64 = 10.0;
/// Width and height of the title block where the border has room for it, the width of ISO 7200.
pub const TITLE_BLOCK: [f64; 2] = [180.0, 22.0];

/// A rectangle on a sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// The lower left corner.
    pub low: [f64; 2],
    /// The upper right corner.
    pub high: [f64; 2],
}

impl Area {
    #[must_use]
    pub fn around(middle: [f64; 2], size: [f64; 2]) -> Self {
        let corner = |way: f64| [0, 1].map(|axis| way.mul_add(size[axis] / 2.0, middle[axis]));
        Self {
            low: corner(-1.0),
            high: corner(1.0),
        }
    }

    #[must_use]
    pub fn size(&self) -> [f64; 2] {
        [0, 1].map(|axis| self.high[axis] - self.low[axis])
    }

    #[must_use]
    pub fn middle(&self) -> [f64; 2] {
        [0, 1].map(|axis| self.low[axis].midpoint(self.high[axis]))
    }

    /// The area `by` further out on every side.
    #[must_use]
    pub fn grown(&self, by: f64) -> Self {
        Self {
            low: self.low.map(|at| at - by),
            high: self.high.map(|at| at + by),
        }
    }

    #[must_use]
    pub fn holds(&self, other: &Self) -> bool {
        (0..2).all(|axis| self.low[axis] <= other.low[axis] && other.high[axis] <= self.high[axis])
    }

    /// Whether the two share more than an edge.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        // Room for rounding, so two that touch are clear of each other.
        (0..2).all(|axis| {
            self.low[axis].max(other.low[axis]) + 1e-6 < self.high[axis].min(other.high[axis])
        })
    }
}

impl Sheet {
    /// What the border goes around, after ISO 5457. On paper too small for its margins they shrink.
    #[must_use]
    pub fn border(&self) -> Area {
        let size = self.size();
        let margin = |wanted: f64, axis: usize| wanted.min(size[axis] / 4.0);
        Area {
            low: [margin(BINDING, 0), margin(MARGIN, 1)],
            high: [0, 1].map(|axis| size[axis] - margin(MARGIN, axis)),
        }
    }

    /// The title block, in the lower right corner of the border. One wider than the border or
    /// higher than half of it is smaller as a whole.
    #[must_use]
    pub fn title_block(&self) -> Area {
        let border = self.border();
        let [wide, high] = border.size();
        let shrunk = (wide / TITLE_BLOCK[0])
            .min(high / 2.0 / TITLE_BLOCK[1])
            .min(1.0);
        let [width, height] = TITLE_BLOCK.map(|side| side * shrunk);
        Area {
            low: [border.high[0] - width, border.low[1]],
            high: [border.high[0], border.low[1] + height],
        }
    }

    /// The border above the title block, which views have to themselves.
    #[must_use]
    pub fn room(&self) -> Area {
        let mut room = self.border();
        room.low[1] = self.title_block().high[1].min(room.high[1]);
        room
    }
}

/// How a view turns the model it shows, with its side views worked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Seen {
    /// Along an axis of the model, whose axes `right` and `up` point right and up on the sheet.
    Along {
        right: [i8; 3],
        up: [i8; 3],
    },
    Iso,
}

impl From<Direction> for Seen {
    fn from(direction: Direction) -> Self {
        let (right, up) = match direction {
            Direction::Front => ([1, 0, 0], [0, 0, 1]),
            Direction::Back => ([-1, 0, 0], [0, 0, 1]),
            Direction::Top => ([1, 0, 0], [0, 1, 0]),
            Direction::Bottom => ([1, 0, 0], [0, -1, 0]),
            Direction::Left => ([0, -1, 0], [0, 0, 1]),
            Direction::Right => ([0, 1, 0], [0, 0, 1]),
            Direction::Iso => return Self::Iso,
        };
        Self::Along { right, up }
    }
}

impl Seen {
    /// The model from `side` of this view, `None` for an Iso view, which has no sides.
    #[must_use]
    pub fn side(self, side: Side) -> Option<Self> {
        let Self::Along { right, up } = self else {
            return None;
        };
        let viewer = cross(right, up);
        // The two share the edge between them, so the axis along it stays.
        let (right, up) = match side {
            Side::Left => (viewer, up),
            Side::Right => (viewer.map(|axis| -axis), up),
            Side::Above => (right, viewer.map(|axis| -axis)),
            Side::Below => (right, viewer),
        };
        Some(Self::Along { right, up })
    }

    /// The direction this is, `None` for one turned on the sheet.
    #[must_use]
    pub fn direction(self) -> Option<Direction> {
        [
            Direction::Front,
            Direction::Back,
            Direction::Top,
            Direction::Bottom,
            Direction::Left,
            Direction::Right,
            Direction::Iso,
        ]
        .into_iter()
        .find(|&direction| Self::from(direction) == self)
    }
}

const fn cross(a: [i8; 3], b: [i8; 3]) -> [i8; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Above, Self::Below];

    /// Where its view lies from the one it belongs to: the axis of the sheet, X or Y, and the way
    /// along it.
    #[must_use]
    pub const fn toward(self, angle: ProjectionAngle) -> (usize, f64) {
        let (axis, way) = match self {
            Self::Left => (0, -1.0),
            Self::Right => (0, 1.0),
            Self::Above => (1, 1.0),
            Self::Below => (1, -1.0),
        };
        match angle {
            ProjectionAngle::First => (axis, -way),
            ProjectionAngle::Third => (axis, way),
        }
    }
}

impl Drawing {
    /// The part or assembly the view `id` shows, and how.
    #[must_use]
    pub fn seen(&self, id: Uuid) -> Option<(DataId, Seen)> {
        let (sheet, mut view) = self.view(id)?;
        let mut sides = Vec::new();
        loop {
            match view.shows {
                Shows::Model {
                    source, direction, ..
                } => {
                    let seen =
                        (sides.into_iter().rev()).try_fold(Seen::from(direction), Seen::side)?;
                    return Some((source, seen));
                }
                Shows::Side { of, side, .. } => {
                    sides.push(side);
                    view = sheet.views().iter().find(|view| view.id == of)?;
                }
            }
        }
    }

    /// Where the middle of each view of the sheet lies, `size_of` giving the width and height a
    /// view takes on paper.
    #[must_use]
    pub fn places(
        &self,
        sheet: Uuid,
        size_of: impl Fn(&View) -> [f64; 2],
    ) -> Vec<(Uuid, [f64; 2])> {
        let mut placed: Vec<(Uuid, [f64; 2], [f64; 2])> = Vec::new();
        for view in self.sheet(sheet).iter().flat_map(|sheet| sheet.views()) {
            let size = size_of(view);
            let at = match view.shows {
                Shows::Model { at, .. } => at.map(crate::Finite::get),
                Shows::Side { of, side, gap } => {
                    // A view comes before its sides.
                    let Some((_, mut at, beside)) = placed.iter().find(|(id, ..)| *id == of) else {
                        continue;
                    };
                    let (axis, way) = side.toward(self.angle());
                    let away = f64::midpoint(beside[axis], size[axis]) + gap.get();
                    at[axis] = way.mul_add(away, at[axis]);
                    at
                }
            };
            placed.push((view.id, at, size));
        }
        placed.into_iter().map(|(id, at, _)| (id, at)).collect()
    }
}
