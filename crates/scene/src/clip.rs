//! Planes that hide what lies on one side of them, the section views and a sketch's slice.

use glam::Vec3;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::section_view::{SectionPlane, SectionView};

/// How many planes cut the view at once, the first shown sections.
pub const MAX_CLIP_PLANES: usize = 6;

/// A world plane keeping the points with `normal.dot(p) <= distance`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClipPlane {
    pub normal: Vec3,
    pub distance: f32,
}

/// How far past a sketch plane its slice keeps geometry, so the sketch itself stays visible.
const SLICE_TOLERANCE: f32 = 1e-3;

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn vec(v: nalgebra::Vector3<f64>) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

/// The most rounding a point on a plane is given, less than [`SLICE_TOLERANCE`] so a slice never
/// passes for its sketch plane.
const MAX_SLACK: f32 = 5e-4;

impl ClipPlane {
    /// How far off the plane the rounding of `f32` positions may leave a point on it at `p`.
    // Keep equal to `plane_slack` in `shader.wgsl`, `stroke.wgsl` and `trace.wgsl`.
    fn slack(&self, p: Vec3) -> f32 {
        let reach = self.distance.abs() + self.normal.abs().dot(p.abs());
        1e-6_f32.mul_add(reach, 1e-4).min(MAX_SLACK)
    }

    /// How far beyond the plane `p` lies, negative where it is kept and 0 for a point on it.
    #[must_use]
    #[inline]
    pub fn side(&self, p: Vec3) -> f32 {
        let side = self.normal.dot(p) - self.distance;
        if side.abs() <= self.slack(p) {
            0.0
        } else {
            side
        }
    }

    #[must_use]
    #[inline]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.side(p) <= 0.0
    }

    /// 1 for a face along the plane whose body lies on the kept side, `outward` being the way out
    /// of the body, -1 for one whose body lies beyond and about 0 for a face across the plane.
    #[inline]
    fn facing(&self, outward: Vec3) -> f32 {
        self.normal.dot(outward.normalize_or_zero())
    }

    /// Cuts away what lies on the side a sketch plane's normal faces.
    #[must_use]
    pub fn slice(frame: &ResolvedFrame) -> Self {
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
    /// The plane is the sketch plane, whose cut face draws as a light slab.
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
    #[inline]
    pub fn planes(&self) -> &[ClipPlane] {
        &self.planes[..self.count]
    }

    #[must_use]
    #[inline]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.planes().iter().all(|plane| plane.keeps(p))
    }

    /// Whether `p`, which every plane keeps, lies on one of them, where a cap ends.
    #[must_use]
    pub fn cuts_at(&self, p: Vec3) -> bool {
        self.planes()
            .iter()
            .any(|plane| plane.distance - plane.normal.dot(p) <= 2.0 * SLICE_TOLERANCE)
    }

    /// Whether `p` on a face shows, `outward` being the way out of the face's body. A face lying
    /// on a plane goes with its body, so of two bodies touching there only the kept one's shows.
    #[must_use]
    #[inline]
    pub fn keeps_face(&self, p: Vec3, outward: Vec3) -> bool {
        self.planes().iter().all(|plane| {
            let side = plane.side(p);
            side < 0.0 || (side == 0.0 && plane.facing(outward) > -0.5)
        })
    }

    /// Whether some of the triangle `corners`, `outward` being the way out of its body, reaches
    /// what each plane keeps. One that only touches a plane from beyond does not.
    #[must_use]
    pub fn reaches(&self, corners: [Vec3; 3], outward: Vec3) -> bool {
        self.planes().iter().all(|plane| {
            let sides = corners.map(|p| plane.side(p));
            sides.iter().any(|side| *side < 0.0)
                || (sides.iter().all(|side| *side == 0.0) && plane.facing(outward) > 0.5)
        })
    }

    /// Whether the segment between `ends` lies on one of the planes.
    #[must_use]
    pub fn touches(&self, ends: [Vec3; 2]) -> bool {
        self.planes()
            .iter()
            .any(|plane| ends.iter().all(|p| plane.side(*p) == 0.0))
    }
}

/// The clip plane of `section`, `None` when its datum or face is not in `mesh`.
#[must_use]
pub fn section_clip(section: &SectionView, mesh: &RichMesh) -> Option<ClipPlane> {
    let frame = |frame: &ResolvedFrame| (vec(frame.origin.coords), vec(frame.normal));
    let (origin, normal, direction) = match &section.plane {
        SectionPlane::World(plane) => {
            let (origin, normal) = frame(&ResolvedFrame::world(*plane));
            (origin, normal, normal)
        }
        SectionPlane::Datum(id) => mesh
            .datum_frames
            .iter()
            .find(|(datum, _)| datum == id)
            .map(|(_, f)| {
                let (origin, normal) = frame(f);
                (origin, normal, normal)
            })?,
        SectionPlane::Face(name) => {
            let face = mesh
                .faces
                .iter()
                .find(|f| f.name == *name)
                .or_else(|| mesh.faces.iter().find(|f| f.name.untwins_to(name)))?;
            let corners = mesh.mesh.indices[face.start..face.start + face.count]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(|i| mesh.mesh.vertices[i as usize]));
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
    let eye = Vec3::from(section.eye);
    let facing = if normal.dot(eye - origin) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let sign = if section.flip { -facing } else { facing };
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let point = origin + direction * section.offset as f32;
    Some(ClipPlane {
        normal: normal * sign,
        distance: normal.dot(point) * sign,
    })
}
