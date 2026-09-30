//! Section view: a plane that hides the model on one side without changing it.

use super::plane_pick::PlaneCandidate;
use super::scene_nodes::RichMesh;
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

/// A world plane keeping the points with `normal.dot(p) <= distance`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipPlane {
    pub normal: Vec3,
    pub distance: f32,
}

impl ClipPlane {
    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.normal.dot(p) <= self.distance
    }
}

impl Section {
    /// The clip plane, `None` when the picked datum or face is not in `mesh`.
    #[must_use]
    pub fn clip(&self, mesh: &RichMesh) -> Option<ClipPlane> {
        let frame = |frame: &ResolvedFrame| {
            #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
            let vec = |v: [f64; 3]| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
            (vec(frame.origin), vec(frame.normal))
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
                let face = mesh
                    .faces
                    .iter()
                    .find(|f| f.name == pick.name && f.fingerprint == pick.fingerprint)?;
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
