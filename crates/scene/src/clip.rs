//! Planes that hide what lies on one side of them, the section views and a sketch's slice.

use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::section_view::SectionView;

/// How many planes clip at once, the first shown sections.
pub const MAX_CLIP_PLANES: usize = 6;

/// A world plane keeping the points with `normal.dot(p) <= distance`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClipPlane {
    pub normal: Vec3,
    pub distance: f32,
}

/// The planes clipping the view, keeping only what every one of them keeps.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clip {
    planes: [ClipPlane; MAX_CLIP_PLANES],
    count: usize,
    /// The plane is the sketch plane, whose cut face draws as a light slab.
    pub slice: bool,
}

impl ClipPlane {
    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.normal.dot(p) <= self.distance
    }

    /// Clips away what lies on the side a sketch plane's normal faces.
    #[must_use]
    pub fn slice(frame: &ResolvedFrame) -> Self {
        let _ = frame;
        todo!()
    }

    /// The plane of `section`, `None` when its datum or face is not in `world`.
    #[must_use]
    pub fn of_section(section: &SectionView, world: &RichMesh) -> Option<Self> {
        let _ = (section, world);
        todo!()
    }
}

impl Clip {
    /// Clips by the first [`MAX_CLIP_PLANES`] of `planes`.
    #[must_use]
    pub fn of(planes: impl IntoIterator<Item = ClipPlane>) -> Self {
        let _ = planes.into_iter();
        todo!()
    }

    /// Clips by a sketch's plane, its cut face drawn as a slab.
    #[must_use]
    pub fn slice(frame: &ResolvedFrame) -> Self {
        let _ = frame;
        todo!()
    }

    #[must_use]
    pub fn planes(&self) -> &[ClipPlane] {
        &self.planes[..self.count]
    }

    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.planes().iter().all(|plane| plane.keeps(p))
    }
}
