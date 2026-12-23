//! What each view of a sheet looks at, and where it lies.

use crate::{Direction, Drawing, ProjectionAngle, Shows, Side, View};
use project::DataId;
use uuid::Uuid;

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

/// What holds a side view in line with the view it belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rail {
    /// The view it belongs to.
    pub of: Uuid,
    /// The axis of the sheet, X or Y, and the way along it, 1 or -1.
    pub axis: usize,
    pub way: f64,
    /// Millimeters of paper between the middles of the two views where they touch.
    pub touching: f64,
    /// Millimeters of paper from the middle of the side view to its outer edge.
    pub reach: f64,
    /// The gap the side view is to have.
    pub gap: f64,
}

impl Rail {
    /// Where the side view lies on a sheet of size `sheet` while the view it belongs to lies at
    /// `parent`.
    ///
    /// The gap closes before the side view would pass the edge of the paper. Without room even
    /// then, the side view lies over the other as far as keeps its middle on the sheet.
    #[must_use]
    pub fn place(&self, parent: [f64; 2], sheet: [f64; 2]) -> [f64; 2] {
        let (from, side) = (parent[self.axis], sheet[self.axis]);
        let ahead = if self.way > 0.0 { side - from } else { from };
        let gap = self.gap.min(ahead - self.touching - self.reach).max(0.0);
        let mut at = parent;
        at[self.axis] = self.way.mul_add(self.touching + gap, from);
        on_sheet(at, sheet)
    }

    /// The gap that brings the side view closest to `at`.
    #[must_use]
    pub fn gap_at(&self, parent: [f64; 2], at: [f64; 2]) -> f64 {
        let away = (at[self.axis] - parent[self.axis]) * self.way;
        (away - self.touching).max(0.0)
    }
}

/// The place on a sheet of size `sheet` nearest to `at`.
fn on_sheet(at: [f64; 2], sheet: [f64; 2]) -> [f64; 2] {
    [0, 1].map(|axis| at[axis].min(sheet[axis]).max(0.0))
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

    /// What holds `view` of size `size` in line with the view it belongs to, which has the size
    /// `beside`. `None` for a view of a model.
    #[must_use]
    pub fn rail(&self, view: &View, size: [f64; 2], beside: [f64; 2]) -> Option<Rail> {
        let Shows::Side { of, side, gap } = view.shows else {
            return None;
        };
        let (axis, way) = side.toward(self.angle());
        Some(Rail {
            of,
            axis,
            way,
            touching: f64::midpoint(beside[axis], size[axis]),
            reach: size[axis] / 2.0,
            gap: gap.get(),
        })
    }

    /// Where the middle of each view of the sheet lies, always on the sheet, `size_of` giving the
    /// width and height a view takes on paper.
    #[must_use]
    pub fn places(
        &self,
        sheet: Uuid,
        size_of: impl Fn(&View) -> [f64; 2],
    ) -> Vec<(Uuid, [f64; 2])> {
        let Some(sheet) = self.sheet(sheet) else {
            return Vec::new();
        };
        let mut placed: Vec<(Uuid, [f64; 2], [f64; 2])> = Vec::new();
        for view in sheet.views() {
            let size = size_of(view);
            let at = match view.shows {
                Shows::Model { at, .. } => on_sheet(at.map(crate::Finite::get), sheet.size()),
                Shows::Side { of, .. } => {
                    // A view comes before its sides.
                    let Some((_, parent, beside)) = placed.iter().find(|(id, ..)| *id == of) else {
                        continue;
                    };
                    let Some(rail) = self.rail(view, size, *beside) else {
                        continue;
                    };
                    rail.place(*parent, sheet.size())
                }
            };
            placed.push((view.id, at, size));
        }
        placed.into_iter().map(|(id, at, _)| (id, at)).collect()
    }
}
