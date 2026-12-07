//! Reference image steps: a picture on a plane to trace over in sketches.

use super::sketch::SketchPlane;
use project::AttachmentId;
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReferenceImageChange {
    /// Boxed: a sketch plane dwarfs the other variants.
    SetPlane(Box<SketchPlane>),
    SetPlacement {
        center: [f64; 2],
        rotation_deg: f64,
    },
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
        if self.center.map(f64::to_bits) != target.center.map(f64::to_bits)
            || self.rotation_deg.to_bits() != target.rotation_deg.to_bits()
        {
            changes.push(ReferenceImageChange::SetPlacement {
                center: target.center,
                rotation_deg: target.rotation_deg,
            });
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
            Self::SetPlacement { .. } => "Move image",
            Self::SetWidth(_) => "Scale image",
            Self::SetFlipped(_) => "Flip image",
            Self::SetOpacity(_) => "Set image opacity",
        }
    }
}
