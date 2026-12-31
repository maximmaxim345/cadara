use super::extrude::plane_square;
use super::naming::insert_told_apart;
use super::{compound_of, point3, unify_same_domain, WalkState};
use crate::body::{Body, BodyId, Heir};
use crate::operation::sketch::SketchPlane;
use crate::operation::split::{Split, SplitTool};
use crate::step_error::{PlaneError, SplitError, StepWarning};
use crate::topo::name::{NameTag, SplitSide, SubshapeKind, TopoName, NOISE};
use crate::topo::registry::{subshapes_of_kind, NameRegistry};
use crate::topo::split_pieces::SplitPiece;
use nalgebra::{Point3, Vector3};
use occara::geom::{Transformation, Vector};
use occara::shape::{Face, Shape, ShapeHistory, ShapeOperation};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// How far the volumes of the pieces may lie from that of the whole body, as a share of it. The
/// pieces of springs, threads and swept bars add up to within 0.00001.
const PIECES_TOLERANCE: f64 = 0.0001;

/// How far a flat cut moves along its normal when the kernel can't cut right where it lies. The
/// kernel sometimes loses a stretch of the cut line, like on a leaning wall where the plane runs
/// through the end of the edge around a round boss, and finds all of it this far away. A tenth of
/// the kernel's own precision, so no point of a piece counts as moved.
const SIDESTEP: f64 = 1e-8;

/// The face a Split cuts with.
struct Cutter {
    face: Face,
    shape: Shape,
    /// A point and the normal of a flat face, whose plane cuts without end.
    flat: Option<(Point3<f64>, Vector3<f64>)>,
    /// The picked face, which may belong to one of the bodies.
    picked: Option<Shape>,
}

/// A body cut in at least two pieces.
struct Cut {
    op: ShapeOperation,
    /// The face it was cut with.
    with: Shape,
    pieces: Vec<Shape>,
}

/// One piece of a split body.
struct Piece {
    shape: Shape,
    side: SplitSide,
    rank: Vec<usize>,
    centroid: [f64; 3],
}

/// The name of what a piece is known by, with its place in registration order.
type KnownBy = (usize, TopoName);

/// A face, edge or vertex the whole body had.
struct Old {
    /// Its [`TopoName::unsplit`] name.
    name: TopoName,
    /// Where the name stands in registration order.
    place: usize,
    shape: Shape,
}

impl WalkState<'_> {
    #[allow(clippy::too_many_lines)]
    pub(super) fn apply_split(&mut self, step: Uuid, s: &Split) {
        let Some(tool) = &s.tool else {
            return;
        };
        let Some(targets) = self.distinct_bodies(&s.bodies) else {
            self.lose_bodies(step, &s.bodies);
            self.fail(step, SplitError::MissingBody);
            return;
        };
        if targets.is_empty() {
            return;
        }
        let cutter = match self.cutter(tool, &targets) {
            Ok(cutter) => cutter,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let mut solids: Vec<Shape> = self.bodies.bodies().into_iter().map(|b| b.shape).collect();
        let mut names = self.names.clone();
        let mut cuts = Vec::new();
        let mut parted = NameRegistry::default();
        let mut known = Vec::new();
        let mut heirs = Vec::new();
        let mut missed = 0;
        for body in &targets {
            let Cut { op, with, pieces } = match cutter.cut(&body.shape) {
                Ok(Some(cut)) => cut,
                Ok(None) => {
                    missed += 1;
                    continue;
                }
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            };
            solids.retain(|solid| !solid.is_same(&body.shape));
            let others = solids.len();
            solids.extend(pieces.iter().cloned());
            names.apply_history(&op, &compound_of(&solids));
            solids.truncate(others);

            let mut sections = op.modified(&with);
            if sections.is_empty() {
                sections.push(with);
            }
            let kept = kept_side(&cutter, body);
            let pieces: Vec<Piece> = pieces
                .into_iter()
                .map(|shape| Piece {
                    side: side_of(&shape, &sections, &cutter.face),
                    rank: names.rank(&shape),
                    centroid: NameRegistry::fingerprint(&shape).centroid,
                    shape,
                })
                .collect();
            let (known_by, alone) = self.known_by(&pieces, &names, &cutter);
            known.extend(pieces.iter().zip(&known_by).zip(alone).filter_map(
                |((piece, known_by), mut faces)| {
                    faces.sort_unstable();
                    let (_, known_by) = known_by.as_ref()?;
                    (!faces.is_empty()).then(|| SplitPiece {
                        step,
                        side: piece.side,
                        whole: body.id.seed.clone(),
                        faces,
                        known_by: known_by.clone(),
                    })
                },
            ));
            let mut pieces: Vec<(Piece, Option<KnownBy>)> =
                pieces.into_iter().zip(known_by).collect();
            // By what each piece is known by, as any other face may move to another piece with the cut.
            pieces.sort_by(|(a, a_known), (b, b_known)| {
                let order = |piece: &Piece, known_by: &Option<KnownBy>| {
                    let place = known_by.as_ref().map(|(place, _)| *place);
                    (piece.side != kept, place.is_none(), place)
                };
                (order(a, a_known), &a.rank)
                    .cmp(&(order(b, b_known), &b.rank))
                    .then_with(|| super::naming::apart(a.centroid, b.centroid))
            });
            let mut unknown = [0; 2];
            for (order, (Piece { shape, side, .. }, known_by)) in pieces.into_iter().enumerate() {
                let known_by = known_by.map(|(_, name)| name);
                let index = known_by.is_none().then(|| {
                    let count = &mut unknown[usize::from(side == SplitSide::Back)];
                    *count += 1;
                    *count - 1
                });
                let cut = TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SplitCut { side, index },
                    parents: body.id.seed.iter().chain(&known_by).cloned().collect(),
                };
                if order == 0 {
                    heirs.push((cut.untwined(), body.id.clone()));
                }
                let copy = (order > 0).then(|| shape.copy_op());
                for (face, order, neighbor) in cut_faces(&names, &shape) {
                    let Some(face) = copy.as_ref().map_or(Some(face.clone()), |c| c.image(&face))
                    else {
                        continue;
                    };
                    let cut = cut.clone();
                    match neighbor {
                        Some(neighbor) => cuts.push((cut.beside(neighbor), Vec::new(), face)),
                        None => cuts.push((cut, order, face)),
                    }
                }
                let Some(copy) = copy else {
                    solids.push(shape);
                    continue;
                };
                let Ok(copied) = copy.shape() else {
                    self.fail(step, SplitError::Kernel);
                    return;
                };
                // The piece keeps none of the old names, so a pick can't jump onto it when the cut moves.
                parted.insert_images(&names, &shape, &copy, |name| TopoName {
                    step,
                    kind: name.kind,
                    tag: NameTag::SplitOff { side, index },
                    parents: std::iter::once(name).chain(&known_by).cloned().collect(),
                });
                solids.push(copied);
            }
        }
        if missed == targets.len() {
            self.fail(step, SplitError::Misses);
            return;
        }
        if missed > 0 {
            self.warnings.push(StepWarning {
                step,
                message: "The cut doesn't pass all the way through a body, so it stays whole."
                    .into(),
                accept: vec![],
                pick_again: None,
                only_here: false,
            });
        }
        // First of the parted names, so a piece is known by its cut face whatever else merges into that face.
        insert_told_apart(&mut names, &cuts);
        names.merge(parted);
        names.add_split_pieces(known);
        let model = compound_of(&solids);
        names.retain_in(&model);
        self.names = names;
        let before = self.body.clone();
        // No material goes, whichever faces merge.
        let whole = self.volume_of(&before);
        let agrees = |volume: f64| (volume - whole).abs() <= whole * PIECES_TOLERANCE;
        self.body = unify_same_domain(&mut self.names, model, &before, &self.volumes, agrees);
        self.heir = Some(Heir::Each(heirs));
    }

    /// What each of `pieces` is known by, with its place in registration order: a face no other
    /// piece has, else such an edge, else such a vertex, else a face no other piece on its side has,
    /// `None` for a piece without any of them. Beside it, the faces no other piece on each one's side has.
    fn known_by(
        &self,
        pieces: &[Piece],
        names: &NameRegistry,
        cutter: &Cutter,
    ) -> (Vec<Option<KnownBy>>, Vec<Vec<TopoName>>) {
        let mut known_by: Vec<Option<KnownBy>> = vec![None; pieces.len()];
        let everywhere = |_: &Piece, _: &Piece| true;
        let faces = old_subshapes(names, pieces, SubshapeKind::Face);
        let alone_on_side = alone(pieces, &faces, |a, b| a.side == b.side);
        let mut know = |old: &[Vec<Old>], alone: &[Vec<usize>]| {
            for ((known, old), alone) in known_by.iter_mut().zip(old).zip(alone) {
                if known.is_none() {
                    *known = self.lasting(alone.iter().map(|&index| &old[index]), cutter);
                }
            }
            known_by.iter().all(Option::is_some)
        };
        if !know(&faces, &alone(pieces, &faces, everywhere)) {
            for kind in [SubshapeKind::Edge, SubshapeKind::Vertex] {
                let old = old_subshapes(names, pieces, kind);
                if know(&old, &alone(pieces, &old, everywhere)) {
                    break;
                }
            }
            know(&faces, &alone_on_side);
        }
        let alone_on_side = alone_on_side.iter().zip(&faces).map(|(alone, faces)| {
            let alone = alone.iter().map(|&index| &faces[index].name);
            alone
                .filter(|name| !name.holds_order_index())
                .cloned()
                .collect()
        });
        (known_by, alone_on_side.collect())
    }

    /// The one of `old` that most likely stays on its piece: one of the earliest step, as what is
    /// added later must not take its place, then the farthest from the cut, which stays the farthest
    /// while the cut passes others, then the first by name.
    fn lasting<'a>(&self, old: impl Iterator<Item = &'a Old>, cutter: &Cutter) -> Option<KnownBy> {
        let made = |name: &TopoName| {
            self.snapshots
                .iter()
                .position(|(step, _)| *step == name.step)
        };
        let mut own: Vec<(Option<usize>, &Old)> = old
            .filter(|old| old.name.kind != SubshapeKind::Face || !old.name.holds_order_index())
            .map(|old| (made(&old.name), old))
            .collect();
        let mut measured = HashMap::new();
        loop {
            let earliest = own.iter().map(|(made, _)| *made).min()?;
            let mut best: Vec<&Old> = own
                .iter()
                .filter(|(made, _)| *made == earliest)
                .map(|(_, old)| *old)
                .collect();
            if best.len() > 1 {
                let apart: Vec<f64> = best
                    .iter()
                    .map(|old| cutter.distance_to(&old.shape, &mut measured))
                    .collect();
                let farthest = apart.iter().copied().fold(0.0, f64::max);
                let mut apart = apart.into_iter();
                best.retain(|_| apart.next().is_some_and(|d| d > farthest - NOISE));
            }
            let first = best.into_iter().min_by(|a, b| a.name.cmp(&b.name))?;
            if self.keeps_its_number(&first.name) {
                return Some((first.place, first.name.clone()));
            }
            own.retain(|(_, old)| old.name != first.name);
        }
    }

    /// Whether the edge or vertex `name` has no place among others, or nothing else in the model is
    /// numbered alike, so its place can't move on to the next one.
    fn keeps_its_number(&self, name: &TopoName) -> bool {
        !name.holds_order_index()
            || self
                .names
                .entries()
                .iter()
                .filter(|(other, _)| other.unsplit().alike_but_order(name))
                .nth(1)
                .is_none()
    }

    /// The bodies `ids` find, each once, `None` when one is gone.
    pub(super) fn distinct_bodies(&self, ids: &[BodyId]) -> Option<Vec<Body>> {
        let mut bodies: Vec<Body> = Vec::new();
        for id in ids {
            let body = self.bodies.body(id)?;
            if bodies.iter().all(|b| b.id != body.id) {
                bodies.push(body.clone());
            }
        }
        Some(bodies)
    }

    /// The face `tool` cuts `targets` with, reaching past all of them where its surface goes on.
    fn cutter(&self, tool: &SplitTool, targets: &[Body]) -> Result<Cutter, SplitError> {
        let shapes: Vec<Shape> = targets.iter().map(|body| body.shape.clone()).collect();
        let around = compound_of(&shapes);
        let plane = match tool {
            SplitTool::World(plane) => SketchPlane::World(*plane),
            SplitTool::Datum(id) => SketchPlane::Datum(*id),
            SplitTool::Face(reference) => {
                let picked = self
                    .names
                    .resolve_nearest(reference)
                    .ok_or(PlaneError::MissingFace)?;
                let whole = picked
                    .as_face()
                    .ok_or(PlaneError::MissingFace)?
                    .whole_surface(&around)
                    .ok_or(SplitError::Kernel)?;
                // A boolean may write into its arguments, and a spline face is the picked face itself.
                let shape = Shape::from_face(&whole)
                    .deep_copy()
                    .map_err(|_| SplitError::Kernel)?;
                return Cutter::new(shape, Some(picked.clone())).ok_or(SplitError::Kernel);
            }
        };
        let frame = self.resolve_sketch_plane(&plane)?;
        let (min, max) = around.enclosing_box().ok_or(SplitError::Kernel)?;
        let corners: Vec<Point3<f64>> = (0..8)
            .map(|corner| {
                Point3::from(std::array::from_fn(|i| {
                    if corner >> i & 1 == 0 {
                        min[i]
                    } else {
                        max[i]
                    }
                }))
            })
            .collect();
        let shape =
            plane_square((frame.origin, frame.normal), &corners, 1.0).ok_or(SplitError::Kernel)?;
        Cutter::new(shape, None).ok_or(SplitError::Kernel)
    }
}

impl Cutter {
    fn new(shape: Shape, picked: Option<Shape>) -> Option<Self> {
        let face = shape.as_face()?;
        let flat = face.surface().as_plane().map(|plane| {
            let at: [f64; 3] = plane.location().get_coordinates().into();
            let normal: [f64; 3] = plane.axis().get_components().into();
            (Point3::from(at), Vector3::from(normal))
        });
        Some(Self {
            face,
            shape,
            flat,
            picked,
        })
    }

    /// `body` in pieces, `None` when the cut doesn't pass through it.
    fn cut(&self, body: &Shape) -> Result<Option<Cut>, SplitError> {
        let first = cut_with(body, self.shape.clone());
        if matches!(first, Ok(Some(_))) {
            return first;
        }
        if let Some(plane) = self.flat.filter(|plane| lies_on_both_sides(body, *plane)) {
            let aside = [SIDESTEP, -SIDESTEP].into_iter().find_map(|distance| {
                let with = moved(&self.shape, plane.1 * distance)?;
                cut_with(body, with).ok().flatten()
            });
            if aside.is_some() {
                return Ok(aside);
            }
        } else if matches!(first, Ok(None)) {
            return Ok(None);
        }
        Err(if body.self_intersects() {
            SplitError::CrossesItself
        } else {
            SplitError::Kernel
        })
    }

    /// How far `sub` stays from the cut, by its corners, whose distances `measured` holds by their
    /// coordinates. The distance of the faces themselves takes the kernel ten milliseconds each when
    /// both are curved.
    fn distance_to(&self, sub: &Shape, measured: &mut HashMap<[u64; 3], f64>) -> f64 {
        sub.vertices()
            .map(|corner| {
                let point = corner.point();
                let at = [point.x(), point.y(), point.z()];
                if let Some((on, normal)) = self.flat {
                    return normal.dot(&(Point3::from(at) - on)).abs();
                }
                *measured.entry(at.map(f64::to_bits)).or_insert_with(|| {
                    let distance = Shape::from_vertex(&corner).distance(&self.shape);
                    distance.map_or(f64::INFINITY, |distance| distance.value)
                })
            })
            .reduce(f64::min)
            .filter(|distance| distance.is_finite())
            .unwrap_or(0.0)
    }
}

/// `body` cut `with` a face as the kernel does it, `None` when it stays in one piece.
fn cut_with(body: &Shape, with: Shape) -> Result<Option<Cut>, SplitError> {
    let op = body.split_op(std::slice::from_ref(&with));
    let pieces = op.shape().map_err(|_| SplitError::Kernel)?.solids();
    if pieces.len() < 2 {
        return Ok(None);
    }
    if !adds_up(&pieces, body) {
        return Err(SplitError::Kernel);
    }
    Ok(Some(Cut { op, with, pieces }))
}

/// `shape` moved by `by`, `None` when the kernel can't move it.
fn moved(shape: &Shape, by: Vector3<f64>) -> Option<Shape> {
    let by = Transformation::translation(&Vector::new(by.x, by.y, by.z));
    let op = shape.transform_op(&by);
    op.shape().ok()
}

/// Whether edges of `body` lie on both sides of the plane at `on`, so the plane passes through it.
fn lies_on_both_sides(body: &Shape, (on, normal): (Point3<f64>, Vector3<f64>)) -> bool {
    let (mut below, mut above) = (false, false);
    for point in body.edges().filter_map(|edge| edge.sample(9)).flatten() {
        let side = normal.dot(&(point3(&point) - on));
        below |= side < -NOISE;
        above |= side > NOISE;
    }
    below && above
}

/// The side whose piece stays `body`: the one the cutter faces, or the material behind a face of `body` itself.
fn kept_side(cutter: &Cutter, body: &Body) -> SplitSide {
    let own = cutter.picked.as_ref().is_some_and(|picked| {
        body.shape
            .faces()
            .any(|face| Shape::from_face(&face).is_same(picked))
    });
    if own {
        SplitSide::Back
    } else {
        SplitSide::Front
    }
}

/// The side of `cutter` the solid `piece` lies on, read where one of its faces lies on a section.
fn side_of(piece: &Shape, sections: &[Shape], cutter: &Face) -> SplitSide {
    let against = piece
        .faces()
        .filter(|face| {
            let face = Shape::from_face(face);
            sections.iter().any(|section| section.is_same(&face))
        })
        .find_map(|face| {
            let at = face
                .edges()
                .find_map(|edge| edge.sample(3)?.into_iter().nth(1))?;
            let (ax, ay, az) = face.normal_at(&at)?.get_components();
            let (bx, by, bz) = cutter.normal_at(&at)?.get_components();
            Some(az.mul_add(bz, ax.mul_add(bx, ay * by)) < 0.0)
        });
    if against == Some(true) {
        SplitSide::Front
    } else {
        SplitSide::Back
    }
}

/// The subshapes of `kind` of each of `pieces` that `names` holds.
fn old_subshapes(names: &NameRegistry, pieces: &[Piece], kind: SubshapeKind) -> Vec<Vec<Old>> {
    let old = |shape: Shape| {
        Some(Old {
            name: names.name_of(&shape)?.unsplit(),
            place: names.place_of(&shape)?,
            shape,
        })
    };
    let of = |piece: &Piece| subshapes_of_kind(&piece.shape, kind);
    pieces
        .iter()
        .map(|piece| of(piece).into_iter().filter_map(old).collect())
        .collect()
}

/// The indices of those of each piece's `old` subshapes that no other piece has among those `beside` it.
fn alone(
    pieces: &[Piece],
    old: &[Vec<Old>],
    beside: impl Fn(&Piece, &Piece) -> bool,
) -> Vec<Vec<usize>> {
    let mut holders: HashMap<&TopoName, BTreeSet<usize>> = HashMap::new();
    for (index, old) in old.iter().enumerate() {
        for old in old {
            holders.entry(&old.name).or_default().insert(index);
        }
    }
    let alone = |piece: usize, old: &Old| {
        let mut others = holders[&old.name].iter().filter(|&&other| other != piece);
        others.all(|&other| !beside(&pieces[piece], &pieces[other]))
    };
    old.iter()
        .enumerate()
        .map(|(piece, old)| (0..old.len()).filter(|&i| alone(piece, &old[i])).collect())
        .collect()
}

/// The faces of `piece` without a name, which the Split cut, each with the sorted names of the faces
/// around it and the one of them that tells it apart from the others.
///
/// That is one no other cut face touches, and of those the one with the fewest faces around it. The top
/// of a comb runs along all its teeth, so the one tooth cut now and another one later have it alike.
fn cut_faces(names: &NameRegistry, piece: &Shape) -> Vec<(Shape, Vec<TopoName>, Option<TopoName>)> {
    let neighbors = names.neighbors(piece);
    let cut: Vec<Shape> = (piece.faces().map(|face| Shape::from_face(&face)))
        .filter(|face| names.name_of(face).is_none())
        .collect();
    let around: Vec<_> = cut.iter().map(|face| neighbors.faces_of(face)).collect();
    let told = |index: usize| {
        let others = || {
            around
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
        };
        around[index]
            .iter()
            .filter(|(name, _)| others().all(|(_, around)| !around.contains_key(*name)))
            .map(|(name, face)| (neighbors.faces_of(face).len(), name.unsplit()))
            .filter(|(_, name)| !name.holds_order_index())
            .min()
            .map(|(_, name)| name)
    };
    let told: Vec<Option<TopoName>> = (0..cut.len()).map(told).collect();
    cut.into_iter()
        .zip(&around)
        .zip(told)
        .map(|((face, around), told)| (face, around.keys().map(|n| (*n).clone()).collect(), told))
        .collect()
}

/// Whether `pieces` together hold the volume of `body`, and are sound unless `body` isn't either.
fn adds_up(pieces: &[Shape], body: &Shape) -> bool {
    // `Shape::volume` misses sound cuts through a spring by up to 0.1.
    let volume = |shape: &Shape| shape.measures().map(|m| m.volume).filter(|v| *v > 0.0);
    let volumes: Option<Vec<f64>> = pieces.iter().map(volume).collect();
    // The kernel's checks can crash on a solid without volume, so they run only after this.
    volumes.zip(volume(body)).is_some_and(|(volumes, whole)| {
        (volumes.iter().sum::<f64>() - whole).abs() <= whole * PIECES_TOLERANCE
    })
        // An imported body may be unsound already, which a cut can't mend.
        && (pieces.iter().all(Shape::is_valid) || !body.is_valid())
}
