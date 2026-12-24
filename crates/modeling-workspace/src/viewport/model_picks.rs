use modeling_module::topo::name::{NameTag, SubshapeKind, TopoName};
use std::collections::HashSet;
use uuid::Uuid;

use super::shared::Shared;
use super::{
    outbox::ViewRequest,
    pick_list::PickCandidate,
    picking::{
        edge_beside, face_hit, near_edges, pick_within, point_segment_distance, point_visible,
        screen_ray, PickHit, OVERLAP_PX,
    },
    point_pick::{point_at, points_of_face},
    round_edges,
    sketch_picks::{
        curve_hit, near_cursor, point_hit, region_hit, to_screen, VisibleSketch, CURVE_PICK_PX,
        PLAIN_CURVE_PICK_PX,
    },
    state::{ModelingViewportState, PickMode, PointPick, SelectedPick, SnapPick},
    value_handle::pattern_handle_at,
};
use model_mesh::rich_mesh::{Cylinder, PickableEdge, PickableFace, RichMesh};
use model_mesh::snap::{SnapKind, SnapPoint};

/// Cursor distance in logical pixels within which a snap marker fills.
const SNAP_MARKER_PX: f32 = 16.0;

/// The model pick under the cursor that the pick mode accepts, regions
/// winning over faces they are not behind.
pub(super) enum ModelHit {
    Pick(PickHit),
    /// A face clicked in an edge field, standing for the edges bounding it.
    FaceEdges(PickHit, Vec<SelectedPick>),
    Region(Uuid, modeling_module::profile::RegionRef),
    Curve(Uuid, Uuid),
    Point(PointPick),
    /// A snap, with what the hover lights for it.
    Snap(Box<SnapPick>, Option<TopoName>),
    /// A shown datum plane where nothing of the model or a sketch lies under the cursor.
    Datum(Uuid),
}

#[allow(clippy::too_many_lines)]
pub(super) fn model_hit(
    state: &ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<ModelHit> {
    let camera = &state.view.camera;
    let clip = state.clip(mesh);
    let topo = || {
        pick_within(
            mesh,
            camera,
            position,
            bounds,
            clip,
            state.edge_pick_radius(),
        )
    };
    let hit = match state.inbox.pick_mode {
        PickMode::Off
        | PickMode::Plane
        | PickMode::PlanesOrFaces
        | PickMode::Axis
        | PickMode::Calibrate => None,
        // An arrow in front of a part takes the press.
        PickMode::Parts => {
            let grab = state.grab_px(state.view.pointer_touch);
            return pattern_handle_at(state, bounds, position, grab)
                .is_none()
                .then(topo)
                .flatten()
                .filter(|hit| hit.name.tag == NameTag::Inserted)
                .map(ModelHit::Pick);
        }
        // Only edges compete, a face stands for its edges where no edge is near.
        PickMode::Edges => near_edges(
            mesh,
            camera,
            position,
            bounds,
            clip,
            state.edge_pick_radius(),
        )
        .into_iter()
        .next()
        .map(|edge| ModelHit::Pick(edge.hit))
        .or_else(|| {
            let hit = face_hit(mesh, &screen_ray(camera, position, bounds), clip)?;
            let edges = face_edges(mesh, &hit)?;
            Some(ModelHit::FaceEdges(hit, edges))
        }),
        // Only faces compete, and off the model a circular edge stands for its curved face.
        PickMode::Faces | PickMode::FacesOrDatums => match topo() {
            Some(edge) if edge.kind == SubshapeKind::Edge => {
                face_hit(mesh, &screen_ray(camera, position, bounds), clip).or_else(|| {
                    mesh.edges
                        .iter()
                        .find(|e| e.name == edge.name && e.fingerprint == edge.fingerprint)
                        .filter(|e| e.snaps.iter().any(|s| s.kind == SnapKind::CircleCenter))?;
                    mesh.faces
                        .iter()
                        .find(|f| !f.planar && f.edges.contains(&edge.name))
                        .map(|face| super::picking::PickHit {
                            name: face.name.clone(),
                            kind: SubshapeKind::Face,
                            fingerprint: face.fingerprint,
                            planar: false,
                            adjacency: face.adjacency.clone(),
                            t: edge.t,
                        })
                })
            }
            hit => hit,
        }
        .map(ModelHit::Pick)
        .or_else(|| {
            (state.inbox.pick_mode == PickMode::FacesOrDatums)
                .then(|| datum_hit(state, mesh, position, bounds))
                .flatten()
        }),
        PickMode::Regions => region_hit(sketches, camera, position, bounds)
            .map(|(_, sketch, region)| ModelHit::Region(sketch, region)),
        PickMode::Curves => curve_hit(sketches, camera, position, bounds, CURVE_PICK_PX)
            .map(|(_, sketch, entity)| ModelHit::Curve(sketch, entity)),
        // The nearer of the two on screen, the curve where it is drawn over an edge.
        PickMode::CurvesAndEdges => {
            let radius = state.edge_pick_radius();
            let edge = near_edges(mesh, camera, position, bounds, clip, radius)
                .into_iter()
                .find(|edge| edge.hit.name.tag != NameTag::Inserted);
            let radius = edge.as_ref().map_or(CURVE_PICK_PX, |edge| {
                CURVE_PICK_PX.min(edge.distance + OVERLAP_PX)
            });
            curve_hit(sketches, camera, position, bounds, radius)
                .map(|(_, sketch, entity)| ModelHit::Curve(sketch, entity))
                .or_else(|| edge.map(|edge| ModelHit::Pick(edge.hit)))
        }
        PickMode::Points => {
            if let Some((sketch, point)) = point_hit(sketches, camera, position, bounds) {
                return Some(ModelHit::Point(PointPick::Sketch { sketch, point }));
            }
            let ray = screen_ray(camera, position, bounds);
            let under = face_hit(mesh, &ray, clip);
            let radius = state.edge_pick_radius();
            // A curved face takes no hole, so an edge beside it keeps its whole zone.
            let flat = under.as_ref().filter(|hit| hit.planar);
            edge_beside(mesh, camera, position, bounds, clip, radius, flat)
                .and_then(|edge| round_edges::center_of(mesh, edge, flat, radius))
                .or_else(|| {
                    let hit = under.filter(|h| h.planar)?;
                    let at = ray.origin + ray.dir * hit.t;
                    Some(PointPick::Face {
                        at: at.as_dvec3().to_array(),
                        face: Box::new(selected_pick(hit)),
                        round: None,
                    })
                })
                .map(ModelHit::Point)
        }
        PickMode::ExactPoints => point_at(state, sketches, mesh, position, bounds)
            .map(|candidate| ModelHit::Point(candidate.pick)),
        PickMode::Corners => corner_at(state, mesh, position, bounds)
            .map(|corner| ModelHit::Snap(Box::new(corner), None)),
        PickMode::Snaps => {
            // Joints place instances, so snaps skip the filter below.
            let near = |at: glam::Vec3| {
                to_screen(camera, bounds, at).map_or(f32::INFINITY, |p| {
                    p.distance(glam::Vec2::new(position.x, position.y))
                })
            };
            let face = snap_face(state, mesh, position, bounds)?;
            let radius = state.edge_pick_radius();
            return snap_at(mesh, &face, camera, position, bounds, radius, near).map(|snap| {
                ModelHit::Snap(Box::new(snap), face.lit.then(|| face.face.name.clone()))
            });
        }
        PickMode::Measure => {
            let Some(hit) = topo() else {
                return datum_hit(state, mesh, position, bounds);
            };
            let near = |at: glam::Vec3| {
                to_screen(camera, bounds, at).map_or(f32::INFINITY, |p| {
                    p.distance(glam::Vec2::new(position.x, position.y))
                })
            };
            let ray = screen_ray(camera, position, bounds);
            let under = face_hit(mesh, &ray, clip);
            return Some(
                snap_of(mesh, &hit, under.as_ref(), ray.dir, near)
                    // A click on an edge's middle or a flat face measures the edge or face.
                    .filter(|snap| {
                        !matches!(
                            snap.point.kind,
                            SnapKind::EdgeMidpoint | SnapKind::FaceCenter
                        ) && near(snap.point.at) <= SNAP_MARKER_PX
                    })
                    .map_or(ModelHit::Pick(hit), |snap| {
                        let lit = snap.pick.name.clone();
                        ModelHit::Snap(Box::new(snap), Some(lit))
                    }),
            );
        }
        PickMode::Normal | PickMode::Profiles => {
            let profiles = state.inbox.pick_mode == PickMode::Profiles;
            let hit = topo();
            // Profiles take faces only, so an edge under the cursor yields its face.
            let hit = if profiles {
                hit.filter(|h| h.kind == SubshapeKind::Face)
                    .or_else(|| face_hit(mesh, &screen_ray(camera, position, bounds), clip))
            } else {
                hit
            };
            // The nearest curve or region wins unless a face is in front of
            // it, which only sketches drawn through the model ignore.
            let wins = |t: f32, sketch: Uuid| {
                hit.as_ref().is_none_or(|h| {
                    h.kind == SubshapeKind::Face
                        && (state.sees_through(sketch) || t <= 1e-3f32.mul_add(h.t.max(1.0), h.t))
                })
            };
            let through = || sketches.iter().filter(|s| state.sees_through(s.step_id));
            // Profiles take regions only, a curve right under the cursor wins over the regions it bounds.
            let curve = || {
                curve_hit(sketches, camera, position, bounds, PLAIN_CURVE_PICK_PX)
                    .filter(|(t, sketch, _)| wins(*t, *sketch))
                    .or_else(|| {
                        curve_hit(through(), camera, position, bounds, PLAIN_CURVE_PICK_PX)
                            .filter(|(t, sketch, _)| wins(*t, *sketch))
                    })
            };
            let region = || {
                region_hit(sketches, camera, position, bounds)
                    .filter(|(t, sketch, _)| wins(*t, *sketch))
                    .or_else(|| {
                        region_hit(through(), camera, position, bounds)
                            .filter(|(t, sketch, _)| wins(*t, *sketch))
                    })
            };
            if let Some((_, sketch, entity)) = (!profiles).then(curve).flatten() {
                Some(ModelHit::Curve(sketch, entity))
            } else if let Some((_, sketch, region)) = region() {
                Some(ModelHit::Region(sketch, region))
            } else if let Some(hit) = hit {
                (!profiles || hit.planar).then_some(ModelHit::Pick(hit))
            } else if profiles {
                None
            } else {
                datum_hit(state, mesh, position, bounds)
            }
        }
    };
    // Features only take the own body, so instances block picks without being
    // picked, except in plain selection where a picked instance can be moved.
    if state.inbox.pick_mode == PickMode::Normal && state.view.last_active_sketch.is_none() {
        return hit;
    }
    hit.filter(|hit| match hit {
        ModelHit::Pick(pick) => pick.name.tag != NameTag::Inserted,
        ModelHit::FaceEdges(face, _) => face.name.tag != NameTag::Inserted,
        ModelHit::Point(PointPick::Face { face, .. }) => face.name.tag != NameTag::Inserted,
        _ => true,
    })
}

/// The nearest shown datum under the cursor, which takes a click only where the model leaves it free.
fn datum_hit(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<ModelHit> {
    super::plane_pick::datums_at(state, mesh, position, bounds)
        .first()
        .map(|id| ModelHit::Datum(*id))
}

/// The face a joint pick takes its snaps from, and whether the hover lights it.
struct SnapFace<'m> {
    face: &'m PickableFace,
    lit: bool,
}

/// Screen distance past the nearest edge at which a pick off the model looks for the face
/// the view shows there.
const ACROSS_PX: f32 = 3.0;

/// The face under the cursor, else, off the model, the face the view shows just across the
/// nearest edge, else, unlit, the edge's face facing the camera most. Faces of
/// [`Inbox::snaps_skip`](crate::viewport::state::Inbox::snaps_skip) take no pick.
fn snap_face<'m>(
    state: &ModelingViewportState,
    mesh: &'m RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<SnapFace<'m>> {
    let (camera, clip) = (&state.view.camera, state.clip(mesh));
    let face_at = |at: iced::Point| {
        let hit = face_hit(mesh, &screen_ray(camera, at, bounds), clip)?;
        mesh.faces
            .iter()
            .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)
    };
    let skipped = |face: &PickableFace| {
        face.name.tag == NameTag::Inserted && state.inbox.snaps_skip == Some(face.name.step)
    };
    let found = if let Some(face) = face_at(position) {
        SnapFace { face, lit: true }
    } else {
        let near = near_edges(
            mesh,
            camera,
            position,
            bounds,
            clip,
            state.edge_pick_radius(),
        )
        .into_iter()
        .next()?;
        let edge = mesh
            .edges
            .iter()
            .find(|e| e.name == near.hit.name && e.fingerprint == near.hit.fingerprint)?;
        let past = near.toward * ((near.distance + ACROSS_PX) / near.distance.max(1e-3));
        let shown = (near.distance > 0.0)
            .then(|| face_at(iced::Point::new(position.x + past.x, position.y + past.y)))
            .flatten()
            .filter(|face| face.edges.contains(&edge.name));
        match shown {
            Some(face) => SnapFace { face, lit: true },
            None => SnapFace {
                face: edge_face(mesh, edge, None, screen_ray(camera, position, bounds).dir)?,
                lit: false,
            },
        }
    };
    (!skipped(found.face)).then_some(found)
}

/// The snap a joint pick takes on `face`: on a flat face the nearest of its snaps within
/// [`SNAP_MARKER_PX`], else the center of its circular edge within `radius`, else its center,
/// on a cylinder or cone the center of the rim [`rim_snap`] finds, else its axis, on another
/// curved face the nearest of its snaps.
fn snap_at(
    mesh: &RichMesh,
    face: &SnapFace<'_>,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
    near: impl Fn(glam::Vec3) -> f32,
) -> Option<SnapPick> {
    let face = face.face;
    let snaps = joint_snaps(mesh, face);
    // A face center that gives way to a circle center leaves that circle center as the face's own.
    let own = || {
        snaps
            .iter()
            .find(|s| s.pick.name == face.name)
            .or_else(|| {
                let center = face.snap?.at;
                snaps
                    .iter()
                    .filter(|s| s.point.kind == SnapKind::CircleCenter)
                    .min_by(|a, b| {
                        a.point
                            .at
                            .distance(center)
                            .total_cmp(&b.point.at.distance(center))
                    })
            })
            .cloned()
    };
    if !face.planar && face.snap.is_some() {
        return rim_snap(mesh, face, camera, position, bounds).or_else(own);
    }
    let nearest = snaps
        .iter()
        .min_by(|a, b| near(a.point.at).total_cmp(&near(b.point.at)))
        .cloned();
    let rim = || {
        if !face.planar {
            return None;
        }
        let on = face_pick(face);
        rims(mesh, face, Some(&on), camera, position, bounds)
            .into_iter()
            .next()
            .filter(|(distance, _)| *distance <= radius)
            .map(|(_, center)| cylinder_end(mesh, &center, None).unwrap_or(center))
    };
    // A hole's center is its cylinder's end, unless another circle shares that center.
    let hole_end = |snap: SnapPick| {
        let shared = snaps
            .iter()
            .filter(|s| s.point.kind == SnapKind::CircleCenter)
            .any(|s| s.pick.name != snap.pick.name && s.point.at.distance(snap.point.at) < 1e-6);
        let end = (face.planar && !shared)
            .then(|| cylinder_end(mesh, &snap, None))
            .flatten();
        end.unwrap_or(snap)
    };
    nearest
        .clone()
        .filter(|s| !face.planar || near(s.point.at) <= SNAP_MARKER_PX)
        .map(hole_end)
        .or_else(rim)
        .or_else(own)
        .or(nearest)
}

/// The center of the rim of a curved face whose edge lies nearest the cursor on screen,
/// while the cursor is within [`SNAP_MARKER_PX`] of it or in the third of the face next to it.
/// A cylinder offers its end there instead.
fn rim_snap(
    mesh: &RichMesh,
    face: &PickableFace,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<SnapPick> {
    let rims = rims(mesh, face, None, camera, position, bounds);
    let (nearest, center) = rims.first()?;
    let third = rims.get(1).map_or(0.0, |(next, _)| (nearest + next) / 3.0);
    (*nearest <= SNAP_MARKER_PX.max(third)).then(|| {
        face.cylinder
            .is_some()
            .then(|| cylinder_end(mesh, center, Some(face)))
            .flatten()
            .unwrap_or_else(|| center.clone())
    })
}

/// The end of the cylinder whose closed rim `rim` is the center of, picked from the cylinder
/// `on`, else from a flat face, which offers only a hole's end. `None` when no cylinder or
/// several have that rim.
fn cylinder_end(mesh: &RichMesh, rim: &SnapPick, on: Option<&PickableFace>) -> Option<SnapPick> {
    let edge = mesh
        .edges
        .iter()
        .find(|e| e.name == rim.pick.name && e.fingerprint == rim.pick.fingerprint)?;
    let closed = !edge
        .snaps
        .iter()
        .any(|s| matches!(s.kind, SnapKind::EdgeEnd(_)));
    if rim.point.kind != SnapKind::CircleCenter || !closed {
        return None;
    }
    let mut cylinders = mesh
        .faces
        .iter()
        .filter(|f| f.cylinder.is_some() && f.edges.contains(&edge.name));
    let cylinder = cylinders.next()?;
    let only = cylinders.next().is_none()
        && on.map_or_else(
            || cylinder.cylinder == Some(Cylinder::Hole),
            |on| on.name == cylinder.name,
        );
    only.then(|| SnapPick {
        pick: rim.pick.clone(),
        point: SnapPoint {
            kind: SnapKind::CylinderEnd,
            at: rim.point.at,
        },
        on: Some(face_pick(cylinder)),
    })
}

/// The centers of the circular edges of `face`, picked from `on`, nearest the cursor on screen
/// first, with their distance from it.
fn rims(
    mesh: &RichMesh,
    face: &PickableFace,
    on: Option<&SelectedPick>,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<(f32, SnapPick)> {
    let cursor = glam::Vec2::new(position.x, position.y);
    let mut rims: Vec<(f32, SnapPick)> = mesh
        .edges
        .iter()
        .filter(|e| face.edges.contains(&e.name))
        .filter_map(|edge| {
            let center = edge_snaps_of(edge, on)
                .into_iter()
                .find(|s| s.point.kind == SnapKind::CircleCenter)?;
            let points: Vec<glam::Vec2> = edge
                .polyline
                .iter()
                .filter_map(|&p| to_screen(camera, bounds, p))
                .collect();
            let distance = points
                .windows(2)
                .map(|w| point_segment_distance(cursor, w[0], w[1]).0)
                .reduce(f32::min)?;
            Some((distance, center))
        })
        .collect();
    rims.sort_by(|a, b| a.0.total_cmp(&b.0));
    rims
}

/// The snap of the picked edge nearest the cursor, as `near` measures it,
/// or the end or circle center of the picked face's edges nearest it. `under`
/// is the face under the cursor and `view` the direction the cursor looks
/// along. The ends of curved edges stay out, so a click near them measures the edge.
fn snap_of(
    mesh: &RichMesh,
    hit: &super::picking::PickHit,
    under: Option<&super::picking::PickHit>,
    view: glam::Vec3,
    near: impl Fn(glam::Vec3) -> f32,
) -> Option<SnapPick> {
    let curved_end = |snap: &SnapPick| {
        matches!(snap.point.kind, SnapKind::EdgeEnd(_))
            && mesh.edges.iter().any(|e| {
                e.name == snap.pick.name
                    && !e.snaps.iter().any(|s| s.kind == SnapKind::EdgeMidpoint)
            })
    };
    let nearest = |snaps: Vec<SnapPick>| {
        snaps
            .into_iter()
            .filter(|s| !curved_end(s))
            .min_by(|a, b| near(a.point.at).total_cmp(&near(b.point.at)))
    };
    if hit.kind == SubshapeKind::Edge {
        let edge = mesh
            .edges
            .iter()
            .find(|e| e.name == hit.name && e.fingerprint == hit.fingerprint)?;
        let on = edge_face(mesh, edge, under, view).map(face_pick);
        return nearest(edge_snaps_of(edge, on.as_ref()));
    }
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    let mut snaps = face_snaps(mesh, face);
    snaps.retain(|s| matches!(s.point.kind, SnapKind::EdgeEnd(_) | SnapKind::CircleCenter));
    nearest(snaps)
}

pub(super) fn face_pick(face: &PickableFace) -> SelectedPick {
    SelectedPick {
        name: face.name.clone(),
        kind: modeling_module::topo::name::SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: face.planar,
        adjacency: face.adjacency.clone(),
    }
}

/// The face an edge's snaps are picked from: the adjacent face under the
/// cursor, else the adjacent face facing the camera most.
fn edge_face<'m>(
    mesh: &'m RichMesh,
    edge: &PickableEdge,
    under: Option<&super::picking::PickHit>,
    view: glam::Vec3,
) -> Option<&'m PickableFace> {
    let adjacent = || mesh.faces.iter().filter(|f| f.edges.contains(&edge.name));
    if let Some(face) = adjacent()
        .find(|f| under.is_some_and(|u| u.name == f.name && u.fingerprint == f.fingerprint))
    {
        return Some(face);
    }
    let facing = |face: &PickableFace| {
        let on = face_pick(face);
        let frame = mesh.model.as_ref().and_then(|model| {
            // A circle center's frame ignores a curved face, so it can't tell the faces apart.
            let snaps = edge_snaps_of(edge, Some(&on));
            let snap = snaps
                .iter()
                .find(|s| s.point.kind != SnapKind::CircleCenter)
                .or_else(|| snaps.first())?;
            snap.frame(&model.0)
        });
        frame.map_or(f64::NEG_INFINITY, |frame| {
            -(frame * nalgebra::Vector3::z()).dot(&nalgebra::Vector3::new(
                f64::from(view.x),
                f64::from(view.y),
                f64::from(view.z),
            ))
        })
    };
    adjacent().max_by(|a, b| facing(a).total_cmp(&facing(b)))
}

/// The snaps a joint picks on `face`: those of [`face_snaps`], without the center of a flat face
/// that lies off its material, so a hole wins over the face around it.
fn joint_snaps(mesh: &RichMesh, face: &PickableFace) -> Vec<SnapPick> {
    let mut snaps = face_snaps(mesh, face);
    if face.planar {
        snaps.retain(|s| {
            s.point.kind != SnapKind::FaceCenter || on_material(mesh, face, s.point.at)
        });
    }
    snaps
}

/// Whether `at`, on the plane of the flat `face`, lies on one of its triangles.
fn on_material(mesh: &RichMesh, face: &PickableFace, at: glam::Vec3) -> bool {
    super::picking::face_triangles(mesh, face).any(|[a, b, c]| {
        let normal = (b - a).cross(c - a);
        let slack = -1e-9 * normal.length_squared();
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .all(|(from, to)| (to - from).cross(at - from).dot(normal) >= slack)
    })
}

/// Snaps a face offers: its own center or axis and its edges' snaps, only the circle
/// centers among those when the face is curved and has an axis.
fn face_snaps(mesh: &RichMesh, face: &PickableFace) -> Vec<SnapPick> {
    let pick = face_pick(face);
    let on = (face.planar || face.snap.is_none()).then(|| pick.clone());
    face.snap
        .map(|point| SnapPick {
            pick,
            point,
            on: None,
        })
        .into_iter()
        .chain(
            mesh.edges
                .iter()
                .filter(|e| face.edges.contains(&e.name))
                .flat_map(|e| edge_snaps_of(e, on.as_ref())),
        )
        .filter(|s| {
            face.planar
                || face.snap.is_none()
                || matches!(
                    s.point.kind,
                    SnapKind::CircleCenter | SnapKind::CylinderAxis
                )
        })
        .collect()
}

/// The corners `edge` of the own model ends at.
fn corners(edge: &PickableEdge) -> impl Iterator<Item = SnapPoint> + '_ {
    let own = edge.name.tag != NameTag::Inserted;
    edge.snaps
        .iter()
        .copied()
        .filter(move |point| own && matches!(point.kind, SnapKind::EdgeEnd(_)))
}

/// The corner of the own model nearest the cursor that nothing hides, within [`SNAP_MARKER_PX`].
fn corner_at(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<SnapPick> {
    let camera = &state.view.camera;
    let radius = SNAP_MARKER_PX.max(state.edge_pick_radius());
    let cursor = glam::Vec2::new(position.x, position.y);
    let mut near: Vec<(f32, &PickableEdge, SnapPoint)> = mesh
        .edges
        .iter()
        .flat_map(|edge| corners(edge).map(move |corner| (edge, corner)))
        .filter_map(|(edge, corner)| {
            let distance = to_screen(camera, bounds, corner.at)?.distance(cursor);
            (distance <= radius).then_some((distance, edge, corner))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Every edge that ends at a corner offers it, and what hides it takes a look at every triangle.
    near.dedup_by(|a, b| a.2.at == b.2.at);
    let clip = state.clip(mesh);
    let mut visible = near
        .into_iter()
        .filter(|(_, _, corner)| point_visible(mesh, camera, bounds, corner.at, clip));
    let first = visible.next()?;
    // Looking along an edge puts both its corners under the cursor.
    let reach = first.0 + 1.0;
    let depth = |corner: &SnapPoint| camera.front().dot(corner.at);
    std::iter::once(first)
        .chain(visible.take_while(|(distance, ..)| *distance <= reach))
        .min_by(|(_, _, a), (_, _, b)| depth(a).total_cmp(&depth(b)))
        .map(|(_, edge, point)| SnapPick {
            pick: edge_pick(edge),
            point,
            on: None,
        })
}

/// The corners of the own face under the cursor, which show where to click.
fn corners_of_face(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<glam::Vec3> {
    let ray = screen_ray(&state.view.camera, position, bounds);
    let Some(hit) = face_hit(mesh, &ray, state.clip(mesh)) else {
        return Vec::new();
    };
    mesh.faces
        .iter()
        .filter(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)
        .flat_map(|face| {
            let around: HashSet<&TopoName> = face.edges.iter().collect();
            mesh.edges
                .iter()
                .filter(move |e| around.contains(&e.name))
                .flat_map(corners)
        })
        .map(|corner| corner.at)
        .collect()
}

pub(super) fn edge_pick(edge: &PickableEdge) -> SelectedPick {
    SelectedPick {
        name: edge.name.clone(),
        kind: modeling_module::topo::name::SubshapeKind::Edge,
        fingerprint: edge.fingerprint,
        planar: true,
        adjacency: edge.adjacency.clone(),
    }
}

fn edge_snaps_of(edge: &PickableEdge, on: Option<&SelectedPick>) -> Vec<SnapPick> {
    edge.snaps
        .iter()
        .map(|&point| SnapPick {
            pick: edge_pick(edge),
            point,
            on: on.cloned(),
        })
        .collect()
}

/// The model edge or planar face the Project tool would project.
pub(super) fn project_hit(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<super::picking::PickHit> {
    let clip = state.clip(mesh);
    let radius = state.edge_pick_radius();
    pick_within(mesh, &state.view.camera, position, bounds, clip, radius).filter(|hit| hit.planar)
}

pub(super) fn selected_pick(hit: super::picking::PickHit) -> SelectedPick {
    SelectedPick {
        name: hit.name,
        kind: hit.kind,
        fingerprint: hit.fingerprint,
        planar: hit.planar,
        adjacency: hit.adjacency,
    }
}

/// Model-mode hover: what a click would pick right now.
pub(super) fn model_hover(
    state: &mut ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    position: iced::Point,
    bounds: iced::Rectangle,
) {
    state.view.hovered = None;
    state.view.hovered_piece = None;
    state.view.hovered_region = None;
    state.view.hovered_curve = None;
    state.view.hovered_snap = None;
    state.view.hovered_snap_pick = None;
    state.view.plane_hover = None;
    state.view.point_hover = None;
    state.view.snap_candidates = match state.inbox.pick_mode {
        PickMode::Snaps => snap_face(state, mesh, position, bounds).map_or_default(|found| {
            joint_snaps(mesh, found.face)
                .iter()
                .map(|s| s.point.at)
                .collect()
        }),
        PickMode::ExactPoints => points_of_face(state, mesh, position, bounds),
        PickMode::Corners => corners_of_face(state, mesh, position, bounds),
        _ => Vec::new(),
    };
    if state.inbox.pick_mode == PickMode::ExactPoints {
        state.view.point_hover = point_at(state, sketches, mesh, position, bounds);
        return;
    }
    match model_hit(state, sketches, mesh, position, bounds) {
        Some(ModelHit::Pick(hit)) => {
            state.view.hovered_piece = Some((hit.name.clone(), hit.fingerprint));
            state.view.hovered = Some(hit.name);
        }
        Some(ModelHit::FaceEdges(face, _)) => state.view.hovered = Some(face.name),
        Some(ModelHit::Region(sketch, region)) => {
            state.view.hovered_region = Some((sketch, region.boundary));
        }
        Some(ModelHit::Curve(sketch, entity)) => state.view.hovered_curve = Some((sketch, entity)),
        Some(ModelHit::Point(PointPick::Face { face, round, .. })) => {
            let lit = round.unwrap_or(face);
            state.view.hovered_piece = Some((lit.name.clone(), lit.fingerprint));
            state.view.hovered = Some(lit.name);
        }
        Some(ModelHit::Snap(snap, face)) => {
            state.view.hovered_snap_pick = Some((*snap).clone());
            let SnapPick { point, .. } = *snap;
            let near = to_screen(&state.view.camera, bounds, point.at).is_some_and(|p| {
                p.distance(glam::Vec2::new(position.x, position.y)) <= SNAP_MARKER_PX
            });
            state.view.hovered = face;
            state.view.hovered_snap = Some((point, near));
        }
        Some(ModelHit::Datum(id)) => {
            state.view.plane_hover = Some(super::plane_pick::PlaneCandidate::Datum(id));
        }
        Some(ModelHit::Point(PointPick::Sketch { .. } | PointPick::Model { .. })) | None => {}
    }
}

/// A stationary model-mode click toggles the pick under the cursor, and a
/// miss clears the selection outside a pick mode.
pub(super) fn toggle_model_pick(
    state: &mut ModelingViewportState,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let hit = model_hit(state, sketches, mesh, state.view.cursor_position, bounds);
    let adding = state.view.modifiers.shift() || state.view.modifiers.command();
    if state.inbox.pick_mode == PickMode::Normal && !adding {
        state.outbox.replace(ViewRequest::SelectionReplaced);
    }
    apply_model_hit(state, hit, bounds);
}

/// The edges face `hit` stands for in an edge field: its sharp ones, else all of them.
pub(super) fn face_edges(mesh: &RichMesh, hit: &PickHit) -> Option<Vec<SelectedPick>> {
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    let around: Vec<&PickableEdge> = mesh
        .edges
        .iter()
        .filter(|e| face.edges.contains(&e.name))
        .collect();
    let sharp = around.iter().any(|e| !e.smooth);
    let edges: Vec<SelectedPick> = around
        .into_iter()
        .filter(|e| !(sharp && e.smooth))
        .map(edge_pick)
        .collect();
    (!edges.is_empty()).then_some(edges)
}

/// Picks a pick list entry like a click on it.
pub(super) fn apply_candidate(
    state: &mut ModelingViewportState,
    candidate: PickCandidate,
    bounds: iced::Rectangle,
) {
    let hit = match candidate {
        PickCandidate::Pick(hit) => ModelHit::Pick(hit),
        PickCandidate::FaceEdges(face, edges) => ModelHit::FaceEdges(face, edges),
        PickCandidate::Region(sketch, region) => ModelHit::Region(sketch, region),
        PickCandidate::Curve(sketch, entity) => ModelHit::Curve(sketch, entity),
        PickCandidate::Plane(super::plane_pick::PlaneCandidate::Datum(id))
            if matches!(
                state.inbox.pick_mode,
                PickMode::Normal | PickMode::Measure | PickMode::FacesOrDatums
            ) =>
        {
            ModelHit::Datum(id)
        }
        PickCandidate::Plane(plane) => {
            state.outbox.replace(ViewRequest::PlanePicked(plane));
            return;
        }
        PickCandidate::Body(face) if state.inbox.pick_mode == PickMode::Measure => {
            let body = state
                .view
                .model
                .as_ref()
                .and_then(|model| Some(model.0.body_of_face(&face.name)?.id.clone()));
            if let Some(body) = body {
                state.toggle_measured_body(body);
            }
            return;
        }
        PickCandidate::Body(face) => {
            apply_model_hit(state, None, bounds);
            state.outbox.replace(ViewRequest::BodyPicked(face.name));
            return;
        }
    };
    apply_model_hit(state, Some(hit), bounds);
}

/// Adds the `edges` of a clicked `face`, or drops them when all are picked.
fn toggle_face_edges(state: &mut ModelingViewportState, face: PickHit, edges: Vec<SelectedPick>) {
    state.view.selected_parts.clear();
    state.view.selected_sketch = None;
    let picked = |p: &SelectedPick, e: &SelectedPick| state.pick_is(p, &e.name, &e.fingerprint);
    let missing: Vec<SelectedPick> = edges
        .iter()
        .filter(|e| state.view.selected.iter().all(|p| !picked(p, e)))
        .cloned()
        .collect();
    if missing.is_empty() {
        let dropped: Vec<SelectedPick> = state
            .view
            .selected
            .iter()
            .filter(|p| edges.iter().any(|e| picked(p, e)))
            .cloned()
            .collect();
        for p in &dropped {
            state.view.selected.remove(p);
        }
    } else {
        state.view.last_pick = missing.last().map(|e| e.name.clone());
        state.view.selected.extend(missing);
        state
            .outbox
            .push(ViewRequest::FaceEdgesPicked(selected_pick(face), edges));
    }
}

/// Removes `item` from `list` when it holds it, else appends it.
fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if let Some(index) = list.iter().position(|i| *i == item) {
        list.remove(index);
    } else {
        list.push(item);
    }
}

/// Toggles `hit` in the picks, a miss clears the selection outside a pick mode.
fn apply_model_hit(
    state: &mut ModelingViewportState,
    hit: Option<ModelHit>,
    bounds: iced::Rectangle,
) {
    if hit.is_some() {
        state.start_measurement_after_pair();
    }
    match hit {
        Some(ModelHit::Pick(hit)) if state.inbox.pick_mode == PickMode::Parts => {
            toggle(&mut state.view.selected_parts, hit.name.step);
        }
        Some(ModelHit::Pick(hit)) if state.part_click_target(&hit.name).is_some() => {
            state.view.selected = Shared::default();
            state.view.selected_datums.clear();
            state.view.selected_parts = vec![hit.name.step];
            state.view.selected_sketch = None;
        }
        Some(ModelHit::Pick(hit)) => {
            if state.inbox.pick_mode != PickMode::Measure {
                state.view.selected_parts.clear();
            }
            state.view.selected_sketch = None;
            let entry = selected_pick(hit);
            if let Some(existing) = state
                .view
                .selected
                .iter()
                .find(|p| state.pick_is(p, &entry.name, &entry.fingerprint))
                .cloned()
            {
                state.view.selected.remove(&existing);
            } else {
                state.view.last_pick = Some(entry.name.clone());
                state.view.selected.insert(entry);
            }
        }
        Some(ModelHit::FaceEdges(face, edges)) => toggle_face_edges(state, face, edges),
        Some(ModelHit::Datum(id)) => {
            if state.inbox.pick_mode != PickMode::Measure {
                state.view.selected_parts.clear();
            }
            state.view.selected_sketch = None;
            toggle(&mut state.view.selected_datums, id);
        }
        Some(ModelHit::Region(sketch, region)) => {
            if let Some(index) = state
                .view
                .picked_regions
                .iter()
                .position(|(s, r)| *s == sketch && r.key == region.key)
            {
                state.view.picked_regions.remove(index);
            } else {
                state.view.picked_regions.push((sketch, region));
            }
        }
        Some(ModelHit::Curve(sketch, entity)) => {
            toggle(&mut state.view.picked_curves, (sketch, entity));
        }
        Some(ModelHit::Snap(snap, _)) => {
            if let Some(index) = state
                .view
                .picked_snaps
                .iter()
                .position(|s| s.pick.name == snap.pick.name && s.point.kind == snap.point.kind)
            {
                state.view.picked_snaps.remove(index);
            } else {
                state.view.picked_snaps.push(*snap);
            }
        }
        Some(ModelHit::Point(point)) => {
            let (camera, cursor) = (&state.view.camera, state.view.cursor_position);
            let same = |p: &PointPick| match (p, &point) {
                (PointPick::Sketch { point: a, .. }, PointPick::Sketch { point: b, .. }) => a == b,
                (PointPick::Face { at, round: a, .. }, PointPick::Face { round: b, .. }) => {
                    let name = |edge: &Option<Box<SelectedPick>>| {
                        edge.as_ref().map(|edge| edge.name.clone())
                    };
                    name(a) == name(b) && near_cursor(camera, bounds, cursor, *at)
                }
                (PointPick::Model { point: a }, PointPick::Model { point: b }) => a.is_same(b),
                _ => false,
            };
            if let Some(index) = state.view.picked_points.iter().position(same) {
                state.view.picked_points.remove(index);
            } else {
                state.view.picked_points.push(point);
            }
        }
        None => {
            if state.inbox.pick_mode == PickMode::Normal {
                state.view.selected = Shared::default();
                state.view.selected_datums.clear();
                state.view.selected_parts.clear();
                state.view.selected_sketch = None;
                state.view.picked_regions.clear();
                state.view.picked_curves.clear();
            } else if state.inbox.pick_mode == PickMode::Measure {
                state.clear_measure_picks();
            }
        }
    }
}
