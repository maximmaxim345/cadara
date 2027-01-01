//! The picked End face of an extrude, also when an earlier step split it into pieces.

use super::extrude::Target;
use super::split_face::holds;
use super::{compound_of, point3, WalkState};
use crate::built_model::Turned;
use crate::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use crate::operation::ModelingChange;
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{ExtentError, ProfileError, StepWarning};
use crate::topo::name::{CapSide, NameTag, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

/// The tool solids of an extrude with their names.
type Parts = Vec<(Shape, NameRegistry)>;

/// The tool solids of an extrude up to a target.
pub(super) struct UpTo {
    pub(super) parts: Parts,
    /// Whether they run against the normal, where the target lies.
    pub(super) backwards: bool,
    /// Why they run the other way than they looked first, `None` when they don't.
    pub(super) turned: Option<Turned>,
}

/// How far apart in mm two pieces still lie on one plane, and a tool still touches a piece.
const TOUCHING: f64 = 1e-6;

/// A picked end face with the pieces an earlier step split it into since.
pub(super) struct EndFace {
    /// The piece the pick stands for, `None` when it fits no single one.
    piece: Option<Shape>,
    /// Every piece the face has, just `piece` when that is flat, as its plane is all that counts.
    pieces: Vec<Shape>,
}

/// How profiles end on a curved end face an earlier step split.
pub(super) struct Landing {
    way: Way,
    /// The pieces they end on, empty when that can't be measured.
    on: Vec<Shape>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Where the whole face would have ended them.
    AsBefore,
    /// On the picked piece, past a nearer one.
    Passes,
    /// On the picked piece, which lies on the other side than the piece they met before.
    Turned,
    /// On the pieces they meet first, as they can't end on the picked one or none is.
    Elsewhere,
}

impl EndFace {
    /// What the extrude ends on: the piece the pick stands for, else every piece.
    pub(super) fn shape(&self) -> Shape {
        self.piece
            .clone()
            .unwrap_or_else(|| compound_of(&self.pieces))
    }

    /// Whether the pick fits no single piece, so that the face counts as gone where its pieces
    /// share no plane.
    pub(super) const fn is_in_pieces(&self) -> bool {
        self.piece.is_none()
    }

    /// A point on the plane the face lies on and its normal, `None` for a curved face.
    pub(super) fn plane(&self) -> Option<(Point3<f64>, Vector3<f64>)> {
        if let Some(piece) = &self.piece {
            return plane_of(piece);
        }
        let (on, normal) = plane_of(self.pieces.first()?)?;
        let shared = self.pieces.iter().all(|piece| {
            plane_of(piece).is_some_and(|(at, other)| {
                (at - on).dot(&normal).abs() < TOUCHING && normal.cross(&other).norm() < TOUCHING
            })
        });
        shared.then_some((on, normal))
    }

    /// The pieces `parts` end on.
    fn met_by(&self, parts: &Parts) -> Vec<Shape> {
        let is_end = |tag: &NameTag| {
            matches!(
                tag,
                NameTag::ExtrudeCap {
                    side: CapSide::End,
                    ..
                } | NameTag::FaceExtrudeCap { side: CapSide::End }
            )
        };
        let ends: Vec<&Shape> = parts
            .iter()
            .flat_map(|(_, names)| names.entries())
            .filter(|(name, _)| is_end(&name.untwined().tag))
            .flat_map(|(_, live)| live.iter().map(|live| &live.shape))
            .collect();
        let met = |piece: &&Shape| {
            ends.iter()
                .any(|end| end.distance(piece).is_some_and(|gap| gap.value < TOUCHING))
        };
        self.pieces.iter().filter(met).cloned().collect()
    }
}

/// What `up_to` builds up to `target`, or up to the pieces it meets first when it can't end on
/// the picked piece of `end`. Tells how it lands when `end` is a curved face an earlier step split.
pub(super) fn up_to_end(
    target: &Target,
    end: Option<&EndFace>,
    up_to: impl Fn(&Target) -> Result<UpTo, ProfileError>,
) -> Result<(UpTo, Option<Landing>), ProfileError> {
    let built = up_to(target);
    let Some(end) = end.filter(|end| end.pieces.len() > 1 && end.plane().is_none()) else {
        return Ok((built?, None));
    };
    let elsewhere = |built: UpTo| {
        let landing = Landing {
            way: Way::Elsewhere,
            on: end.met_by(&built.parts),
        };
        (built, Some(landing))
    };
    let Some(piece) = &end.piece else {
        return Ok(elsewhere(built?));
    };
    // An unsplit face would have ended the extrude on the first piece it meets.
    let unsplit = up_to(&target.with_shape(compound_of(&end.pieces)));
    match (built, unsplit) {
        (Ok(built), unsplit) => {
            let way = match unsplit {
                Ok(first) if first.backwards != built.backwards => Way::Turned,
                Ok(first) if !alike(&built.parts, &first.parts) => Way::Passes,
                _ => Way::AsBefore,
            };
            let on = vec![piece.clone()];
            Ok((built, Some(Landing { way, on })))
        }
        (Err(_), Ok(first)) => Ok(elsewhere(first)),
        (Err(error), Err(_)) => Err(error),
    }
}

impl WalkState<'_> {
    /// The end face `pick` stands for.
    pub(super) fn end_face(&self, pick: &TopoRef) -> Result<EndFace, ExtentError> {
        if let Some(face) = self.names.resolve_nearest(pick) {
            if plane_of(face).is_some() {
                return Ok(EndFace {
                    piece: Some(face.clone()),
                    pieces: vec![face.clone()],
                });
            }
        }
        self.picked_faces(std::slice::from_ref(pick))
            .pieces()
            .map(|(piece, pieces)| EndFace { piece, pieces })
            .ok_or(ExtentError::MissingEndFace)
    }

    /// The one warning of `step` for how its profiles land on `end`, `None` when all do as before.
    ///
    /// It reads the model the step starts from, and is true only once the step has built.
    pub(super) fn landing_warning(
        &mut self,
        step: Uuid,
        end: &EndFace,
        landings: &[Landing],
    ) -> Option<StepWarning> {
        let any = |way| landings.iter().any(|landing| landing.way == way);
        let this = |way| {
            if landings.iter().all(|landing| landing.way == way) {
                "this"
            } else {
                "part of this"
            }
        };
        let mut on: Vec<Shape> = Vec::new();
        if landings.iter().all(|landing| !landing.on.is_empty()) {
            for piece in landings.iter().flat_map(|landing| &landing.on) {
                if !holds(&on, piece) {
                    on.push(piece.clone());
                }
            }
        }
        // Joining the pieces can leave one part, so only the first sentence names a part.
        let message = if any(Way::Elsewhere) {
            let place = match on.as_slice() {
                [] => "may end elsewhere".into(),
                [piece] => self.part_of_piece(end, piece).map_or_else(
                    || "ends on one of its pieces".into(),
                    |part| format!("ends on its piece on {part}"),
                ),
                several => format!("ends on {} of its pieces", several.len()),
            };
            format!("so this {place}. Check it.")
        } else if any(Way::Turned) {
            let this = this(Way::Turned);
            format!("so {this} now runs the other way. Pick the other piece to turn it back.")
        } else if any(Way::Passes) {
            let this = this(Way::Passes);
            format!("and {this} passes its nearer piece and ends on the farther one. Pick the nearer piece to end there.")
        } else {
            return None;
        };
        // One pick can't stand for several pieces, so then only another pick ends the warning.
        let now = match on.as_slice() {
            [piece] => self.names.neighbors(&self.body).placed_reference(piece),
            _ => None,
        };
        Some(StepWarning {
            step,
            message: format!("An earlier step split the end face, {message}"),
            accept: now
                .map(|now| ModelingTransaction::Edit {
                    step_id: step,
                    change: ModelingChange::Extrude(ExtrudeChange::SetExtent(
                        ExtrudeExtent::UpToFace(Box::new(now)),
                    )),
                })
                .into_iter()
                .collect(),
            pick_again: Some(ProfileError::Extent(ExtentError::MissingEndFace).into()),
            only_here: false,
        })
    }

    /// The name of the part `piece` of `end` lies on, `None` when that doesn't tell it from the others.
    fn part_of_piece(&mut self, end: &EndFace, piece: &Shape) -> Option<String> {
        let part = self.parts_holding(std::slice::from_ref(piece)).pop()?;
        let others: Vec<Shape> = end
            .pieces
            .iter()
            .filter(|other| !other.is_same(piece))
            .cloned()
            .collect();
        (!self.parts_holding(&others).contains(&part)).then_some(part)
    }
}

/// A point on the plane of `face` and its normal, `None` when it isn't flat.
fn plane_of(face: &Shape) -> Option<(Point3<f64>, Vector3<f64>)> {
    let plane = face.as_face()?.surface().as_plane()?;
    let (x, y, z) = plane.axis().get_components();
    Some((point3(&plane.location()), Vector3::new(x, y, z)))
}

/// Whether two tools from the same profiles toward the same side end on the same faces, which their volumes tell.
fn alike(a: &Parts, b: &Parts) -> bool {
    let volume = |parts: &Parts| parts.iter().map(|(part, _)| part.volume()).sum::<f64>();
    let (a, b) = (volume(a), volume(b));
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}
