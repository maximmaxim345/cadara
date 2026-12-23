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
