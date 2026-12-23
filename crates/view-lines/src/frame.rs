//! How the model lies on the sheet.

use crate::solid::Solid;
use crate::vector::{across, cross, dot, length, unit, V3};
use occara::step::{Location, IDENTITY};
use serde::{Deserialize, Serialize};

/// The model's directions that point right and up on the sheet, at length 1 and square to each
/// other. The viewer sits along `right` x `up`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    right: V3,
    up: V3,
}

impl Frame {
    /// The frame with `right` to the right and `up` as far up as it can point square to it.
    /// `None` when the two point the same way or nowhere.
    #[must_use]
    pub fn new(right: [f64; 3], up: [f64; 3]) -> Option<Self> {
        let (right, up) = (unit(right)?, unit(up)?);
        let square = across(up, right);
        if length(square) < 1e-6 {
            return None;
        }
        Some(Self {
            right,
            up: unit(square)?,
        })
    }

    #[must_use]
    pub const fn right(&self) -> [f64; 3] {
        self.right
    }

    #[must_use]
    pub const fn up(&self) -> [f64; 3] {
        self.up
    }

    #[must_use]
    pub fn toward_viewer(&self) -> [f64; 3] {
        cross(self.right, self.up)
    }

    /// `point` on the sheet, and how near it lies to the viewer.
    #[must_use]
    pub fn project(&self, point: [f64; 3]) -> [f64; 3] {
        self.sheet(&IDENTITY).project(point)
    }

    /// How a solid placed at `at` lies on the sheet.
    pub(crate) fn sheet(&self, at: &Location) -> Sheet {
        let shift = [0, 1, 2].map(|row| at[row][3]);
        let viewer = self.toward_viewer();
        // Turning the three directions back into the solid saves turning everything it holds.
        let back = |d: V3| {
            [0, 1, 2]
                .map(|column| at[0][column] * d[0] + at[1][column] * d[1] + at[2][column] * d[2])
        };
        Sheet {
            right: back(self.right),
            up: back(self.up),
            viewer: back(viewer),
            shift: [self.right, self.up, viewer].map(|d| dot(shift, d)),
        }
    }
}

/// A solid with the place it stands at in the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed<'a> {
    pub(crate) solid: &'a Solid,
    pub(crate) at: Location,
}

impl<'a> Placed<'a> {
    /// `solid` turned and moved by `at`, `None` when `at` also stretches or mirrors it.
    #[must_use]
    pub fn new(solid: &'a Solid, at: Location) -> Option<Self> {
        let [x, y, z] = [0, 1, 2].map(|column| at.map(|row| row[column]));
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        let square = [dot(x, y), dot(y, z), dot(z, x)];
        let rigid = square.iter().all(|&d| near(d, 0.0))
            && [x, y, z].iter().all(|&d| near(length(d), 1.0))
            && dot(cross(x, y), z) > 0.0;
        rigid.then_some(Self { solid, at })
    }
}

impl<'a> From<&'a Solid> for Placed<'a> {
    /// `solid` where it was read.
    fn from(solid: &'a Solid) -> Self {
        Self {
            solid,
            at: IDENTITY,
        }
    }
}

/// How the points and directions of one solid lie on the sheet.
#[derive(Debug, Clone, Copy)]
pub struct Sheet {
    /// The sheet's directions as the solid has them.
    pub right: V3,
    pub up: V3,
    pub viewer: V3,
    /// Where the solid's origin lies.
    shift: V3,
}

impl Sheet {
    pub fn project(&self, point: V3) -> V3 {
        let [x, y, near] = self.turned(point);
        [x + self.shift[0], y + self.shift[1], near + self.shift[2]]
    }

    /// The solid's direction `d` as the sheet has it.
    pub fn turned(&self, d: V3) -> V3 {
        [dot(d, self.right), dot(d, self.up), dot(d, self.viewer)]
    }
}

/// The directions a view is named after, with Z up and the front toward -Y.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    Front,
    Back,
    Top,
    Bottom,
    Left,
    Right,
    /// From the front, right and top at equal angles.
    Iso,
}

impl Direction {
    pub const ALL: [Self; 7] = [
        Self::Front,
        Self::Back,
        Self::Top,
        Self::Bottom,
        Self::Left,
        Self::Right,
        Self::Iso,
    ];

    #[must_use]
    pub fn frame(self) -> Frame {
        const Z: V3 = [0.0, 0.0, 1.0];
        let (right, up) = match self {
            Self::Front => ([1.0, 0.0, 0.0], Z),
            Self::Back => ([-1.0, 0.0, 0.0], Z),
            Self::Top => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Self::Bottom => ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
            Self::Left => ([0.0, -1.0, 0.0], Z),
            Self::Right => ([0.0, 1.0, 0.0], Z),
            Self::Iso => {
                let (half, sixth) = (0.5_f64.sqrt(), (1.0_f64 / 6.0).sqrt());
                ([half, half, 0.0], [-sixth, sixth, 2.0 * sixth])
            }
        };
        Frame { right, up }
    }
}
