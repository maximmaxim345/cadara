use modeling_module::topo::name::{Fingerprint, NameTag, SubshapeKind, TopoName};
use occara::shape::Shape;
use std::borrow::Cow;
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
    plane_pick::PlaneCandidate,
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
    /// An origin or shown datum plane beside the model, taken in place of a snap.
    Plane(PlaneCandidate),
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
    let whole = |hit| state.whole_thread(mesh, hit);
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
            if state.inbox.single_edges {
                return None;
            }
            let hit = face_hit(mesh, &screen_ray(camera, position, bounds), clip)?;
            let edges = face_edges(mesh, &hit)?;
            Some(ModelHit::FaceEdges(hit, edges))
        }),
        PickMode::Rim => near_edges(
            mesh,
            camera,
            position,
            bounds,
            clip,
            state.edge_pick_radius(),
        )
        .into_iter()
        .next()
        .map(|edge| edge.hit)
        .or_else(|| {
            face_hit(mesh, &screen_ray(camera, position, bounds), clip).filter(|hit| hit.planar)
        })
        .map(ModelHit::Pick),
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
                            adjacency: face.adjacency.to_vec(),
                            thread: None,
                            t: edge.t,
                            at: edge.at,
                        })
                        // Off the model an edge of a thread stands for all of it.
                        .or_else(|| Some(whole(edge)).filter(|hit| hit.kind == SubshapeKind::Face))
                })
            }
            hit => hit,
        }
        .map(|hit| ModelHit::Pick(whole(hit)))
        .or_else(|| {
            (state.inbox.pick_mode == PickMode::FacesOrDatums)
                .then(|| datum_hit(state, mesh, position, bounds))
                .flatten()
        }),
        PickMode::Regions => region_hit(sketches, camera, position, bounds)
            .map(|(_, sketch, region)| ModelHit::Region(sketch, region)),
        PickMode::Sections => point_hit(sketches, camera, position, bounds, |sketch, point| {
            sketch.takes_section(state, point)
        })
        .map(|(sketch, point)| ModelHit::Point(PointPick::Sketch { sketch, point }))
        .or_else(|| {
            region_hit(sketches, camera, position, bounds)
                .map(|(_, sketch, region)| ModelHit::Region(sketch, region))
        }),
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
            if let Some((sketch, point)) =
                point_hit(sketches, camera, position, bounds, |_, _| true)
            {
                return Some(ModelHit::Point(PointPick::Sketch { sketch, point }));
            }
            let ray = screen_ray(camera, position, bounds);
            let under = face_hit(mesh, &ray, clip);
            let radius = state.edge_pick_radius();
            // A face that takes no hole leaves an edge beside it its whole zone.
            let seat = under.as_ref().filter(|hit| takes_hole(mesh, hit));
            edge_beside(mesh, camera, position, bounds, clip, radius, seat)
                .and_then(|edge| round_edges::center_of(mesh, edge, seat, radius))
                .or_else(|| {
                    let hit = under?;
                    let at = ray.origin + ray.dir * hit.t;
                    Some(PointPick::Face {
                        at: at.as_dvec3().to_array(),
                        face: Box::new(selected_pick(hit)),
                        round: None,
                    })
                })
                .map(ModelHit::Point)
        }
        PickMode::Center => {
            if let Some((sketch, point)) =
                point_hit(sketches, camera, position, bounds, |_, _| true)
            {
                return Some(ModelHit::Point(PointPick::Sketch { sketch, point }));
            }
            let round = near_edges(
                mesh,
                camera,
                position,
                bounds,
                clip,
                state.edge_pick_radius(),
            )
            .into_iter()
            .map(|edge| edge.hit)
            .find(|hit| {
                mesh.edges
                    .iter()
                    .find(|e| e.name == hit.name && e.fingerprint == hit.fingerprint)
                    .is_some_and(|e| e.snaps.iter().any(|s| s.kind == SnapKind::CircleCenter))
            });
            round
                .or_else(|| {
                    face_hit(mesh, &screen_ray(camera, position, bounds), clip)
                        .filter(|hit| hit.planar)
                })
                .map(ModelHit::Pick)
        }
        PickMode::ExactPoints => point_at(state, sketches, mesh, position, bounds)
            .map(|candidate| ModelHit::Point(candidate.pick)),
        PickMode::PartSnaps { planes: true }
            if face_hit(mesh, &screen_ray(camera, position, bounds), clip).is_none()
                && snap_face(state, mesh, position, bounds).is_none() =>
        {
            super::plane_pick::plane_at(state, mesh, position, bounds).map(ModelHit::Plane)
        }
        // Joints place instances, so snaps skip the filter below.
        PickMode::Corners => corner_at(state, mesh, position, bounds)
            .map(|corner| ModelHit::Snap(Box::new(corner), None)),
        PickMode::Snaps | PickMode::PartSnaps { .. } => {
            let face = snap_face(state, mesh, position, bounds)?;
            return snap_hit(
                state,
                mesh,
                &face,
                &joint_snaps(mesh, face.face),
                position,
                bounds,
            );
        }
        PickMode::Measure => {
            let Some(hit) = topo().map(whole) else {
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
                hit.map(whole)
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
    /// The face under the cursor when `face` stands for the thread it belongs to, whose own rim goes first.
    on_thread: Option<&'m PickableFace>,
    lit: bool,
}

/// Screen distance past the nearest edge at which a pick off the model looks for the face
/// the view shows there.
const ACROSS_PX: f32 = 3.0;

/// The face under the cursor, else, off the model, the face the view shows just across the
/// nearest edge, else, unlit, the edge's face facing the camera most. Faces of
/// [`Inbox::snaps_skip`](crate::viewport::state::Inbox::snaps_skip), and of every instance while
/// [`PickMode::PartSnaps`] picks, take no pick.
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
        face.name.tag == NameTag::Inserted
            && (matches!(state.inbox.pick_mode, PickMode::PartSnaps { .. })
                || state.inbox.snaps_skip == Some(face.name.step))
    };
    let found = if let Some(face) = face_at(position) {
        SnapFace {
            face,
            on_thread: None,
            lit: true,
        }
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
            Some(face) => SnapFace {
                face,
                on_thread: None,
                lit: true,
            },
            None => SnapFace {
                face: edge_face(mesh, edge, None, screen_ray(camera, position, bounds).dir)?,
                on_thread: None,
                lit: false,
            },
        }
    };
    let found = SnapFace {
        face: mesh.whole(found.face),
        on_thread: found.face.thread.map(|_| found.face),
        ..found
    };
    (!skipped(found.face)).then_some(found)
}

/// A snap a face offers: its own without an edge, else one of an edge around it.
///
/// A face can offer thousands, so a [`SnapPick`] with its names is made for the chosen one only.
#[derive(Clone, Copy)]
struct FaceSnap<'m> {
    edge: Option<&'m PickableEdge>,
    point: SnapPoint,
}

impl FaceSnap<'_> {
    /// The pick of this snap on `face`, an edge's snap picked from `on`.
    fn pick(&self, face: &PickableFace, on: Option<&PickableFace>) -> SnapPick {
        SnapPick {
            pick: self.edge.map_or_else(|| face_pick(face), edge_pick),
            point: self.point,
            on: self.edge.and(on).map(face_pick),
        }
    }
}

/// The edges around `face`, in the order of the mesh.
fn edges_around<'m>(
    mesh: &'m RichMesh,
    face: &'m PickableFace,
) -> impl Iterator<Item = &'m PickableEdge> {
    let around: HashSet<Cow<'m, TopoName>> = face.edges.iter().collect();
    mesh.edges.iter().filter(move |e| around.contains(&e.name))
}

/// The hit of a joint pick on `face`, which offers `snaps`.
fn snap_hit(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    face: &SnapFace<'_>,
    snaps: &[FaceSnap<'_>],
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<ModelHit> {
    let radius = state.edge_pick_radius();
    let snap = snap_at(
        mesh,
        face,
        snaps,
        &state.view.camera,
        position,
        bounds,
        radius,
    )?;
    let lit = face.lit.then(|| face.face.name.clone());
    Some(ModelHit::Snap(Box::new(snap), lit))
}

/// The snap of `snaps` a joint pick takes on `face`: on a flat face the nearest of its snaps within
/// [`SNAP_MARKER_PX`], else the center of its circular edge within `radius`, else its center,
/// on a cylinder or cone the center of the rim [`rim_snap`] finds, else its axis, on a sphere
/// its center, on another curved face the nearest of its snaps. On a thread the rim of its face
/// under the cursor goes first.
fn snap_at(
    mesh: &RichMesh,
    face: &SnapFace<'_>,
    snaps: &[FaceSnap<'_>],
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
) -> Option<SnapPick> {
    let rim = |face| rim_snap(mesh, face, camera, position, bounds);
    let of_part = face.on_thread.filter(|part| part.axial);
    if let Some(snap) = of_part.and_then(rim) {
        return Some(snap);
    }
    let face = face.face;
    let near = |snap: &FaceSnap<'_>| {
        to_screen(camera, bounds, snap.point.at).map_or(f32::INFINITY, |p| {
            p.distance(glam::Vec2::new(position.x, position.y))
        })
    };
    let pick = |snap: &FaceSnap<'_>| snap.pick(face, edge_snaps_on(face));
    // A face center that gives way to a circle center leaves that circle center as the face's own.
    let own = || {
        snaps
            .iter()
            .find(|s| s.edge.is_none())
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
            .map(pick)
    };
    if has_sphere_center(face) {
        return rim_between_spheres(mesh, face, camera, position, bounds, radius).or_else(own);
    }
    if !face.planar && face.snap.is_some() {
        return rim(face).or_else(own);
    }
    let nearest = snaps
        .iter()
        .map(|s| (near(s), s))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let rim = || {
        if !face.planar {
            return None;
        }
        rims(mesh, face, camera, position, bounds)
            .into_iter()
            .next()
            .filter(|(distance, _)| *distance <= radius)
            .map(|(_, center)| cylinder_end(mesh, &center, None).unwrap_or_else(|| pick(&center)))
    };
    // A hole's center is its cylinder's end, unless another circle shares that center.
    let hole_end = |snap: &FaceSnap<'_>| {
        let shared = snaps
            .iter()
            .filter(|s| s.point.kind == SnapKind::CircleCenter)
            .any(|s| {
                s.point.at.distance(snap.point.at) < 1e-6
                    && s.edge.map(|e| &e.name) != snap.edge.map(|e| &e.name)
            });
        let end = (face.planar && !shared)
            .then(|| cylinder_end(mesh, snap, None))
            .flatten();
        end.unwrap_or_else(|| pick(snap))
    };
    nearest
        .filter(|(distance, _)| !face.planar || *distance <= SNAP_MARKER_PX)
        .map(|(_, snap)| hole_end(snap))
        .or_else(rim)
        .or_else(own)
        .or_else(|| nearest.map(|(_, snap)| pick(snap)))
}

/// The center of the rim within `radius` of the cursor where the spherical `face` meets another
/// sphere, as on a lens. No flat face or cylinder offers that rim.
fn rim_between_spheres(
    mesh: &RichMesh,
    face: &PickableFace,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
    radius: f32,
) -> Option<SnapPick> {
    let center = face.snap?.at;
    let only_spheres = |rim: &FaceSnap<'_>| {
        let beside = |f: &&PickableFace| rim.edge.is_some_and(|e| f.edges.contains(&e.name));
        mesh.faces.iter().filter(beside).all(has_sphere_center)
    };
    rims(mesh, face, camera, position, bounds)
        .into_iter()
        .take_while(|(distance, _)| *distance <= radius)
        .map(|(_, rim)| rim)
        // The seam of a whole ball is an arc about the ball's own center.
        .find(|rim| rim.point.at.distance(center) > 1e-4 && only_spheres(rim))
        .map(|rim| rim.pick(face, None))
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
    let rims = rims(mesh, face, camera, position, bounds);
    let (nearest, center) = rims.first()?;
    let third = rims.get(1).map_or(0.0, |(next, _)| (nearest + next) / 3.0);
    (*nearest <= SNAP_MARKER_PX.max(third)).then(|| {
        face.cylinder
            .is_some()
            .then(|| cylinder_end(mesh, center, Some(face)))
            .flatten()
            .unwrap_or_else(|| center.pick(face, None))
    })
}

/// The end of the cylinder whose closed rim `rim` is the center of, picked from the cylinder
/// `on`, else from a flat face, which offers only a hole's end. `None` when no cylinder or
/// several have that rim.
fn cylinder_end(
    mesh: &RichMesh,
    rim: &FaceSnap<'_>,
    on: Option<&PickableFace>,
) -> Option<SnapPick> {
    let edge = rim.edge?;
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
        pick: edge_pick(edge),
        point: SnapPoint {
            kind: SnapKind::CylinderEnd,
            at: rim.point.at,
        },
        on: Some(face_pick(cylinder)),
    })
}

/// The centers of the circular edges of `face` nearest the cursor on screen first, with their
/// distance from it.
fn rims<'m>(
    mesh: &'m RichMesh,
    face: &'m PickableFace,
    camera: &super::camera::Camera,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Vec<(f32, FaceSnap<'m>)> {
    let cursor = glam::Vec2::new(position.x, position.y);
    let mut rims: Vec<(f32, FaceSnap<'m>)> = edges_around(mesh, face)
        .filter_map(|edge| {
            let center = edge
                .snaps
                .iter()
                .find(|s| s.kind == SnapKind::CircleCenter)?;
            let points: Vec<glam::Vec2> = edge
                .polyline
                .iter()
                .filter_map(|&p| to_screen(camera, bounds, p))
                .collect();
            let distance = points
                .windows(2)
                .map(|w| point_segment_distance(cursor, w[0], w[1]).0)
                .reduce(f32::min)?;
            let center = FaceSnap {
                edge: Some(edge),
                point: *center,
            };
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
    if hit.kind == SubshapeKind::Edge {
        let edge = mesh
            .edges
            .iter()
            .find(|e| e.name == hit.name && e.fingerprint == hit.fingerprint)?;
        let snap = nearest_measured(edge_snaps(edge), near)?;
        return Some(SnapPick {
            pick: edge_pick(edge),
            point: snap.point,
            on: edge_face(mesh, edge, under, view).map(face_pick),
        });
    }
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    let snaps = face_snaps(mesh, face)
        .into_iter()
        .filter(|s| matches!(s.point.kind, SnapKind::EdgeEnd(_) | SnapKind::CircleCenter));
    nearest_measured(snaps, near).map(|snap| snap.pick(face, edge_snaps_on(face)))
}

/// The snap nearest the cursor, as `near` measures it, without the ends of curved edges.
fn nearest_measured<'m>(
    snaps: impl Iterator<Item = FaceSnap<'m>>,
    near: impl Fn(glam::Vec3) -> f32,
) -> Option<FaceSnap<'m>> {
    let straight =
        |edge: &PickableEdge| edge.snaps.iter().any(|s| s.kind == SnapKind::EdgeMidpoint);
    snaps
        .filter(|s| !matches!(s.point.kind, SnapKind::EdgeEnd(_)) || s.edge.is_none_or(straight))
        .map(|s| (near(s.point.at), s))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, snap)| snap)
}

pub(super) fn face_pick(face: &PickableFace) -> SelectedPick {
    SelectedPick {
        name: face.name.clone(),
        kind: modeling_module::topo::name::SubshapeKind::Face,
        fingerprint: face.fingerprint,
        planar: face.planar,
        adjacency: face.adjacency.to_vec(),
        thread: None,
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
        let frame = mesh.model.as_ref().and_then(|model| {
            // A circle center's frame ignores a curved face, so it can't tell the faces apart.
            let point = edge
                .snaps
                .iter()
                .find(|s| s.kind != SnapKind::CircleCenter)
                .or_else(|| edge.snaps.first())?;
            let snap = SnapPick {
                pick: edge_pick(edge),
                point: *point,
                on: Some(face_pick(face)),
            };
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

/// Whether `face` lies on a sphere, whose center is then its snap.
fn has_sphere_center(face: &PickableFace) -> bool {
    face.snap.is_some_and(|s| s.kind == SnapKind::SphereCenter)
}

/// The snaps a joint picks on `face`: those of [`face_snaps`], only the center of a sphere, and
/// without the center of a flat face that lies off its material, so a hole wins over the face
/// around it.
fn joint_snaps<'m>(mesh: &'m RichMesh, face: &'m PickableFace) -> Vec<FaceSnap<'m>> {
    let mut snaps = face_snaps(mesh, face);
    if face.planar {
        snaps.retain(|s| {
            s.point.kind != SnapKind::FaceCenter || on_material(mesh, face, s.point.at)
        });
    } else if has_sphere_center(face) {
        snaps.retain(|s| s.point.kind == SnapKind::SphereCenter);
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
fn face_snaps<'m>(mesh: &'m RichMesh, face: &'m PickableFace) -> Vec<FaceSnap<'m>> {
    let own = face.snap.map(|point| FaceSnap { edge: None, point });
    own.into_iter()
        .chain(edges_around(mesh, face).flat_map(edge_snaps))
        .filter(|s| {
            edge_snaps_on(face).is_some()
                || matches!(
                    s.point.kind,
                    SnapKind::CircleCenter | SnapKind::CylinderAxis | SnapKind::SphereCenter
                )
        })
        .collect()
}

/// The face the snaps of the edges around `face` are picked from, `None` when it is curved and has an axis.
fn edge_snaps_on(face: &PickableFace) -> Option<&PickableFace> {
    (face.planar || face.snap.is_none()).then_some(face)
}

fn edge_snaps(edge: &PickableEdge) -> impl Iterator<Item = FaceSnap<'_>> {
    edge.snaps.iter().map(move |&point| FaceSnap {
        edge: Some(edge),
        point,
    })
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
            let around: HashSet<Cow<'_, TopoName>> = face.edges.iter().collect();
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
        adjacency: edge.adjacency.to_vec(),
        thread: None,
    }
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
        thread: hit.thread,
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
    if state.inbox.pick_mode == PickMode::ExactPoints {
        state.view.snap_candidates = points_of_face(state, mesh, position, bounds);
        state.view.point_hover = point_at(state, sketches, mesh, position, bounds);
        return;
    }
    let mut candidates = Vec::new();
    let snaps = matches!(
        state.inbox.pick_mode,
        PickMode::Snaps | PickMode::PartSnaps { .. }
    );
    let face = snaps.then(|| snap_face(state, mesh, position, bounds));
    #[allow(clippy::option_if_let_else, reason = "both arms borrow the view")]
    let hit = if let Some(face) = face.flatten() {
        let part = &face.face.name;
        if part.tag == NameTag::Inserted && state.inbox.snaps_refused.contains(&part.step) {
            None
        } else {
            let snaps = joint_snaps(mesh, face.face);
            candidates = snaps.iter().map(|s| s.point.at).collect();
            snap_hit(state, mesh, &face, &snaps, position, bounds)
        }
    } else {
        if state.inbox.pick_mode == PickMode::Corners {
            candidates = corners_of_face(state, mesh, position, bounds);
        }
        model_hit(state, sketches, mesh, position, bounds)
    };
    state.view.snap_candidates = candidates;
    match hit {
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
            // A click there only says which faces take a hole.
            if !lit.planar
                && lit.kind == SubshapeKind::Face
                && !on_cylinder(mesh, &lit.name, lit.fingerprint)
            {
                return;
            }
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
            state.view.plane_hover = Some(PlaneCandidate::Datum(id));
        }
        Some(ModelHit::Plane(plane)) => state.view.plane_hover = Some(plane),
        Some(ModelHit::Point(PointPick::Sketch { .. } | PointPick::Model { .. })) | None => {}
    }
}

/// Whether a hole can sit on the face `hit`, flat or a cylinder.
fn takes_hole(mesh: &RichMesh, hit: &PickHit) -> bool {
    hit.planar || on_cylinder(mesh, &hit.name, hit.fingerprint)
}

fn on_cylinder(mesh: &RichMesh, name: &TopoName, fingerprint: Fingerprint) -> bool {
    mesh.faces
        .iter()
        .any(|f| f.name == *name && f.fingerprint == fingerprint && f.cylinder.is_some())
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
    if let Some(ModelHit::Pick(hit)) = &hit {
        let ray = screen_ray(&state.view.camera, state.view.cursor_position, bounds);
        state.view.clicked = Some((hit.name.clone(), ray.origin + ray.dir * hit.t));
    }
    apply_model_hit(state, hit, bounds);
}

/// The edges face `hit` stands for in an edge field: its sharp ones, else all of them.
pub(super) fn face_edges(mesh: &RichMesh, hit: &PickHit) -> Option<Vec<SelectedPick>> {
    let face = mesh
        .faces
        .iter()
        .find(|f| f.name == hit.name && f.fingerprint == hit.fingerprint)?;
    // The pieces of an edge a cut divided share a name, only some of them bound the face.
    let own: Vec<Fingerprint> = mesh.model.as_ref().map_or_default(|model| {
        let names = &model.0.names;
        (names.resolve(&hit.name).iter())
            .filter(|live| live.fingerprint == hit.fingerprint)
            .filter_map(|live| live.shape.as_face())
            .flat_map(|face| face.edges())
            .filter_map(|edge| Some(names.live_of(&Shape::from_edge(&edge))?.1))
            .collect()
    });
    let around: Vec<&PickableEdge> = edges_around(mesh, face)
        .filter(|e| own.is_empty() || own.contains(&e.fingerprint))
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
        // The list names a placed part beside its face, so the face needs no first pick of the part.
        PickCandidate::Pick(hit)
            if state.inbox.pick_mode == PickMode::Normal && hit.name.tag == NameTag::Inserted =>
        {
            let elsewhere =
                |p: &SelectedPick| p.name.tag == NameTag::Inserted && p.name.step != hit.name.step;
            if state.view.selected.iter().any(elsewhere) {
                state.view.selected = Shared::default();
                state.view.selected_datums.clear();
            }
            toggle_subshape(state, hit);
            return;
        }
        PickCandidate::Pick(hit) => ModelHit::Pick(hit),
        PickCandidate::FaceEdges(face, edges) => ModelHit::FaceEdges(face, edges),
        PickCandidate::Region(sketch, region) => ModelHit::Region(sketch, region),
        PickCandidate::Curve(sketch, entity) => ModelHit::Curve(sketch, entity),
        PickCandidate::Point(sketch, point) => ModelHit::Point(PointPick::Sketch { sketch, point }),
        PickCandidate::Plane(PlaneCandidate::Datum(id))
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
        PickCandidate::Placed(path) if state.inbox.pick_mode == PickMode::Measure => {
            state.toggle_measured_placed(path);
            return;
        }
        PickCandidate::Placed(path) => {
            apply_model_hit(state, None, bounds);
            state.view.select_placed(path);
            state.outbox.replace(ViewRequest::PlacedPicked);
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

/// Adds the `edges` of a clicked `face`, or drops them when all are picked, each like a click on it.
fn toggle_face_edges(state: &mut ModelingViewportState, face: PickHit, edges: Vec<SelectedPick>) {
    state.view.clear_parts();
    state.view.selected_sketch = None;
    let model = state.view.picks_model().cloned();

    let missing: Vec<SelectedPick> = edges
        .iter()
        .filter(|e| {
            let mut picks = state.view.selected.iter();
            picks.all(|p| !state.pick_is(p, &e.name, &e.fingerprint, model.as_ref()))
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        for edge in &edges {
            if state.unpick_repaired(edge) {
                continue;
            }
            while let Some(pick) = (state.view.selected.iter())
                .find(|p| state.clicks(p, &edge.name, &edge.fingerprint, model.as_ref()))
                .cloned()
            {
                state.unpick(&pick, edge);
            }
        }
    } else {
        for edge in missing {
            state.view.select(edge, None);
        }
        state
            .outbox
            .push(ViewRequest::FaceEdgesPicked(selected_pick(face), edges));
    }
}

/// Adds a clicked face or edge, or drops it when it is picked.
fn toggle_subshape(state: &mut ModelingViewportState, hit: PickHit) {
    if state.inbox.pick_mode != PickMode::Measure {
        state.view.clear_parts();
    }
    state.view.selected_sketch = None;
    let at = (hit.kind == SubshapeKind::Face).then_some(hit.at);
    let entry = selected_pick(hit);
    if state.unpick_repaired(&entry) {
        return;
    }
    let model = state.view.picks_model();
    if let Some(existing) = state
        .view
        .selected
        .iter()
        .find(|p| state.clicks(p, &entry.name, &entry.fingerprint, model))
        .cloned()
    {
        state.unpick(&existing, &entry);
    } else {
        state.view.select(entry, at);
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
#[allow(clippy::too_many_lines)]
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
            state.view.select_placed(vec![hit.name.step]);
            state.view.selected_sketch = None;
        }
        Some(ModelHit::Pick(hit)) => toggle_subshape(state, hit),
        Some(ModelHit::FaceEdges(face, edges)) => toggle_face_edges(state, face, edges),
        Some(ModelHit::Datum(id)) => {
            if state.inbox.pick_mode != PickMode::Measure {
                state.view.clear_parts();
            }
            state.view.selected_sketch = None;
            toggle(&mut state.view.selected_datums, id);
        }
        Some(ModelHit::Plane(plane)) => state.outbox.replace(ViewRequest::PlanePicked(plane)),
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
                state.view.clear_parts();
                state.view.selected_sketch = None;
                state.view.picked_regions.clear();
                state.view.picked_curves.clear();
            } else if state.inbox.pick_mode == PickMode::Measure {
                state.clear_measure_picks();
            }
        }
    }
}
