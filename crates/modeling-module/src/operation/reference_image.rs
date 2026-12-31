//! Reference image steps: a picture on a plane to trace over in sketches.

use super::sketch::SketchPlane;
use crate::placement::{differs, keep_last};
use project::AttachmentId;
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenceImage {
    /// The image file among the project's attachments.
    pub image: AttachmentId,
    /// Width and height of the image in pixels.
    pub pixels: [u32; 2],
    pub plane: SketchPlane,
    /// Center of the image in the plane's frame, in millimeters.
    pub center: [f64; 2],
    /// Turn from the plane's X axis toward its Y axis.
    pub rotation_deg: f64,
    /// Width in millimeters, the height follows from `pixels`.
    pub width: f64,
    /// Mirrored left to right.
    pub flipped: bool,
    /// From 0 to 100, opaque at 100.
    pub opacity: f64,
}

impl ReferenceImage {
    pub const DEFAULT_OPACITY: f64 = 50.0;

    #[must_use]
    pub fn height(&self) -> f64 {
        let [w, h] = self.pixels;
        self.width * f64::from(h) / f64::from(w.max(1))
    }

    /// Where a point of the image file lies in the plane's frame, `px` counted right and down
    /// from the file's top left corner.
    #[must_use]
    pub fn at_pixel(&self, px: [f64; 2]) -> [f64; 2] {
        let [w, h] = self.pixels.map(|side| f64::from(side.max(1)));
        let across = (px[0] / w - 0.5)
            * if self.flipped {
                -self.width
            } else {
                self.width
            };
        let up = (0.5 - px[1] / h) * self.height();
        let (sin, cos) = math::sin_cos(self.rotation_deg.to_radians());
        [
            math::mul_add(across, cos, math::mul_add(-up, sin, self.center[0])),
            math::mul_add(across, sin, math::mul_add(up, cos, self.center[1])),
        ]
    }

    /// Makes the image `factor` times as large and keeps the point `anchor` of the plane's frame
    /// where it lies.
    pub fn scale_about(&mut self, anchor: [f64; 2], factor: f64) {
        self.width *= factor;
        for (at, anchor) in self.center.iter_mut().zip(anchor) {
            *at = math::mul_add(*at - anchor, factor, anchor);
        }
    }
}

impl Eq for ReferenceImage {}

impl Hash for ReferenceImage {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.image.hash(state);
        self.pixels.hash(state);
        self.plane.hash(state);
        for c in self
            .center
            .iter()
            .chain([&self.rotation_deg, &self.width, &self.opacity])
        {
            c.to_bits().hash(state);
        }
        self.flipped.hash(state);
    }
}

/// The numbers of the place of an image a move changed, the others left as they are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MovedImage {
    pub center: [Option<f64>; 2],
    pub rotation_deg: Option<f64>,
}

impl MovedImage {
    /// What leads from where `from` lies to where `to` does.
    #[must_use]
    pub fn between(from: &ReferenceImage, to: &ReferenceImage) -> Self {
        let moved = |from, to| differs(from, to).then_some(to);
        Self {
            center: [0, 1].map(|i| moved(from.center[i], to.center[i])),
            rotation_deg: moved(from.rotation_deg, to.rotation_deg),
        }
    }

    pub fn apply(&self, image: &mut ReferenceImage) {
        for (at, moved) in image.center.iter_mut().zip(self.center) {
            *at = moved.unwrap_or(*at);
        }
        image.rotation_deg = self.rotation_deg.unwrap_or(image.rotation_deg);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether this sets every number `earlier` sets.
    fn covers(&self, earlier: &Self) -> bool {
        let numbers = |moved: &Self| [moved.center[0], moved.center[1], moved.rotation_deg];
        let mut both = numbers(self).into_iter().zip(numbers(earlier));
        both.all(|(own, earlier)| own.is_some() || earlier.is_none())
    }

    /// Like [`crate::placement::MovedNumbers::settle`], counting X, Y and the angle.
    pub fn settle<'a>(
        moves: impl DoubleEndedIterator<Item = &'a mut Self>,
        stays: impl Fn(usize) -> bool,
    ) {
        let mut done = [0, 1, 2].map(stays);
        for moved in moves.rev() {
            let [x, y] = &mut moved.center;
            for (value, done) in [x, y, &mut moved.rotation_deg].into_iter().zip(&mut done) {
                keep_last(value, done);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReferenceImageChange {
    /// Boxed: a sketch plane dwarfs the other variants.
    SetPlane(Box<SketchPlane>),
    /// The whole place, which builds before [`Self::MoveNumbers`] wrote for every move.
    SetPlacement {
        center: [f64; 2],
        rotation_deg: f64,
    },
    /// Only the numbers that moved, so moves along other axes made apart both stay.
    MoveNumbers(MovedImage),
    SetWidth(f64),
    SetFlipped(bool),
    SetOpacity(f64),
}

impl Eq for ReferenceImageChange {}

impl Hash for ReferenceImageChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetPlane(plane) => plane.hash(state),
            Self::SetPlacement {
                center,
                rotation_deg,
            } => {
                for c in center.iter().chain([rotation_deg]) {
                    c.to_bits().hash(state);
                }
            }
            Self::MoveNumbers(moved) => {
                for c in moved.center.iter().chain([&moved.rotation_deg]) {
                    c.map(f64::to_bits).hash(state);
                }
            }
            Self::SetWidth(v) | Self::SetOpacity(v) => v.to_bits().hash(state),
            Self::SetFlipped(flipped) => flipped.hash(state),
        }
    }
}

impl crate::operation::Operation for ReferenceImage {
    type Change = ReferenceImageChange;

    fn apply_change(&mut self, change: ReferenceImageChange) {
        match change {
            ReferenceImageChange::SetPlane(plane) => self.plane = *plane,
            ReferenceImageChange::SetPlacement {
                center,
                rotation_deg,
            } => {
                self.center = center;
                self.rotation_deg = rotation_deg;
            }
            ReferenceImageChange::MoveNumbers(moved) => moved.apply(self),
            ReferenceImageChange::SetWidth(width) => self.width = width,
            ReferenceImageChange::SetFlipped(flipped) => self.flipped = flipped,
            ReferenceImageChange::SetOpacity(opacity) => self.opacity = opacity,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ReferenceImageChange> {
        let mut changes = vec![];
        if self.plane != target.plane {
            changes.push(ReferenceImageChange::SetPlane(Box::new(
                target.plane.clone(),
            )));
        }
        let moved = MovedImage::between(self, target);
        if !moved.is_empty() {
            changes.push(ReferenceImageChange::MoveNumbers(moved));
        }
        if self.width.to_bits() != target.width.to_bits() {
            changes.push(ReferenceImageChange::SetWidth(target.width));
        }
        if self.flipped != target.flipped {
            changes.push(ReferenceImageChange::SetFlipped(target.flipped));
        }
        if self.opacity.to_bits() != target.opacity.to_bits() {
            changes.push(ReferenceImageChange::SetOpacity(target.opacity));
        }
        changes
    }
}

impl ReferenceImageChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPlane(_) => "Set image plane",
            Self::SetPlacement { .. } | Self::MoveNumbers(_) => "Move image",
            Self::SetWidth(_) => "Scale image",
            Self::SetFlipped(_) => "Flip image",
            Self::SetOpacity(_) => "Set image opacity",
        }
    }

    /// Whether this sets all that `earlier` set.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetPlacement { .. }, Self::MoveNumbers(_)) => true,
            (Self::MoveNumbers(own), Self::MoveNumbers(earlier)) => own.covers(earlier),
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }
}
