use super::split_face::SplitWords;
use super::{body_is_empty, WalkState};
use crate::operation::shell::{Shell, ShellChange};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::ShellError;
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use occara::shape::{Compound, Face, Shape, ShapeHistory, ShapeState, ShellBuilder, SurfaceType};
use uuid::Uuid;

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
        // A handle drag rebuilds every frame, so the other joins wait for its release.
        let retry = !self.handle_drag;
        // The kernel writes tolerances and curves into the body also when it fails.
        let untouched = self.body.state();
        let mut hollowed = Vec::new();
        for (solid, faces) in &groups {
            let Some((builder, result)) = hollow(solid, faces, shell.thickness, retry) else {
                let error = shell_error(solid, faces, shell.thickness, retry, &untouched);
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

/// `solid` hollowed with `faces` opened, also with the other joins when `retry`, `None` when the kernel builds no walls or broken ones.
fn hollow(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    retry: bool,
) -> Option<(ShellBuilder, Shape)> {
    joined(solid, faces, thickness, false, false)
        .or_else(|| retry.then(|| rejoined(solid, faces, thickness)).flatten())
}

/// `solid` hollowed with `faces` opened by the kernel with the given joins.
fn joined(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    sharp_joins: bool,
    intersect_all: bool,
) -> Option<(ShellBuilder, Shape)> {
    let mut builder = solid.shell();
    builder
        .faces_to_remove(faces)
        .offset(thickness)
        .sharp_joins(sharp_joins)
        .intersect_all(intersect_all);
    hollowed(builder, solid, thickness)
}

/// `solid` hollowed with the joins other than the default.
fn rejoined(solid: &Shape, faces: &[&Face], thickness: f64) -> Option<(ShellBuilder, Shape)> {
    // The default refuses some inward walls, as of a cone or of sides that are one arc and one line, which the other joins build.
    if thickness >= 0.0 {
        return None;
    }
    [(true, false), (false, true)]
        .into_iter()
        .find_map(|(sharp_joins, intersect_all)| {
            joined(solid, faces, thickness, sharp_joins, intersect_all)
                .filter(|(builder, _)| walls_every_face(builder, solid, faces))
        })
}

/// Whether `builder` made an inner wall of every face of `solid` it kept, which a result
/// the other joins make without hollowing the solid lacks.
fn walls_every_face(builder: &ShellBuilder, solid: &Shape, opened: &[&Face]) -> bool {
    let opened: Vec<Shape> = opened.iter().map(|face| Shape::from_face(face)).collect();
    solid
        .faces()
        .map(|face| Shape::from_face(&face))
        .filter(|face| opened.iter().all(|o| !o.is_same(face)))
        .all(|face| {
            builder
                .generated(&face)
                .iter()
                .any(|made| made.as_face().is_some())
        })
}

/// What `builder` makes of `solid`, `None` when it builds no walls or broken ones.
fn hollowed(
    mut builder: ShellBuilder,
    solid: &Shape,
    thickness: f64,
) -> Option<(ShellBuilder, Shape)> {
    let result = builder.build().ok()?;
    // OCCT falls back to a zero offset without an error when it cannot offset, keeping the face count.
    let offset = result.faces().count() != solid.faces().count();
    let volume = result.volume();
    let sized = result.solids().iter().all(|s| s.volume() > 0.0)
        && volume > 0.0
        && (thickness > 0.0 || volume < solid.volume());
    // The kernel's checks can crash on a solid without volume, so they run only on one that passed the others.
    (offset && sized && result.is_valid() && walls_at_thickness(&builder, solid, thickness))
        .then_some((builder, result))
}

/// Whether no inner wall `builder` made of a face of `solid` comes nearer to that face than
/// `thickness`, as the wall of a round face offset past its axis does.
fn walls_at_thickness(builder: &ShellBuilder, solid: &Shape, thickness: f64) -> bool {
    let least = thickness.abs() * 0.99;
    let far = |from: &Shape, face: &Shape| from.distance(face).is_none_or(|d| d.value >= least);
    // A plane's offset lies at the thickness everywhere, so only curved faces can fail.
    solid
        .faces()
        .filter(|face| !matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .all(|face| {
            let face = Shape::from_face(&face);
            builder.generated(&face).iter().all(|wall| {
                // A face to face distance is slow on a wall parallel to its face, so its corners stand for it.
                let mut corners = wall.vertices().peekable();
                if corners.peek().is_none() {
                    return far(wall, &face);
                }
                corners.all(|corner| far(&Shape::from_vertex(&corner), &face))
            })
        })
}

/// Why `solid` does not hollow with `faces` opened, trying the other joins when `retry`, with its body left `untouched`.
fn shell_error(
    solid: &Shape,
    faces: &[&Face],
    thickness: f64,
    retry: bool,
    untouched: &ShapeState,
) -> ShellError {
    let builds = |attempt: &dyn Fn() -> bool| {
        untouched.restore();
        let builds = attempt();
        untouched.restore();
        builds
    };
    // Thin walls that do build mean the thickness is the input to change.
    let thin = thickness / 10.0;
    if builds(&|| hollow(solid, faces, thin, false).is_some()) {
        ShellError::TooThick
    } else if faces.iter().any(|face| {
        Shape::from_face(face)
            .edges()
            .any(|edge| solid.is_smooth_edge(&edge))
    }) {
        // The kernel offsets no face tangent to an opened one.
        ShellError::SmoothOpening
    } else if faces.iter().any(|face| face.has_holes()) {
        // The kernel builds no wall around a blind hole or boss in an opened face.
        ShellError::FaceWithHoles
    } else if retry && builds(&|| rejoined(solid, faces, thin).is_some()) {
        ShellError::TooThick
    } else {
        ShellError::Kernel
    }
}
