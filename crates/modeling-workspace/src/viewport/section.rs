//! Section view: planes that hide the model on one side without changing it.

use super::rich_mesh::RichMesh;
use glam::Vec3;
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

impl ClipPlane {
    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.normal.dot(p) <= self.distance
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
    pub fn planes(&self) -> &[ClipPlane] {
        &self.planes[..self.count]
    }

    #[must_use]
    pub fn keeps(&self, p: Vec3) -> bool {
        self.planes().iter().all(|plane| plane.keeps(p))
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

/// Where the cut planes of `clip` meet the faces of `mesh`, and where two
/// cut planes meet inside the solid, as segments clipped to what the other planes keep.
#[must_use]
pub fn cut_outline(mesh: &RichMesh, clip: &Clip) -> Vec<[Vec3; 2]> {
    let planes = clip.planes();
    let sections: Vec<Vec<[Vec3; 2]>> = planes.iter().map(|p| cross_section(mesh, p)).collect();
    let others = |skip: &[usize]| {
        planes
            .iter()
            .enumerate()
            .filter(|(k, _)| !skip.contains(k))
            .map(|(_, p)| p)
            .collect::<Vec<_>>()
    };
    let mut segments = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        let others = others(&[i]);
        segments.extend(
            section
                .iter()
                .filter_map(|s| clipped(*s, others.iter().copied())),
        );
    }
    for i in 0..planes.len() {
        for j in i + 1..planes.len() {
            let others = others(&[i, j]);
            segments.extend(
                meeting_line(&planes[i], &planes[j], &sections[i])
                    .into_iter()
                    .filter_map(|s| clipped(s, others.iter().copied())),
            );
        }
    }
    segments
}

/// Where `plane` crosses the triangles of `mesh`, one segment per triangle.
fn cross_section(mesh: &RichMesh, plane: &ClipPlane) -> Vec<[Vec3; 2]> {
    let mut segments = Vec::new();
    for triangle in mesh.mesh.indices.as_chunks::<3>().0 {
        let corners = triangle.map(|v| mesh.mesh.vertices[v as usize].pos);
        let side = corners.map(|p| plane.normal.dot(p) - plane.distance);
        let mut crossings = (0..3).filter_map(|a| {
            let b = (a + 1) % 3;
            ((side[a] < 0.0) != (side[b] < 0.0)).then(|| {
                let t = side[a] / (side[a] - side[b]);
                corners[a].lerp(corners[b], t)
            })
        });
        if let (Some(a), Some(b)) = (crossings.next(), crossings.next()) {
            segments.push([a, b]);
        }
    }
    segments
}

/// The pieces of the line where `a` and `b` meet that lie inside the solid
/// whose cross-section on `a` is `section`, by counting its boundary crossings.
fn meeting_line(a: &ClipPlane, b: &ClipPlane, section: &[[Vec3; 2]]) -> Vec<[Vec3; 2]> {
    let direction = a.normal.cross(b.normal);
    let length = direction.length_squared();
    if length < 1e-8 {
        return Vec::new();
    }
    let along = a.normal.dot(b.normal);
    let origin = (a.normal * b.distance.mul_add(-along, a.distance)
        + b.normal * a.distance.mul_add(-along, b.distance))
        / along.mul_add(-along, 1.0);
    let direction = direction / length.sqrt();
    let across = a.normal.cross(direction);
    let mut stops: Vec<f32> = section
        .iter()
        .filter_map(|[p, q]| {
            let (dp, dq) = ((*p - origin).dot(across), (*q - origin).dot(across));
            ((dp >= 0.0) != (dq >= 0.0))
                .then(|| (p.lerp(*q, dp / (dp - dq)) - origin).dot(direction))
        })
        .collect();
    stops.sort_by(f32::total_cmp);
    stops
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[from, to]| [origin + direction * *from, origin + direction * *to])
        .collect()
}

/// The part of `segment` every one of `planes` keeps.
fn clipped<'a>(
    [a, b]: [Vec3; 2],
    planes: impl Iterator<Item = &'a ClipPlane>,
) -> Option<[Vec3; 2]> {
    let (mut start, mut end) = (0.0_f32, 1.0_f32);
    for plane in planes {
        let (da, db) = (
            plane.normal.dot(a) - plane.distance,
            plane.normal.dot(b) - plane.distance,
        );
        if da > 0.0 && db > 0.0 {
            return None;
        }
        if (da > 0.0) != (db > 0.0) {
            let t = da / (da - db);
            if da > 0.0 {
                start = start.max(t);
            } else {
                end = end.min(t);
            }
        }
    }
    (start < end).then(|| [a.lerp(b, start), a.lerp(b, end)])
}
