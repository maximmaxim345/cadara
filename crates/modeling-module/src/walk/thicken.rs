use super::delete_face::holds;
use super::edge_feature::crossing_pair;
use super::extrude::Turn;
use super::naming::insert_told_apart;
use super::{body_is_empty, WalkState};
use crate::operation::thicken::Thicken;
use crate::step_error::{Length, ProfileFeature, ThickenError};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom::Point;
use occara::shape::{
    Compound, Edge, Face, Shape, ShapeHistory, ShapeOperation, SurfaceType, Vertex,
};
use uuid::Uuid;

/// The share of the thickness that shows whether the faces can be thickened at all.
const TRIAL: f64 = 0.01;
/// The least thickness in mm, well above the 1e-4 the kernel takes for none.
const THINNEST: f64 = 1e-3;
/// How many points of a face are measured at most.
const MOST_POINTS: usize = 100;
/// Faces curved tighter than this radius in mm count as gone.
const NO_RADIUS: f64 = 1e-3;

impl WalkState<'_> {
    pub(super) fn apply_thicken(&mut self, step: Uuid, thicken: &Thicken) {
        if thicken.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, ThickenError::NoBody);
            return;
        }
        let (picked, unresolved) = self.names.resolve_each(&thicken.faces, Shape::as_face);
        if unresolved {
            self.lose_faces(step, &thicken.faces);
            self.fail(step, ThickenError::MissingFace);
            return;
        }
        let inward = thicken.thickness < 0.0;
        self.preview_moved_faces(step, &picked, if inward { -1.0 } else { 1.0 });
        // The walls of the other steps are checked also while the arrow of this one is dragged.
        let dragged = self.handle_drag && self.preview_step == Some(step);
        let mut pieces = Vec::new();
        for faces in connected(&self.body, &picked) {
            match thickened(&faces, thicken.thickness, !dragged) {
                Ok(made) => pieces.push((faces, made)),
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            }
        }
        let Some(parts) = self.named(step, &pieces) else {
            self.fail(step, ThickenError::Kernel);
            return;
        };
        let turn = if inward {
            Turn::SignedMode { flips: false }
        } else {
            Turn::Inside
        };
        self.merge_feature_tool(
            step,
            parts,
            thicken.mode,
            ProfileFeature::Thicken,
            Some(turn),
            None,
        );
    }

    /// The solid of each of `pieces`, faces with what the kernel made of them, its faces named after them.
    fn named(
        &self,
        step: Uuid,
        pieces: &[(Vec<Shape>, ShapeOperation)],
    ) -> Option<Vec<(Shape, NameRegistry)>> {
        let mut parts = Vec::new();
        let mut claims = Vec::new();
        for (index, (faces, operation)) in pieces.iter().enumerate() {
            let made = operation.shape().ok()?;
            let mut name = |tag: NameTag, parent: &Shape, face: Shape| {
                if let Some(parent) = self.names.name_of(parent) {
                    let name = TopoName {
                        step,
                        kind: SubshapeKind::Face,
                        tag,
                        parents: vec![parent.clone()],
                    };
                    claims.push((name, index, face));
                }
            };
            let mut kept = Vec::new();
            for face in faces {
                for base in operation.modified(face) {
                    name(NameTag::ThickenBase, face, base.clone());
                    kept.push(base);
                }
                for offset in operation.generated(face) {
                    name(NameTag::ThickenOffset, face, offset);
                }
            }
            let sides: Vec<Shape> = made
                .faces()
                .map(|face| Shape::from_face(&face))
                .filter(|face| !holds(&kept, face))
                .collect();
            for edge in borders(faces) {
                // The kernel's history lists no side face, but each keeps its border edge.
                let border = operation.modified(&edge);
                let side = sides
                    .iter()
                    .find(|side| border.iter().any(|edge| has_edge(side, edge)));
                if let Some(side) = side {
                    name(NameTag::ThickenSide, &edge, side.clone());
                }
            }
            parts.push((made, NameRegistry::default()));
        }
        // Pieces of a face a later step cut apart share its name, so the names of all solids are compared.
        let owners: Vec<usize> = claims.iter().map(|(_, index, _)| *index).collect();
        let claims: Vec<(TopoName, (), Shape)> = claims
            .into_iter()
            .map(|(name, _, face)| (name, (), face))
            .collect();
        let mut names = NameRegistry::default();
        insert_told_apart(&mut names, &claims);
        for (index, (_, (), face)) in owners.into_iter().zip(&claims) {
            if let Some(name) = names.name_of(face) {
                parts[index].1.insert(name.clone(), face.clone());
            }
        }
        Some(parts)
    }
}

fn has_edge(face: &Shape, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

/// The faces of `body` among `picked`, those that share edges together.
fn connected(body: &Shape, picked: &[Face]) -> Vec<Vec<Shape>> {
    let mut groups: Vec<Vec<Shape>> = Vec::new();
    let faces = body.faces().map(|face| Shape::from_face(&face));
    for face in faces.filter(|face| picked.iter().any(|p| Shape::from_face(p).is_same(face))) {
        let edges: Vec<Shape> = face.edges().map(|e| Shape::from_edge(&e)).collect();
        let meets = |group: &Vec<Shape>| {
            group
                .iter()
                .any(|other| edges.iter().any(|edge| has_edge(other, edge)))
        };
        let (met, apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(meets);
        groups = apart;
        groups.push(met.into_iter().flatten().chain([face]).collect());
    }
    groups
}

/// The edges only one of `faces` has, without the seams of round ones.
fn borders(faces: &[Shape]) -> Vec<Shape> {
    let edges = |shape: &Shape| -> Vec<Edge> { shape.edges().collect() };
    faces
        .iter()
        .enumerate()
        .filter_map(|(index, shape)| Some((index, shape, shape.as_face()?)))
        .flat_map(|(index, shape, face)| {
            edges(shape)
                .into_iter()
                .filter(move |edge| !face.is_seam(edge))
                .map(move |edge| (index, Shape::from_edge(&edge)))
        })
        .filter(|(index, edge)| {
            (faces.iter().enumerate()).all(|(other, face)| other == *index || !has_edge(face, edge))
        })
        .map(|(_, edge)| edge)
        .collect()
}

/// The solid between `faces` and their offset, or why there is none.
fn thickened(
    faces: &[Shape],
    thickness: f64,
    check_crossing: bool,
) -> Result<ShapeOperation, ThickenError> {
    if thickness.abs() < THINNEST {
        return Err(ThickenError::TooThin);
    }
    let picked: Vec<Face> = faces.iter().filter_map(Shape::as_face).collect();
    if picked.iter().any(ends_in_point) {
        return Err(ThickenError::Tip);
    }
    let tightest = picked
        .iter()
        .filter_map(|face| face.tightest_radius(thickness > 0.0))
        .min_by(f64::total_cmp);
    if let Some(radius) = tightest.filter(|radius| radius - thickness.abs() < NO_RADIUS) {
        return Err(ThickenError::TooTight(Length::mm(radius)));
    }
    sound(faces, thickness, check_crossing).ok_or_else(|| {
        let trial = (thickness.abs() * TRIAL).max(THINNEST).copysign(thickness);
        if sound(faces, trial, false).is_some() {
            ThickenError::TooThick
        } else {
            ThickenError::Kernel
        }
    })
}

/// What the kernel makes of `faces`, `None` where it is broken, thinner than asked or crosses itself,
/// since the kernel hands out such solids as sound ones.
fn sound(faces: &[Shape], thickness: f64, check_crossing: bool) -> Option<ShapeOperation> {
    let operation = Shape::thicken_op(faces, thickness);
    let made = operation.shape().ok()?;
    // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
    let whole = made.solids().len() == 1
        && made.volume() > 0.0
        && made.shells_are_closed()
        && made.is_valid();
    if !whole {
        return None;
    }
    let all: Vec<Shape> = made.faces().map(|f| Shape::from_face(&f)).collect();
    let one = |shapes: Vec<Shape>| <[Shape; 1]>::try_from(shapes).ok().map(|[shape]| shape);
    let mut base = Compound::builder();
    let mut offsets = Vec::new();
    for face in faces {
        let kept = one(operation.modified(face)).filter(|kept| holds(&all, kept))?;
        offsets.push(one(operation.generated(face)).filter(|offset| holds(&all, offset))?);
        base.add(&kept);
    }
    let base = base.build();
    if !(offsets.iter()).all(|offset| keeps_away(&base, offset, thickness.abs())) {
        return None;
    }
    if check_crossing && crossing_pair(&offsets, &all).is_some() {
        return None;
    }
    Some(operation)
}

/// Whether no point of the mesh of `offset` lies nearer to `faces` than `thickness`, as those of a face folded over itself do.
fn keeps_away(faces: &Shape, offset: &Shape, thickness: f64) -> bool {
    let Some((low, high)) = offset.enclosing_box() else {
        return false;
    };
    let size = (0..3).map(|i| high[i] - low[i]).fold(0.0, f64::max);
    let Ok(mesh) = offset.mesh_mapped(size * 0.01) else {
        return false;
    };
    // The kernel builds offsets to 1e-4.
    let least = thickness.mul_add(0.99, -1e-3);
    let points = mesh.vertices();
    points
        .iter()
        .step_by(points.len().div_ceil(MOST_POINTS).max(1))
        .all(|&[x, y, z]| {
            Shape::from_vertex(&Vertex::from_point(&Point::new(x, y, z)))
                .distance(faces)
                .is_none_or(|d| d.value >= least)
        })
}

/// Whether `face` is a cone reaching its tip, which the kernel offsets into a solid of endless size.
pub fn ends_in_point(face: &Face) -> bool {
    matches!(face.surface_type(), Some(SurfaceType::Cone { .. }))
        && face
            .edges()
            .any(|edge| edge.length().is_none_or(|length| length < 1e-9))
}
