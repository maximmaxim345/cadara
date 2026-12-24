//! Choosing an axis in the view: sketch lines, straight and circular edges,
//! faces with an axis, datum planes and axes and the origin axes.

use super::picking::{face_hit, pick_within, point_segment_distance, ray_triangle, screen_ray};
use super::plane_pick::{datum_axes, datum_quads, origin_half};
use super::sketch_picks::{line_hit, to_screen, VisibleSketch, CURVE_PICK_PX};
use super::state::{part_reference, ModelingViewportState, SceneBounds, SelectedPick};
use assembly_module::pattern::PatternAxis;
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{NameTag, SubshapeKind};
use uuid::Uuid;

/// Cursor distance in logical pixels within which a datum or origin axis takes a click.
const DRAWN_AXIS_PICK_PX: f32 = 8.0;

/// Something an axis field can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AxisCandidate {
    World(WorldAxis),
    Datum(Uuid),
    DatumAxis(Uuid),
    SketchLine {
        sketch: Uuid,
        entity: Uuid,
    },
    /// Boxed: a pick dwarfs the other variants.
    Edge(Box<SelectedPick>),
    Face(Box<SelectedPick>),
}

impl AxisCandidate {
    /// The axis a step stores for this candidate.
    #[must_use]
    pub fn reference(&self) -> AxisRef {
        match self {
            Self::World(axis) => AxisRef::World(*axis),
            Self::Datum(id) => AxisRef::Datum(*id),
            Self::DatumAxis(id) => AxisRef::DatumAxis(*id),
            Self::SketchLine { sketch, entity } => AxisRef::SketchLine {
                sketch: *sketch,
                entity: *entity,
            },
            Self::Edge(pick) => AxisRef::Edge(Box::new(pick.reference())),
            Self::Face(pick) => AxisRef::Face(Box::new(pick.reference())),
        }
    }

    /// The axis a pattern of placed parts stores for this candidate, in the names of the part it
    /// lies on. `None` when `built` lacks the part or it lies on none.
    #[must_use]
    pub fn pattern_axis(&self, built: &BuiltModel) -> Option<PatternAxis> {
        let on_part = |pick: &SelectedPick| {
            let (on, reference) = part_reference(pick, built)?;
            let part = built.occurrences.iter().find(|o| Some(o.id) == on)?;
            Some((part.id, Box::new(part.stored_reference(&reference))))
        };
        let (on, reference) = match self {
            Self::World(axis) => return Some(PatternAxis::world(*axis)),
            Self::Edge(pick) => {
                let (on, edge) = on_part(pick)?;
                (on, AxisRef::Edge(edge))
            }
            Self::Face(pick) => {
                let (on, face) = on_part(pick)?;
                (on, AxisRef::Face(face))
            }
            Self::Datum(_) | Self::DatumAxis(_) | Self::SketchLine { .. } => return None,
        };
        Some(PatternAxis {
            on: Some(on),
            reference,
            flip: false,
        })
    }
}

/// The origin axes offered while picking an axis, as their two ends, as long as the origin planes are wide.
#[must_use]
pub fn origin_axes(bounds: SceneBounds) -> [(WorldAxis, [glam::Vec3; 2]); 3] {
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let half = origin_half(bounds) as f32;
    [
        (WorldAxis::X, glam::Vec3::X),
        (WorldAxis::Y, glam::Vec3::Y),
        (WorldAxis::Z, glam::Vec3::Z),
    ]
    .map(|(axis, direction)| (axis, [-direction * half, direction * half]))
}

/// The axis candidate under the cursor: a sketch line, then a straight or
/// circular edge, then a datum or origin axis, then the nearest face with an axis or datum plane.
#[must_use]
pub fn axis_at(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    cursor: iced::Point,
    bounds: iced::Rectangle,
) -> Option<AxisCandidate> {
    let camera = &state.view.camera;
    if let Some((_, sketch, entity)) = line_hit(sketches, camera, cursor, bounds, CURVE_PICK_PX) {
        return Some(AxisCandidate::SketchLine { sketch, entity });
    }
    let clip = state.clip(mesh);
    let own = |name: &modeling_module::topo::name::TopoName| {
        state.inbox.axis_on_parts || name.tag != NameTag::Inserted
    };
    let to_pick = |hit: super::picking::PickHit| SelectedPick {
        name: hit.name,
        kind: hit.kind,
        fingerprint: hit.fingerprint,
        planar: hit.planar,
        adjacency: hit.adjacency,
    };
    if let Some(edge) = pick_within(mesh, camera, cursor, bounds, clip, state.edge_pick_radius())
        .filter(|h| h.kind == SubshapeKind::Edge && own(&h.name))
        .filter(|h| mesh.edges.iter().any(|e| e.name == h.name && e.axial))
    {
        return Some(AxisCandidate::Edge(Box::new(to_pick(edge))));
    }
    let at = glam::Vec2::new(cursor.x, cursor.y);
    // The first of two axes at one place wins, so a datum axis covers an origin axis.
    let drawn = datum_axes(mesh)
        .into_iter()
        .filter(|(id, _)| !state.view.hidden_datums.contains(id))
        .map(|(id, ends)| (AxisCandidate::DatumAxis(id), ends))
        .chain(
            origin_axes(state.view.scene_bounds)
                .map(|(axis, ends)| (AxisCandidate::World(axis), ends)),
        )
        .filter_map(|(axis, [a, b])| {
            let (a, b) = (to_screen(camera, bounds, a)?, to_screen(camera, bounds, b)?);
            Some((point_segment_distance(at, a, b).0, axis))
        })
        .filter(|(distance, _)| *distance <= DRAWN_AXIS_PICK_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, axis)) = drawn {
        return Some(axis);
    }
    let ray = screen_ray(camera, cursor, bounds);
    let datum = datum_quads(mesh)
        .into_iter()
        .filter(|(id, _)| !state.view.hidden_datums.contains(id))
        .filter_map(|(id, q)| {
            let t = ray_triangle(&ray, q[0], q[1], q[2])
                .or_else(|| ray_triangle(&ray, q[0], q[2], q[3]))?;
            Some((t, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match (face_hit(mesh, &ray, clip), datum) {
        (Some(face), datum) if datum.is_none_or(|(t, _)| face.t <= t) => {
            let axial =
                own(&face.name) && mesh.faces.iter().any(|f| f.name == face.name && f.axial);
            axial.then(|| AxisCandidate::Face(Box::new(to_pick(face))))
        }
        (_, datum) => datum.map(|(_, id)| AxisCandidate::Datum(id)),
    }
}
