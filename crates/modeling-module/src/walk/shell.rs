use super::moved_faces::sample;
use super::split_face::SplitWords;
use super::{body_is_empty, WalkState};
use crate::operation::shell::{Shell, ShellChange};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::ShellError;
use crate::topo::name::{NameTag, SubshapeKind, ThreadFace, TopoName};
use crate::VIEW_DEFLECTION;
use occara::geom::Point;
use occara::shape::{Compound, Face, Shape, ShapeHistory, ShellBuilder, SurfaceType};
use uuid::Uuid;

/// How near an inner wall may come to a face it stands behind, as a share of the thickness.
const LEAST_WALL: f64 = 0.99;
/// How far behind a rounded edge or chamfer the inner walls beside it may meet, in thicknesses. Two walls at a right
/// angle meet within 1.42, three within 1.74 and two at 40 degrees within 2.93.
const SWALLOWED: f64 = 3.0;
/// In how many orders the kernel crosses all walls of a body it does not hollow otherwise. Of 14 threaded rods that
/// hollow in any of 8 orders, 13 do in the first 3, and a try can take seconds.
const ORDERS: u32 = 3;
/// How far the first mesh that looks for gaps may lie beside the walls, as a share of the thickness.
const COARSE: f64 = 0.05;
/// How much of an opened face the walls leave uncovered at least, as a share of its area.
const LEAST_OPENING: f64 = 1e-6;

impl WalkState<'_> {
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_shell(&mut self, step: Uuid, shell: &Shell) {
        if shell.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, ShellError::NoBody);
            return;
        }
        let picked = self.picked_faces(&shell.faces);
        if picked.unresolved {
            self.lose_faces(step, &shell.faces);
            self.fail(step, ShellError::MissingFace);
        }
        let split = self.split_warnings(step, &shell.faces, &picked, &split_words(), |faces| {
            ModelingTransaction::Edit {
                step_id: step,
                change: ModelingChange::Shell(ShellChange::SetFaces(faces)),
            }
        });
        let chosen = picked.faces;
        if chosen.is_empty() {
            return;
        }
        // The kernel hollows no compound of several solids, so each solid holding opened faces is hollowed on its own.
        let solids = self.body.solids();
        let mut groups = by_solid(&solids, &chosen);
        if let [(solid, _)] = groups.as_mut_slice() {
            if solids.len() == 1 {
                *solid = self.body.clone();
            }
        }
        // A handle drag rebuilds every frame, so the sharp joins and the other orders wait for its release.
        let retry = !self.handle_drag;
        let mut hollowed = Vec::new();
        for (solid, faces) in &groups {
            let built = hollow(solid, faces, shell.thickness, retry).or_else(|| {
                retry
                    .then(|| reordered(solid, faces, shell.thickness))
                    .flatten()
            });
            let Some((builder, result)) = built else {
                let error = if self.has_thread(solid) {
                    threaded_error(solid, faces)
                } else {
                    shell_error(solid, faces, shell.thickness, retry)
                };
                self.fail(step, error);
                return;
            };
            hollowed.push((solid, builder, result));
        }
        let mut offsets: Vec<(Face, Face)> = Vec::new();
        for (solid, builder, hollow) in hollowed {
            let result = if solid.is_same(&self.body) {
                hollow
            } else {
                let mut body = Compound::builder();
                for other in self.body.solids() {
                    body.add(if other.is_same(solid) {
                        &hollow
                    } else {
                        &other
                    });
                }
                body.build()
            };
            // Capture source face names before the remap.
            let sources: Vec<(Shape, Option<TopoName>)> = solid
                .faces()
                .map(|f| {
                    let sub = Shape::from_face(&f);
                    let name = self.names.name_of(&sub).cloned();
                    (sub, name)
                })
                .collect();
            // Removed faces are reported as modified into the opening rim, so
            // the history remap carries their names onto the rim faces.
            self.names.apply_history(&builder, &result);
            // Kept faces generate their inner offset counterpart.
            for (face, name) in &sources {
                let parents: Vec<TopoName> = name.clone().into_iter().collect();
                for generated in builder.generated(face) {
                    if let (Some(inner), Some(kept)) = (generated.as_face(), face.as_face()) {
                        offsets.push((inner, kept));
                        self.names.insert(
                            TopoName {
                                step,
                                kind: SubshapeKind::Face,
                                tag: NameTag::ShellInnerFace,
                                parents: parents.clone(),
                            },
                            generated,
                        );
                    }
                }
            }
            self.body = result;
        }
        self.warnings.extend(split);
        self.preview_offset(step, &offsets, shell.thickness.abs());
    }

    /// Whether a face of `solid` lies in the groove or on the ridge of a thread.
    fn has_thread(&self, solid: &Shape) -> bool {
        solid.faces().any(|face| {
            let name = self.names.name_of(&Shape::from_face(&face));
            name.and_then(TopoName::thread_face)
                .is_some_and(ThreadFace::in_groove)
        })
    }
}

/// The `faces` by the one of `solids` that holds them.
fn by_solid<'f>(solids: &[Shape], faces: &'f [Face]) -> Vec<(Shape, Vec<&'f Face>)> {
    let mut groups: Vec<(Shape, Vec<&Face>)> = Vec::new();
    for face in faces {
        let sub = Shape::from_face(face);
        let Some(solid) = solids
            .iter()
            .find(|solid| solid.faces().any(|f| Shape::from_face(&f).is_same(&sub)))
        else {
            continue;
        };
        match groups.iter_mut().find(|(s, _)| s.is_same(solid)) {
            Some((_, faces)) => faces.push(face),
            None => groups.push((solid.clone(), vec![face])),
        }
    }
    groups
}

/// How a Shell's warnings speak of the pieces of a split face.
fn split_words() -> SplitWords {
    SplitWords {
        taken: "open",
        spared: ["stays closed", "stay closed"],
        act: "open",
        pick_again: ShellError::MissingFace.into(),
    }
}

/// `solid` hollowed with `faces` opened, also with the sharp joins when `retry`, `None` when the kernel builds no walls or broken ones.
fn hollow(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    retry: bool,
) -> Option<(ShellBuilder, Shape)> {
    joined(solid, faces, thickness, false, 0).or_else(|| rejoined(solid, faces, thickness, retry))
}

/// `solid` hollowed with `faces` opened by the default joins in the reverse order, or else by crossing all walls in the
/// first of the other [`ORDERS`] that builds. The default depends on which of two walls comes first, which the reverse
/// swaps.
fn reordered(solid: &Shape, faces: &[&Face], thickness: f64) -> Option<(ShellBuilder, Shape)> {
    joined(solid, faces, thickness, false, 1)
        .or_else(|| (1..ORDERS).find_map(|order| crossed(solid, faces, thickness, order)))
}

/// `solid` hollowed with `faces` opened by the kernel with the given joins, taking its walls in the given `order`.
fn joined(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    sharp_joins: bool,
    order: u32,
) -> Option<(ShellBuilder, Shape)> {
    let mut builder = solid.shell();
    builder
        .faces_to_remove(faces)
        .offset(thickness)
        .sharp_joins(sharp_joins)
        .order(order);
    hollowed(builder, solid, faces, thickness)
}

/// `solid` hollowed inward with `faces` opened by crossing all its walls in the given `order`, which decides on some
/// bodies, as on threads, whether the kernel finds them.
fn crossed(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    order: u32,
) -> Option<(ShellBuilder, Shape)> {
    if thickness >= 0.0 {
        return None;
    }
    let mut builder = solid.shell();
    builder
        .faces_to_remove(faces)
        .offset(thickness)
        .intersect_all(true)
        .order(order);
    let (builder, hollow) = hollowed(builder, solid, faces, thickness)?;
    // Only intersecting all walls can leave out the wall of a rounded edge that the thickness swallows.
    let left_out = left_out(&builder, solid, faces);
    (left_out.is_empty() || swallowed(&left_out, &builder, solid, thickness))
        .then_some((builder, hollow))
}

/// `solid` hollowed with the joins other than the default, without `retry` only where the thickness swallows an edge.
fn rejoined(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    retry: bool,
) -> Option<(ShellBuilder, Shape)> {
    // The default refuses some inward walls, as of a cone or of sides that are one arc and one line, which these build.
    if thickness >= 0.0 {
        return None;
    }
    let crossed = crossed(solid, faces, thickness, 0);
    if crossed.is_some() {
        return crossed;
    }
    // The sharp joins build cones the others refuse, in milliseconds. On splines they can run for minutes and end
    // without a hollow, and they fold the wall of a rounded edge over or cut the hollow short.
    if !retry || solid.faces().any(|face| face.is_spline()) {
        return None;
    }
    joined(solid, faces, thickness, true, 0)
        .filter(|(builder, _)| left_out(builder, solid, faces).is_empty())
}

/// The faces of `solid` kept beside the `opened` ones that `builder` made no inner wall of.
fn left_out(builder: &ShellBuilder, solid: &Shape, opened: &[&Face]) -> Vec<Shape> {
    let opened: Vec<Shape> = opened.iter().map(|face| Shape::from_face(face)).collect();
    solid
        .faces()
        .map(|face| Shape::from_face(&face))
        .filter(|face| opened.iter().all(|o| !o.is_same(face)))
        .filter(|face| inner_walls(builder, face).next().is_none())
        .collect()
}

/// The inner walls `builder` made of `face`.
fn inner_walls(builder: &ShellBuilder, face: &Shape) -> impl Iterator<Item = Shape> {
    let made = builder.generated(face).into_iter();
    made.filter(|made| made.as_face().is_some())
}

/// Whether the inner walls beside each of the faces `left_out` meet right behind it with the full `thickness` between, as
/// at a rounded edge or a chamfer smaller than the thickness. In a result that lacks a wall it needs they come nearer,
/// in one that hollows only a part of `solid` they end far away.
fn swallowed(left_out: &[Shape], builder: &ShellBuilder, solid: &Shape, thickness: f64) -> bool {
    let mut corners: Vec<Shape> = Vec::new();
    for face in solid.faces() {
        for wall in inner_walls(builder, &Shape::from_face(&face)) {
            for corner in corners_or_whole(&wall) {
                if corners.iter().all(|c| !c.is_same(&corner)) {
                    corners.push(corner);
                }
            }
        }
    }
    left_out.iter().all(|face| {
        let gaps = corners.iter().filter_map(|corner| corner.distance(face));
        let nearest = gaps.map(|gap| gap.value).min_by(f64::total_cmp);
        nearest.is_some_and(|gap| (LEAST_WALL..=SWALLOWED).contains(&(gap / thickness.abs())))
    })
}

/// The corners of `wall`, or `wall` itself when it has none. A face to face distance is slow on a wall parallel to its
/// face, so the corners stand for it.
fn corners_or_whole(wall: &Shape) -> Vec<Shape> {
    let corners: Vec<Shape> = wall.vertices().map(|v| Shape::from_vertex(&v)).collect();
    if corners.is_empty() {
        vec![wall.clone()]
    } else {
        corners
    }
}

/// What `builder` makes of `solid`, `None` when it builds no walls or broken ones.
fn hollowed(
    mut builder: ShellBuilder,
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
) -> Option<(ShellBuilder, Shape)> {
    let result = builder.build().ok()?;
    // OCCT falls back to a zero offset without an error when it cannot offset, keeping the face count.
    let offset = result.faces().count() != solid.faces().count();
    let volume = result.volume();
    let sized = result.solids().iter().all(|s| s.volume() > 0.0)
        && volume > 0.0
        && (thickness > 0.0 || volume < solid.volume());
    let open = || {
        let mut faces = faces.iter();
        faces.all(|face| is_open(&builder, &result, face, thickness))
    };
    // The kernel's checks can crash on a solid without volume, so they run only on one that passed the others.
    (offset
        && sized
        && open()
        && result.is_valid()
        && walls_at_thickness(&builder, solid, thickness)
        && is_closed(&builder, &result, thickness))
    .then_some((builder, result))
}

/// Whether `builder` left an opening in the opened `face`. Where the face runs smoothly into another the kernel builds no
/// rim and can hand out the hollow with the face still over it, and walls too thick for the part behind it fill it.
fn is_open(builder: &ShellBuilder, result: &Shape, face: &Face, thickness: f64) -> bool {
    // The walls that cover a part of the face face its way inside the solid and against it outside. A rim that stands
    // beside the face, as where it meets a wall in an inward corner, faces the other way.
    let covers = |rim: &Face| {
        let facing = sample(rim).and_then(|(at, normal)| {
            let own = face.normal_at(&Point::new(at[0], at[1], at[2]))?;
            let own: [f64; 3] = own.get_components().into();
            Some(own.iter().zip(normal).map(|(a, b)| a * b).sum::<f64>())
        });
        facing.is_none_or(|facing| (facing > 0.0) == (thickness < 0.0))
    };
    // The history can give a rim turned around, so its side is read from the result.
    let rims = builder.modified(&Shape::from_face(face));
    let is_rim = |face: &Face| rims.iter().any(|rim| rim.is_same(&Shape::from_face(face)));
    let covered: f64 = (result.faces().filter(is_rim).filter(covers))
        .filter_map(|rim| rim.area())
        .sum();
    face.area()
        .is_none_or(|area| area - covered > area * LEAST_OPENING)
}

/// Whether the mesh of `result` closes, as an export needs it. The kernel's checks pass a round wall whose outline lacks
/// an end, as they compare only where the outline starts and stops, and its triangles leave a gap there. Only the faces
/// `builder` made are meshed, as the others are those of `solid`.
fn is_closed(builder: &ShellBuilder, result: &Shape, thickness: f64) -> bool {
    let mut made = Compound::builder();
    for face in builder.made_faces() {
        made.add(&face);
    }
    let made = made.build();
    // A missing end shows in a mesh of any fineness, so the finer one only decides where the coarse one has a gap.
    let coarse = (thickness.abs() * COARSE).max(VIEW_DEFLECTION);
    result.shells_are_closed()
        && (made.meshes_to_edges(coarse)
            || (coarse > VIEW_DEFLECTION && made.meshes_to_edges(VIEW_DEFLECTION)))
}

/// Whether no inner wall `builder` made of a face of `solid` comes nearer to that face than
/// `thickness`, as the wall of a round face offset past its axis does.
fn walls_at_thickness(builder: &ShellBuilder, solid: &Shape, thickness: f64) -> bool {
    // A plane's offset lies at the thickness everywhere, so only curved faces can fail.
    solid
        .faces()
        .filter(|face| !matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .all(|face| {
            let face = Shape::from_face(&face);
            let walls = builder.generated(&face);
            walls.iter().flat_map(corners_or_whole).all(|corner| {
                let gap = corner.distance(&face);
                gap.is_none_or(|gap| gap.value >= thickness.abs() * LEAST_WALL)
            })
        })
}

/// Whether one of the opened `faces` runs smoothly into a face beside it, which the kernel does not offset.
fn opens_smoothly(solid: &Shape, faces: &[&Face]) -> bool {
    let edges = faces
        .iter()
        .flat_map(|face| Shape::from_face(face).edges().collect::<Vec<_>>());
    edges.into_iter().any(|edge| solid.is_smooth_edge(&edge))
}

/// Why `solid` with a thread on it does not hollow with `faces` opened, without another try, as each takes seconds.
fn threaded_error(solid: &Shape, faces: &[&Face]) -> ShellError {
    if opens_smoothly(solid, faces) {
        ShellError::SmoothOpening
    } else {
        ShellError::AfterThread
    }
}

/// Why `solid` does not hollow with `faces` opened, trying the other joins when `retry`.
fn shell_error(solid: &Shape, faces: &[&Face], thickness: f64, retry: bool) -> ShellError {
    // Thin walls that do build mean the thickness is the input to change.
    let thin = thickness / 10.0;
    if hollow(solid, faces, thin, false).is_some() {
        ShellError::TooThick
    } else if opens_smoothly(solid, faces) {
        ShellError::SmoothOpening
    } else if faces.iter().any(|face| face.has_holes()) {
        // The kernel builds no wall around a blind hole or boss in an opened face.
        ShellError::FaceWithHoles
    } else if retry && rejoined(solid, faces, thin, true).is_some() {
        ShellError::TooThick
    } else {
        ShellError::Kernel
    }
}
