//! Section view: planes that hide the model on one side without changing it.

use super::plane_pick::PlaneCandidate;
use super::rich_mesh::RichMesh;
use glam::Vec3;
use modeling_module::operation::sketch::ResolvedFrame;

/// A section plane chosen by the application, resolved against the mesh each frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub plane: PlaneCandidate,
    /// In millimeters, along the plane normal or into the body for a face.
    pub offset: f64,
    /// The camera position when the plane was set, whose side is hidden.
    pub eye: Vec3,
    /// Hides the side away from `eye` instead.
    pub flip: bool,
}

/// How many planes cut the view at once.
pub const MAX_CLIP_PLANES: usize = 6;

/// A world plane keeping the points with `normal.dot(p) <= distance`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClipPlane {
    pub normal: Vec3,
    pub distance: f32,
}

/// How far past a sketch plane its slice keeps geometry, so the sketch itself stays visible.
const SLICE_TOLERANCE: f32 = 1e-3;

impl ClipPlane {
    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.normal.dot(p) <= self.distance
    }

    /// Cuts away what lies on the side a sketch plane's normal faces.
    #[must_use]
    pub fn slice(frame: &ResolvedFrame) -> Self {
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let vec = |v: nalgebra::Vector3<f64>| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let normal = vec(frame.normal);
        Self {
            normal,
            distance: normal.dot(vec(frame.origin.coords)) + SLICE_TOLERANCE,
        }
    }
}

/// The planes cutting the view, keeping only what every one of them keeps.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Clip {
    planes: [ClipPlane; MAX_CLIP_PLANES],
    count: usize,
    /// The plane is the sketch plane.
    pub slice: bool,
}

impl Clip {
    /// Cuts by the first [`MAX_CLIP_PLANES`] of `planes`.
    #[must_use]
    pub fn of(planes: impl IntoIterator<Item = ClipPlane>) -> Self {
        let mut clip = Self::default();
        for plane in planes.into_iter().take(MAX_CLIP_PLANES) {
            clip.planes[clip.count] = plane;
            clip.count += 1;
        }
        clip
    }

    #[must_use]
    pub fn slice(frame: &ResolvedFrame) -> Self {
        Self {
            slice: true,
            ..Self::of([ClipPlane::slice(frame)])
        }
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

impl Section {
    /// The clip plane, `None` when the picked datum or face is not in `mesh`.
    #[must_use]
    pub fn clip(&self, mesh: &RichMesh) -> Option<ClipPlane> {
        let frame = |frame: &ResolvedFrame| {
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            let vec = |v: nalgebra::Vector3<f64>| Vec3::new(v.x as f32, v.y as f32, v.z as f32);
            (vec(frame.origin.coords), vec(frame.normal))
        };
        let (origin, normal, direction) = match &self.plane {
            PlaneCandidate::World(plane) => {
                let (origin, normal) = frame(&ResolvedFrame::world(*plane));
                (origin, normal, normal)
            }
            PlaneCandidate::Datum(id) => mesh
                .datum_frames
                .iter()
                .find(|(datum, _)| datum == id)
                .map(|(_, f)| {
                    let (origin, normal) = frame(f);
                    (origin, normal, normal)
                })?,
            PlaneCandidate::Face(pick) => {
                let face = mesh.faces.iter().find(|f| f.name == pick.name)?;
                let corners = mesh.mesh.indices[face.start..face.start + face.count]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|t| t.map(|i| mesh.mesh.vertices[i as usize].pos));
                let mut origin = None;
                let mut normal = Vec3::ZERO;
                for [a, b, c] in corners {
                    origin.get_or_insert(a);
                    normal += (b - a).cross(c - a);
                }
                let normal = normal.try_normalize()?;
                (origin?, normal, -normal)
            }
        };
        let facing = if normal.dot(self.eye - origin) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let sign = if self.flip { -facing } else { facing };
        #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
        let point = origin + direction * self.offset as f32;
        Some(ClipPlane {
            normal: normal * sign,
            distance: normal.dot(point) * sign,
        })
    }
}
