//! What each view of a sheet looks at, where it lies, and which part of the paper is taken.

use crate::{Cut, Direction, Drawing, Finite, ProjectionAngle, Sheet, Shows, Side, View};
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

    /// The one around `points`, `None` without any.
    #[must_use]
    pub fn of(points: impl IntoIterator<Item = [f64; 2]>) -> Option<Self> {
        let point = |at| Self { low: at, high: at };
        points.into_iter().map(point).reduce(|a, b| Self {
            low: [0, 1].map(|axis| a.low[axis].min(b.low[axis])),
            high: [0, 1].map(|axis| a.high[axis].max(b.high[axis])),
        })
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
    /// Square to a plane that takes away what lies before it, whose directions `right` and `up`
    /// point right and up on the sheet.
    Cut {
        right: [Finite; 3],
        up: [Finite; 3],
        /// How near to the viewer the plane lies, in millimeters from the origin of the model.
        depth: Finite,
    },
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
    /// The model from `side` of this view, `None` for an Iso view and a section, which have no
    /// sides.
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

    /// This view of the model once `cut` opens it, looked at the way its arrows point. `None` for a
    /// view that can't be cut, which is Iso or a section itself, and a line without length.
    ///
    /// A line closer to level runs right on the section, any other one up.
    #[must_use]
    pub fn cut(self, cut: &Cut) -> Option<Self> {
        let Self::Along { right, up } = self else {
            return None;
        };
        let [along, look] = cut.ways()?;
        let (right, up) = (right.map(f64::from), up.map(f64::from));
        let on_model =
            |way: [f64; 2]| [0, 1, 2].map(|axis| way[0].mul_add(right[axis], way[1] * up[axis]));
        let viewer = look.map(|side| -side);
        let is_level = along[0].abs() >= along[1].abs();
        let leads = if is_level { along[0] } else { along[1] };
        let along = along.map(|side| if leads < 0.0 { -side } else { side });
        let line = on_model(along);
        let toward = on_model(viewer);
        let (right, up) = if is_level {
            (line, crossed(toward, line))
        } else {
            (crossed(line, toward), line)
        };
        let [x, y] = cut.line[0].map(Finite::get);
        let finite = |way: [f64; 3]| {
            let [x, y, z] = way.map(|side| Finite::try_from(side).ok());
            Some([x?, y?, z?])
        };
        Some(Self::Cut {
            right: finite(right)?,
            up: finite(up)?,
            depth: Finite::try_from(viewer[0].mul_add(x, viewer[1] * y)).ok()?,
        })
    }

    /// The direction this is, `None` for one turned on the sheet and for a section.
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

fn crossed(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1].mul_add(b[2], -a[2] * b[1]),
        a[2].mul_add(b[0], -a[0] * b[2]),
        a[0].mul_add(b[1], -a[1] * b[0]),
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
        let mut on_the_way = Vec::new();
        loop {
            if let Shows::Model {
                source, direction, ..
            } = view.shows
            {
                let turned = |seen: Seen, view: &View| match &view.shows {
                    Shows::Model { .. } => Some(seen),
                    Shows::Side { side, .. } => seen.side(*side),
                    Shows::Section { cut, .. } => seen.cut(cut),
                };
                let seen =
                    (on_the_way.into_iter().rev()).try_fold(Seen::from(direction), turned)?;
                return Some((source, seen));
            }
            on_the_way.push(view);
            let of = view.parent()?;
            view = sheet.views().iter().find(|view| view.id == of)?;
        }
    }

    /// What holds `view` of size `size` in line with the view it belongs to, which has the size
    /// `beside`. `None` for a view of a model and a section.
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
                Shows::Model { at, .. } | Shows::Section { at, .. } => {
                    on_sheet(at.map(Finite::get), sheet.size())
                }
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
