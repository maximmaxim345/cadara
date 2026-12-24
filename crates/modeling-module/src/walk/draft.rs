use super::crossing::crosses_itself;
use super::{body_is_empty, kernel_direction, kernel_point, point3, WalkState};
use crate::operation::draft::DraftFaces;
use crate::operation::extrude::{Extrude, ExtrudeExtent};
use crate::operation::sketch::ResolvedFrame;
use crate::step_error::{DraftFacesError, ProfileError};
use crate::topo::registry::{NameRegistry, ShapeMap};
use nalgebra::{Point3, Vector3};
use occara::draft::{FaceDraft, FaceDraftError};
use occara::shape::{Compound, Edge, Face, Shape, ShapeHistory, SurfaceType, Vertex};
use uuid::Uuid;

/// Angles tried below the requested one before a failure names none that builds.
const ANGLE_TRIALS: usize = 6;
/// How far apart in mm two circles still count as the same.
const SAME: f64 = 1e-6;

/// The picked faces of one solid, each with its place in the pick list, that tilt from `pull`
/// about the plane across it through `neutral`.
struct Tilted {
    solid: Shape,
    faces: Vec<(usize, Face)>,
    pull: Vector3<f64>,
    neutral: Point3<f64>,
}

impl WalkState<'_> {
    pub(super) fn apply_draft(&mut self, step: Uuid, d: &DraftFaces) {
        let Some(neutral) = d.neutral.as_ref().filter(|_| !d.faces.is_empty()) else {
            return;
        };
        if body_is_empty(&self.body) {
            self.fail(step, DraftFacesError::NoBody);
            return;
        }
        let frame = match self.resolve_sketch_plane(neutral) {
            Ok(frame) => frame,
            Err(error) => {
                self.fail(step, DraftFacesError::Neutral(error));
                return;
            }
        };
        let pull = if d.flipped {
            -frame.normal
        } else {
            frame.normal
        };
        let mut picked: Vec<(usize, Face)> = Vec::new();
        for (index, reference) in d.faces.iter().enumerate() {
            let (faces, missing) = self
                .names
                .resolve_each(std::slice::from_ref(reference), Shape::as_face);
            if missing {
                self.lose_faces(step, std::slice::from_ref(reference));
                self.fail(step, DraftFacesError::MissingFace);
            }
            picked.extend(faces.into_iter().map(|face| (index, face)));
        }
        if let Some((_, face)) = picked.first() {
            self.preview_tilt(step, face, &pull, &frame.origin);
        }
        let solids = self.body.solids();
        let mut groups: Vec<Tilted> = Vec::new();
        for (index, face) in picked {
            let sub = Shape::from_face(&face);
            let Some(solid) = solids.iter().find(|solid| holds(solid, &sub)) else {
                continue;
            };
            match groups.iter_mut().find(|group| group.solid.is_same(solid)) {
                Some(group) => group.faces.push((index, face)),
                None => groups.push(Tilted {
                    solid: solid.clone(),
                    faces: vec![(index, face)],
                    pull,
                    neutral: frame.origin,
                }),
            }
        }
        let drafts = match tilt_all(&groups, d.angle, self.handle_drag) {
            Ok(drafts) => drafts,
            Err(failure) => {
                let error = self.explain_tilt(&groups, d.angle, failure);
                self.fail(step, error);
                return;
            }
        };
        // A history drops every name it can't find in the body, so the solids are replaced one by one.
        for (group, (draft, tilted)) in groups.iter().zip(drafts) {
            let mut beside = Vec::new();
            let result = if solids.len() == 1 {
                tilted
            } else {
                let mut body = Compound::builder();
                for solid in self.body.solids() {
                    if solid.is_same(&group.solid) {
                        body.add(&tilted);
                    } else {
                        body.add(&solid);
                        beside.push(((), solid));
                    }
                }
                body.build()
            };
            let history = BesideOthers {
                draft: &draft,
                beside: ShapeMap::of(beside),
            };
            self.names.apply_history(&history, &result);
            self.body = result;
        }
    }

    /// The parts of `prisms` with their sides leaning by the taper of `e`, each prism standing along
    /// the normal of its frame.
    pub(super) fn tapered(
        &mut self,
        e: &Extrude,
        prisms: Vec<(&ResolvedFrame, (Shape, NameRegistry))>,
    ) -> Result<Vec<(Shape, NameRegistry)>, ProfileError> {
        let (frames, parts): (Vec<_>, Vec<_>) = prisms.into_iter().unzip();
        let depth = match e.extent {
            // The kernel leaves a face alone below about 0.006 degrees.
            ExtrudeExtent::Blind { depth } if e.taper.abs() >= 1e-4 => depth,
            _ => return Ok(parts),
        };
        let groups: Vec<Tilted> = frames
            .iter()
            .zip(&parts)
            .map(|(frame, (solid, _))| {
                let pull = frame.normal * depth.signum();
                Tilted {
                    solid: solid.clone(),
                    faces: sides(solid, &pull),
                    pull,
                    neutral: frame.origin,
                }
            })
            .collect();
        let tilted = tilt_all(&groups, -e.taper, self.handle_drag).map_err(|failure| match self
            .explain_tilt(&groups, -e.taper, failure)
        {
            DraftFacesError::TooSteep { builds } => ProfileError::TaperTooFar { builds: -builds },
            DraftFacesError::Kernel => ProfileError::Taper,
            _ => ProfileError::TaperCurved,
        })?;
        let carry = |((draft, result), (_, mut names)): (_, (Shape, NameRegistry))| {
            names.apply_history(&draft, &result);
            (result, names)
        };
        Ok(tilted.into_iter().zip(parts).map(carry).collect())
    }

    /// Why not all of `groups` tilt by `angle`, trying smaller angles within the walk's diagnosis time.
    fn explain_tilt(&mut self, groups: &[Tilted], angle: f64, failure: Failure) -> DraftFacesError {
        if let Failure::Surface(error) = failure {
            return error;
        }
        // A handle drag rebuilds every frame, so the trials wait for its release.
        if self.handle_drag {
            return DraftFacesError::Kernel;
        }
        let started = self.sources.now();
        let error = self.tilt_that_builds(groups, angle);
        let spent = self.sources.now().duration_since(started);
        self.diagnosis_left = self.diagnosis_left.saturating_sub(spent);
        error
    }

    /// The largest angle tried below `angle` that tilts all of `groups`, or why one tilts at none.
    fn tilt_that_builds(&self, groups: &[Tilted], angle: f64) -> DraftFacesError {
        let started = self.sources.now();
        let mut failed = angle.abs().to_degrees();
        let mut builds: Option<f64> = None;
        for _ in 0..ANGLE_TRIALS {
            let trial = round_down(f64::midpoint(builds.unwrap_or(0.0), failed));
            let time_left = self.sources.now().duration_since(started) < self.diagnosis_left;
            if trial <= builds.unwrap_or(0.0) || !time_left {
                break;
            }
            match tilt_all(groups, trial.to_radians().copysign(angle), false) {
                Ok(_) => builds = Some(trial),
                Err(Failure::Angle) => failed = trial,
                Err(Failure::Surface(error)) => return error,
            }
        }
        builds.map_or(DraftFacesError::Kernel, |degrees| {
            #[allow(clippy::cast_possible_truncation, reason = "at most 89 degrees")]
            let builds = (degrees.copysign(angle) * 100.0).round() as i32;
            DraftFacesError::TooSteep { builds }
        })
    }
}

/// Every solid of `groups` with its faces tilted by `angle` radians, or why the first that fails does.
fn tilt_all(
    groups: &[Tilted],
    angle: f64,
    quick: bool,
) -> Result<Vec<(FaceDraft, Shape)>, Failure> {
    groups
        .iter()
        .map(|group| group.tilt(angle, quick))
        .collect()
}

/// `degrees` rounded down to whole degrees, or to tenths below 2.
fn round_down(degrees: f64) -> f64 {
    if degrees >= 2.0 {
        degrees.floor()
    } else {
        (degrees * 10.0).floor() / 10.0
    }
}

/// The history of a tilted solid in a body whose other solids are `beside`.
/// A body extruded from a face of another shares that face, so its name also stays where it was.
struct BesideOthers<'a> {
    draft: &'a FaceDraft,
    beside: ShapeMap<()>,
}

impl ShapeHistory for BesideOthers<'_> {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        let mut images = self.draft.modified(sub);
        if self.beside.get(sub).is_some() {
            images.push(sub.clone());
        }
        images
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        self.draft.generated(sub)
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.draft.is_deleted(sub)
    }
}

/// The faces of the prism `solid` other than the two across `pull`.
fn sides(solid: &Shape, pull: &Vector3<f64>) -> Vec<(usize, Face)> {
    let across = |face: &Face| {
        matches!(face.surface_type(), Some(SurfaceType::Plane { normal })
            if Vector3::from(normal).dot(pull).abs() > 0.5)
    };
    solid
        .faces()
        .filter(|face| !across(face))
        .enumerate()
        .collect()
}

fn holds(solid: &Shape, face: &Shape) -> bool {
    solid.faces().any(|f| Shape::from_face(&f).is_same(face))
}

/// Why a tilt gave no body.
#[derive(Clone, Copy)]
enum Failure {
    /// The surface of a face tilts at no angle.
    Surface(DraftFacesError),
    /// The faces meet no more, or the kernel built a body turned inside out.
    Angle,
}

impl Tilted {
    /// The solid with its faces tilted by `angle` radians, whose validity goes unchecked when `quick`.
    fn tilt(&self, angle: f64, quick: bool) -> Result<(FaceDraft, Shape), Failure> {
        let Ok(pull) = kernel_direction(&self.pull) else {
            return Err(Failure::Angle);
        };
        let faces: Vec<&Face> = self.faces.iter().map(|(_, face)| face).collect();
        let neutral = kernel_point(&self.neutral);
        let draft = FaceDraft::new(&self.solid, &faces, &pull, angle, &neutral);
        let result = draft.shape().map_err(|error| match error {
            FaceDraftError::Face {
                face,
                chain: Some(chain),
            } => Failure::Surface(self.untiltable(chain, &face)),
            _ => Failure::Angle,
        })?;
        // The kernel's checks can crash on a solid without volume, so they run only on one that has some.
        let sound = result.volume() > 0.0
            && !self.solid.edges().any(|edge| turns(&edge, &draft))
            && (quick
                || (result.shells_are_closed()
                    && result.is_valid()
                    && !crosses_itself(&self.solid, &result)));
        if sound {
            Ok((draft, result))
        } else {
            Err(Failure::Angle)
        }
    }

    /// Why the kernel tilts `stopped` at no angle, which it reached from the picked face at `chain`.
    fn untiltable(&self, chain: usize, stopped: &Shape) -> DraftFacesError {
        let Some((index, picked)) = self.faces.get(chain) else {
            return DraftFacesError::Kernel;
        };
        let face = index + 1;
        if !Shape::from_face(picked).is_same(stopped) {
            return DraftFacesError::Chain { face };
        }
        match picked.surface_type() {
            Some(SurfaceType::Plane { .. }) => DraftFacesError::Parallel { face },
            Some(SurfaceType::Cylinder { .. } | SurfaceType::Cone { .. }) => {
                DraftFacesError::AxisNotSquare { face }
            }
            _ => DraftFacesError::Curved { face },
        }
    }
}

/// Whether `draft` turned the circle or arc `edge` inside out, as the kernel does past the tip of a cone.
fn turns(edge: &Edge, draft: &FaceDraft) -> bool {
    let radius = |edge: &Edge, vertex: &Vertex| {
        let center = point3(&edge.circle_axis()?.location());
        Some(Point3::new(vertex.x(), vertex.y(), vertex.z()) - center)
    };
    let image = |sub: &Shape| draft.modified(sub).into_iter().next();
    let around = || {
        let (start, _) = edge.endpoints()?;
        let turned = image(&Shape::from_edge(edge))?.as_edge()?;
        let before = radius(edge, &start)?;
        let after = radius(&turned, &image(&Shape::from_vertex(&start))?.as_vertex()?)?;
        let center = |edge: &Edge| Some(point3(&edge.circle_axis()?.location()));
        // The ends of an arc on a wall that stays may run far around its circle, a turned one lands opposite.
        let stays = (center(&turned)? - center(edge)?).norm() < SAME
            && (after.norm() - before.norm()).abs() < SAME
            && (after + before).norm() > SAME;
        Some(!stays && after.dot(&before) <= 0.0)
    };
    around().unwrap_or(false)
}
