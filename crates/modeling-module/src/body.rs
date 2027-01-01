//! Body identity across rebuilds: solids match earlier bodies by face names, the piece of a split
//! with the oldest names keeps the identity, and every new body records the body it came from.

use crate::operation::sketch::SketchRegion;
use crate::topo::name::{CurveFragmentKey, Fingerprint, GeometryKey, NameTag, RegionKey, TopoName};
use crate::topo::registry::NameRegistry;
use crate::topo::split_pieces::SplitPieces;
use occara::shape::Shape;
use occara::step::Srgb;
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use uuid::Uuid;

/// Persistent identity of one body: the step that first created it and the
/// smallest name among its faces then, which edits to sibling bodies keep.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyId {
    pub step: Uuid,
    /// `None` for a body without named faces.
    pub seed: Option<TopoName>,
    /// Orders the bodies of `step` with the same seed.
    pub index: u32,
}

/// What tells a picked piece of a cut body from the other pieces of that body.
///
/// Which piece keeps the body's id depends on the order its faces were named in, so an id may
/// name another piece after a curve of the body or of the cut was drawn again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PieceMark {
    pub body: BodyId,
    /// Faces no other piece held all of, named as before any cut, with a cut face of each Split that made the piece.
    pub faces: Vec<TopoName>,
    /// The center of the piece as the fingerprint of a point, for when `faces` don't tell it from
    /// every other piece. `None` only for a solid the kernel gives no center of.
    pub center: Option<Fingerprint>,
}

/// The center of `solid` as the fingerprint of a point.
fn center(solid: &Shape) -> Option<Fingerprint> {
    let measured = solid.measures()?;
    Some(Fingerprint {
        centroid: measured.center,
        size: 0.0,
        geometry: GeometryKey::Point,
    })
}

/// Puts the id `now` gives in place of each of `bodies`, `None` keeping it, and keeps one of
/// those that are the same body then.
pub fn replace_ids(bodies: &mut Vec<BodyId>, now: impl Fn(&BodyId) -> Option<BodyId>) {
    let ids: Vec<BodyId> = bodies
        .iter()
        .map(|id| now(id).unwrap_or_else(|| id.clone()))
        .collect();
    if ids != *bodies {
        bodies.clear();
        for id in ids {
            if !bodies.contains(&id) {
                bodies.push(id);
            }
        }
    }
}

/// A part of the document: one body of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PartId {
    Body(BodyId),
}

/// A color an imported file gives (`docs/specs/materials.md` section 1, Import).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileColor {
    pub color: Srgb,
    /// Name of the file.
    pub file: String,
}

/// What a step says of a body it is about to create.
#[derive(Debug, Clone, Default)]
pub(crate) struct Given {
    pub label: Option<String>,
    pub color: Option<FileColor>,
}

/// One connected solid of the built model.
#[derive(Debug, Clone)]
pub struct Body {
    pub id: BodyId,
    /// Number of its default `Part N` name, counted up from the part number
    /// of its step, else the lowest one no body or step holds.
    pub number: u32,
    /// Name the imported file gives the body's part.
    pub label: Option<String>,
    /// Color the imported file gives it, or the body it came from.
    pub file_color: Option<FileColor>,
    pub shape: Shape,
    /// Sorted untwined names of the body's faces, so body ids match those saved before twins.
    /// Shared from step to step while they stay the same.
    pub(crate) faces: Arc<[TopoName]>,
}

impl Body {
    /// Whether it has a face of the gear `step`.
    #[must_use]
    pub fn has_gear(&self, step: Uuid) -> bool {
        use crate::topo::name::NameTag;
        self.faces.iter().any(|face| {
            face.step == step
                && matches!(
                    face.tag,
                    NameTag::GearTooth { .. } | NameTag::GearEnd { .. }
                )
        })
    }

    /// The name shown until the user names the body: its label, else `Part N`.
    #[must_use]
    pub fn default_name(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| format!("{} {}", texts::untranslated("Part"), self.number))
    }
}

/// How the bodies of a walk came to be, to find a body whose identity changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origins {
    /// Each body a step created, with its face names as that step left them.
    created: Vec<(BodyId, Vec<TopoName>)>,
    outlines: Vec<Arc<Outline>>,
    /// Each body a cut left beside the one that kept the id, with that id.
    cut_from: Vec<(BodyId, BodyId)>,
    /// A new body, with the body it was cut from or a body Pattern or Mirror copied
    /// (`docs/specs/materials.md` section 3).
    came_from: Vec<(BodyId, BodyId)>,
    /// The bodies of the part with their face names, while the model holds only one of them.
    part: Vec<(BodyId, Vec<TopoName>)>,
    /// What the pieces of the Splits are known by.
    split: SplitPieces,
}

/// What tells a body apart from the others of its part.
pub(crate) trait Known {
    fn id(&self) -> &BodyId;
    /// Sorted.
    fn faces(&self) -> &[TopoName];
}

impl Known for Body {
    fn id(&self) -> &BodyId {
        &self.id
    }

    fn faces(&self) -> &[TopoName] {
        &self.faces
    }
}

impl Known for (BodyId, Vec<TopoName>) {
    fn id(&self) -> &BodyId {
        &self.0
    }

    fn faces(&self) -> &[TopoName] {
        &self.1
    }
}

/// The piece a picked body and its [`PieceMark`] lead to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Marked<'a> {
    /// The stored id stands, unless a changed region may have made it another piece's: the body has
    /// no mark, no cut splits it any more, or its mark says nothing against the piece with that id.
    ById,
    /// The mark is on this piece only.
    On(&'a Body),
    /// The marked faces and the marked center are on no piece, or on several.
    Unclear,
}

/// Bodies grouped by the body they were one with before cuts.
pub(crate) struct Pieces<'a> {
    origins: &'a Origins,
    bodies: &'a [Body],
    /// The body standing for the group of each of `bodies`.
    groups: Vec<&'a BodyId>,
    /// The faces of each of `bodies`, named as before any cut.
    faces: Vec<OnceCell<BTreeSet<TopoName>>>,
    centers: Vec<OnceCell<Option<Fingerprint>>>,
}

/// One region a step swept, as it was picked and as the sketch draws it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Outline {
    step: Uuid,
    picked: RegionKey,
    now: Vec<CurveFragmentKey>,
    /// The regions left unpicked that share a curve with this one.
    neighbors: Vec<RegionKey>,
}

/// A region a curve was deleted around since it was picked, or drawn again.
#[derive(Debug, Clone)]
struct ChangedRegion {
    outline: Arc<Outline>,
    /// The curves around it now that were not when it was picked.
    added: Vec<Uuid>,
    /// Whether it lost as many curves as it gained, as after drawing some again.
    replaced: bool,
}

/// The profile curve a side face is swept from, with the path curve it follows in a sweep.
const fn swept(tag: &NameTag) -> Option<(&CurveFragmentKey, Option<&CurveFragmentKey>)> {
    match tag {
        NameTag::ExtrudeSide { boundary } => Some((boundary, None)),
        NameTag::SweepSide { profile, path } => Some((profile, Some(path))),
        _ => None,
    }
}

/// How many curves of `a` are in `b`.
fn shared(a: &[CurveFragmentKey], b: &[CurveFragmentKey]) -> usize {
    a.iter().filter(|curve| b.contains(curve)).count()
}

/// Whether two outlines share more than half the curves of each.
fn alike(a: &[CurveFragmentKey], b: &[CurveFragmentKey]) -> bool {
    let shared = shared(a, b);
    2 * shared > a.len() && 2 * shared > b.len()
}

/// The name a face had before cuts gave parts of it to other pieces.
fn uncut(name: &TopoName) -> TopoName {
    name.rebuilt(TopoName::uncut, |name, mut parents| {
        parents.sort_unstable();
        name.with(name.tag.clone(), parents)
    })
}

fn all_uncut(faces: &[TopoName]) -> BTreeSet<TopoName> {
    faces.iter().map(uncut).collect()
}

/// Whether some face of `a` was one face with some face of `b` before the cuts since.
fn share_uncut(a: &[TopoName], b: &[TopoName]) -> bool {
    !all_uncut(a).is_disjoint(&all_uncut(b))
}

/// Whether `face` or a parent of it passes `test`.
fn descends(face: &TopoName, test: impl Fn(&TopoName) -> bool) -> bool {
    face.names().any(test)
}

impl Outline {
    /// Whether `face` or a parent of it was swept from this region.
    fn swept_to(&self, face: &TopoName) -> bool {
        descends(face, |face| {
            face.step == self.step
                && swept(&face.tag).map_or_else(
                    || matches!(&face.tag, NameTag::ExtrudeCap { region, .. } if *region == self.picked),
                    |(curve, _)| self.now.contains(curve),
                )
        })
    }

    /// Whether `old` or a parent of it named a face of this region that got another name when the
    /// region was redrawn or picked again.
    fn lost(&self, old: &TopoName) -> bool {
        let mut left = vec![old];
        while let Some(old) = left.pop() {
            match self.lost_itself(old) {
                Some(true) => return true,
                Some(false) => {}
                None => left.extend(&old.parents),
            }
        }
        false
    }

    /// [`Self::lost`] for `old` alone, `None` when its parents tell.
    fn lost_itself(&self, old: &TopoName) -> Option<bool> {
        if old.step != self.step {
            return None;
        }
        if let Some((gone, _)) = swept(&old.tag) {
            return Some(
                self.picked.boundary.contains(gone)
                    && !self.now.contains(gone)
                    && alike(&self.picked.boundary, &self.now),
            );
        }
        let NameTag::ExtrudeCap { region, .. } = &old.tag else {
            return None;
        };
        Some(
            *region != self.picked
                && region.sketch == self.picked.sketch
                && region.ordinal == self.picked.ordinal
                && alike(&region.boundary, &self.now)
                && !self.neighbors.iter().any(|other| {
                    alike(&region.boundary, &other.boundary)
                        || shared(&region.boundary, &other.boundary)
                            >= shared(&region.boundary, &self.now)
                }),
        )
    }

    /// Whether `now` is the face `old` named before this region was redrawn or picked again:
    /// the cap of its outline, or a side swept from its other curves in place of one that is gone.
    fn renames(&self, old: &TopoName, now: &TopoName) -> bool {
        // The parents that differ, each of which has to be such a face too.
        let mut left = vec![(old, now)];
        while let Some((old, now)) = left.pop() {
            if old.step != now.step || old.kind != now.kind {
                return false;
            }
            if let (Some((_, path)), Some((curve, held_path))) = (swept(&old.tag), swept(&now.tag))
            {
                if path == held_path && self.now.contains(curve) && self.lost(old) {
                    continue;
                }
                return false;
            }
            match (&old.tag, &now.tag) {
                (
                    NameTag::ExtrudeCap { side, .. },
                    NameTag::ExtrudeCap {
                        region: held,
                        side: held_side,
                    },
                ) => {
                    if *held != self.picked || side != held_side || !self.lost(old) {
                        return false;
                    }
                }
                (a, b) if a == b && old.parents.len() == now.parents.len() => {
                    let differ = old.parents.iter().zip(&now.parents);
                    let before = left.len();
                    left.extend(differ.filter(|(old, now)| old != now));
                    if left.len() == before {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

impl ChangedRegion {
    /// `outline` made from the `chosen` regions, each given as it is now and as it was picked,
    /// `None` while every curve picked around it is still there.
    fn of(outline: Arc<Outline>, chosen: &[(RegionKey, RegionKey)]) -> Option<Self> {
        let around = |region: &RegionKey| {
            let mut curves = region.boundary.iter();
            curves.any(|curve| outline.now.contains(curve))
        };
        let mut picked: Vec<&RegionKey> = chosen
            .iter()
            .filter(|(now, _)| around(now))
            .map(|(_, picked)| picked)
            .collect();
        picked.sort_unstable();
        picked.dedup();
        let entities = |curves: &[&CurveFragmentKey]| -> BTreeSet<Uuid> {
            curves.iter().map(|curve| curve.entity).collect()
        };
        // A curve between two of them bounds neither and sweeps no face.
        let mut times: BTreeMap<&CurveFragmentKey, u32> = BTreeMap::new();
        for curve in picked.iter().flat_map(|region| &region.boundary) {
            *times.entry(curve).or_default() += 1;
        }
        let around: Vec<&CurveFragmentKey> = times
            .into_iter()
            .filter_map(|(curve, times)| (times == 1).then_some(curve))
            .collect();
        let before = entities(&around);
        let now = entities(&outline.now.iter().collect::<Vec<_>>());
        let lost = before.difference(&now).count();
        let added: Vec<Uuid> = now.difference(&before).copied().collect();
        (lost > 0).then_some(Self {
            replaced: lost == added.len(),
            outline,
            added,
        })
    }

    /// The entries of `pieces` that may have had each other's names when the region was picked,
    /// since which one is first by its oldest faces may have been another one.
    fn may_reorder(&self, pieces: &[Ranked]) -> BTreeSet<usize> {
        let made = |face: &TopoName| face.step == self.outline.step;
        let side = |face: &TopoName| made(face) && swept(&face.tag).is_some();
        // The first of these faces of `piece`.
        let first = |piece: &Ranked, of: &dyn Fn(&TopoName) -> bool| {
            let mut faces = piece.faces.iter();
            faces
                .find(|(_, face)| descends(face, of))
                .map_or(usize::MAX, |(at, _)| *at)
        };
        let mut bodies: BTreeMap<usize, CutBody> = BTreeMap::new();
        for piece in pieces {
            let body = bodies.entry(piece.owner).or_insert(CutBody {
                touched: false,
                first_made: usize::MAX,
                first_side: usize::MAX,
            });
            let mut faces = piece.faces.iter();
            body.touched |= faces.any(|(_, face)| self.outline.swept_to(face));
            body.first_made = body.first_made.min(first(piece, &made));
            body.first_side = body.first_side.min(first(piece, &side));
        }
        let mut order: Vec<usize> = (0..pieces.len()).collect();
        order.sort_by_key(|piece| pieces[*piece].positions());
        let mut reordered = BTreeSet::new();
        for (at, second) in order.iter().enumerate() {
            for first in &order[..at] {
                let (a, b) = (&pieces[*first], &pieces[*second]);
                let (of_a, of_b) = (&bodies[&a.owner], &bodies[&b.owner]);
                if !(of_a.touched || of_b.touched) || !a.rivals(b) {
                    continue;
                }
                let kept = if a.owner == b.owner {
                    self.keeps_order(a, b, of_a.first_side)
                } else {
                    // The regions of two bodies may have been swept in the other order.
                    a.first_apart(b)
                        .is_some_and(|at| at < of_a.first_made.min(of_b.first_made))
                };
                if !kept {
                    reordered.extend([*first, *second]);
                }
            }
        }
        reordered
    }

    /// Whether `first`, now before `second` by its oldest faces, was before it when the region was
    /// picked too, for two pieces of one body. `first_side` is the oldest face swept from a side of the region.
    fn keeps_order(&self, first: &Ranked, second: &Ranked, first_side: usize) -> bool {
        let (first_at, second_at) = (first.positions(), second.positions());
        // Solids with the same names are ordered by the kernel.
        if first_at == second_at {
            return false;
        }
        let added = |face: &TopoName| {
            let mut curve = swept(&face.tag).map(|(curve, _)| curve.entity).into_iter();
            face.step == self.outline.step && curve.any(|entity| self.added.contains(&entity))
        };
        // Faces named before every side the region gives are named before a deleted curve's too.
        first.first_apart(second).is_some_and(|at| at < first_side)
            // A face of a curve drawn again was named earlier before, which only helps the piece holding it.
            || self.replaced
                && second
                    .faces
                    .iter()
                    .filter(|(at, _)| !first_at.contains(at))
                    .all(|(_, face)| !descends(face, added))
    }
}

/// What a changed region gave a body a step cut.
struct CutBody {
    /// Whether some face was swept from the region.
    touched: bool,
    /// The oldest face made by the step of the region.
    first_made: usize,
    /// The oldest of those swept from a side.
    first_side: usize,
}

/// A piece of a body a step cut.
struct Ranked<'n> {
    /// Position of the body it was cut from.
    owner: usize,
    /// Whether it got a new id.
    fresh: bool,
    /// Its faces before the step told its pieces apart, with their registration positions.
    faces: Vec<(usize, &'n TopoName)>,
}

impl Ranked<'_> {
    fn positions(&self) -> Vec<usize> {
        self.faces.iter().map(|(position, _)| *position).collect()
    }

    /// The oldest face `other` doesn't have.
    fn first_apart(&self, other: &Self) -> Option<usize> {
        let others = other.positions();
        self.positions().into_iter().find(|at| !others.contains(at))
    }

    /// Whether the order of the two decides which ids they get. New ids also depend on it for
    /// pieces of two bodies, which share the names of the faces the cut made.
    fn rivals(&self, other: &Self) -> bool {
        self.owner == other.owner
            || self.fresh && other.fresh && {
                let at = other.positions();
                self.faces.iter().any(|(position, _)| at.contains(position))
            }
    }
}

/// The body standing for the group of `id`, bodies cut from each other or holding parts of one face.
fn group<'i>(groups: &HashMap<&'i BodyId, &'i BodyId>, mut id: &'i BodyId) -> &'i BodyId {
    while let Some(next) = groups.get(id) {
        id = next;
    }
    id
}

/// The Split that made `face` as a cut face.
fn split_of(face: &TopoName) -> Option<Uuid> {
    matches!(face.tag, NameTag::SplitCut { .. }).then_some(face.step)
}

/// How many marked faces another piece should lack, so some may go or be drawn again.
const TELLING_FACES: usize = 4;

impl<'a> Pieces<'a> {
    /// The entries of `bodies` that were one with the entry `body` before cuts, itself included.
    fn of(&self, body: usize) -> Vec<usize> {
        let group = self.groups[body];
        (0..self.bodies.len())
            .filter(|other| self.groups[*other] == group)
            .collect()
    }

    fn faces(&self, body: usize) -> &BTreeSet<TopoName> {
        self.faces[body].get_or_init(|| all_uncut(&self.bodies[body].faces))
    }

    fn center(&self, body: usize) -> Option<&Fingerprint> {
        self.centers[body]
            .get_or_init(|| center(&self.bodies[body].shape))
            .as_ref()
    }

    fn position(&self, id: &BodyId) -> Option<usize> {
        self.bodies.iter().position(|body| body.id == *id)
    }

    /// The mark of the body `id`, `None` when no cut and no Split divided it.
    pub(crate) fn mark(&self, id: &BodyId) -> Option<PieceMark> {
        let body = self.position(id)?;
        let pieces = self.of(body);
        let others: Vec<&BTreeSet<TopoName>> = pieces
            .iter()
            .filter(|other| **other != body)
            .map(|other| self.faces(*other))
            .collect();
        let splits: BTreeMap<Uuid, &TopoName> = self
            .faces(body)
            .iter()
            .filter_map(|face| Some((split_of(face)?, face)))
            .filter(|(split, _)| self.origins.divided(id, *split))
            .collect();
        if others.is_empty() && splits.is_empty() {
            return None;
        }
        // Names numbered by fingerprint order may trade places themselves.
        let mut faces: Vec<(usize, &TopoName)> = self
            .faces(body)
            .iter()
            .filter(|face| !face.holds_order_index())
            .map(|face| (others.iter().filter(|o| o.contains(face)).count(), face))
            .filter(|(held, _)| *held < others.len())
            .collect();
        // Takes the faces of each step in turn, since a sketch drawn again may lose all of one step's.
        let mut of_step: HashMap<Uuid, usize> = HashMap::new();
        faces.sort();
        let mut faces: Vec<(usize, usize, &TopoName)> = faces
            .into_iter()
            .map(|(held, face)| {
                let turn = of_step.entry(face.step).or_default();
                *turn += 1;
                (held, *turn, face)
            })
            .collect();
        faces.sort();
        let mut told = vec![0; others.len()];
        let mut marked = Vec::new();
        for (_, _, face) in faces {
            let lacking = |other: &usize| !others[*other].contains(face);
            let apart: Vec<usize> = (0..others.len()).filter(lacking).collect();
            if apart.iter().any(|other| told[*other] < TELLING_FACES) {
                for other in apart {
                    told[other] += 1;
                }
                marked.push(face.clone());
            }
        }
        for (split, face) in splits {
            if marked.iter().all(|face| split_of(face) != Some(split)) {
                marked.push(face.clone());
            }
        }
        marked.sort_unstable();
        Some(PieceMark {
            body: id.clone(),
            faces: marked,
            center: self.center(body).copied(),
        })
    }

    /// The piece the body `id` was picked as, by its mark in `marks`: the only one holding all
    /// marked faces that are left, else the one at the marked center among those holding all, or
    /// faces of the most steps.
    pub(crate) fn marked(&self, id: &BodyId, marks: &[PieceMark]) -> Marked<'a> {
        let Some(mark) = marks.iter().find(|mark| mark.body == *id) else {
            return Marked::ById;
        };
        let Some(body) = self
            .origins
            .find(self.bodies, id, false)
            .and_then(|body| self.position(&body.id))
        else {
            return Marked::ById;
        };
        let pieces = self.of(body);
        if pieces.len() < 2 {
            return Marked::ById;
        }
        let holds = |piece: &usize, face: &TopoName| self.faces(*piece).contains(face);
        // A numbered cut face only says which Split made the piece.
        let telling: Vec<&TopoName> = (mark.faces.iter())
            .filter(|face| !face.holds_order_index())
            .collect();
        let left: Vec<&TopoName> = telling
            .iter()
            .copied()
            .filter(|face| pieces.iter().any(|piece| holds(piece, face)))
            .collect();
        let mut holding: Vec<usize> = pieces.clone();
        holding.retain(|piece| left.iter().all(|face| holds(piece, face)));
        if let [piece] = holding[..] {
            return Marked::On(&self.bodies[piece]);
        }
        let together = !holding.is_empty();
        if !together {
            // Faces that moved to another piece moved with their step, like a boss.
            let steps = |piece: &usize| {
                let held = left.iter().filter(|face| holds(piece, face));
                held.map(|face| face.step).collect::<BTreeSet<_>>().len()
            };
            let counts: Vec<usize> = pieces.iter().map(steps).collect();
            let most = counts.iter().max().copied();
            let of_most = pieces
                .iter()
                .zip(&counts)
                .filter(|(_, n)| Some(**n) == most);
            holding = of_most.map(|(piece, _)| *piece).collect();
        }
        if let Some(picked) = &mark.center {
            let there = |piece: &&usize| self.center(**piece).is_some_and(|at| at.matches(picked));
            let mut there = holding.iter().filter(there);
            if let (Some(piece), None) = (there.next(), there.next()) {
                return Marked::On(&self.bodies[*piece]);
            }
        }
        let stands = if together {
            // Pieces with the same names keep their ids until the order of those names changes.
            left.len() == telling.len() && holding.contains(&body)
        } else {
            holding == [body]
        };
        if stands {
            return Marked::ById;
        }
        Marked::Unclear
    }

    /// Whether the body `id` was marked as a piece of a cut or a Split that no longer divides it, so
    /// it holds more than the piece picked. Steps that are `later` than the pick say nothing.
    pub(crate) fn rejoined(
        &self,
        id: &BodyId,
        marks: &[PieceMark],
        later: impl Fn(Uuid) -> bool,
    ) -> bool {
        let Some((mark, body)) = marks
            .iter()
            .find(|mark| mark.body == *id)
            .zip(self.origins.find(self.bodies, id, false))
        else {
            return false;
        };
        let mut splits = mark.faces.iter().filter_map(split_of);
        if splits.any(|split| !later(split) && !self.origins.divided(&body.id, split)) {
            return true;
        }
        // The mark of a piece only Splits made holds nothing but their cut faces.
        let mut others = mark.faces.iter().filter(|face| split_of(face).is_none());
        let of_cut = mark.faces.is_empty() || others.next().is_some();
        of_cut && !mark.faces.iter().any(|face| later(face.step)) && !self.origins.was_cut(&body.id)
    }

    /// Whether `ids` leave out another piece of the body `id`.
    pub(crate) fn leaves_out(&self, id: &BodyId, ids: &[BodyId]) -> bool {
        self.position(id).is_some_and(|body| {
            let mut pieces = self.of(body).into_iter();
            pieces.any(|piece| !ids.contains(&self.bodies[piece].id))
        })
    }
}

impl Origins {
    /// Whether the Split `split` made the body `id` or cut another one off it.
    fn divided(&self, id: &BodyId, split: Uuid) -> bool {
        let mut made = self.came_from.iter().filter(|(new, _)| new.step == split);
        made.any(|(new, from)| new == id || from == id)
    }

    /// Whether a cut left the body `id` as one of several pieces, also when the others are gone since.
    fn was_cut(&self, id: &BodyId) -> bool {
        if (self.cut_from.iter()).any(|(piece, from)| piece == id || from == id) {
            return true;
        }
        let mut created = self.created.iter();
        let Some((_, faces)) = created.find(|(made, _)| made == id) else {
            return false;
        };
        let mut others = self.created.iter().filter(|(made, _)| made != id);
        others.any(|(_, held)| share_uncut(faces, held))
    }

    /// `bodies` with the ones that were one body before cuts together.
    pub(crate) fn pieces<'a>(&'a self, bodies: &'a [Body]) -> Pieces<'a> {
        let mut groups: HashMap<&BodyId, &BodyId> = HashMap::new();
        if bodies.len() > 1 {
            let mut holders: HashMap<TopoName, &BodyId> = HashMap::new();
            let shared: Vec<(&BodyId, &BodyId)> = self
                .created
                .iter()
                .flat_map(|(id, faces)| faces.iter().map(move |face| (uncut(face), id)))
                .filter_map(|(face, id)| Some((id, holders.insert(face, id)?)))
                .collect();
            let cut = self.cut_from.iter().map(|(piece, from)| (piece, from));
            for (a, b) in shared.into_iter().chain(cut) {
                let (a, b) = (group(&groups, a), group(&groups, b));
                if a != b {
                    groups.insert(a, b);
                }
            }
        }
        Pieces {
            origins: self,
            bodies,
            groups: bodies.iter().map(|body| group(&groups, &body.id)).collect(),
            faces: bodies.iter().map(|_| OnceCell::new()).collect(),
            centers: bodies.iter().map(|_| OnceCell::new()).collect(),
        }
    }

    /// The body of `bodies` made from the region the body `id` was made from, when a curve of
    /// that region was drawn again or the region picked again since and `id` names no face any more.
    ///
    /// `None` unless the step that made `id` made exactly one body from that region and no cut
    /// split it since: which piece kept the body's id depends on the order of the curves.
    pub(crate) fn redrawn<'a, B: Known>(&self, bodies: &'a [B], id: &BodyId) -> Option<&'a B> {
        let seed = id.seed.as_ref()?;
        let made = || self.created.iter().filter(|(made, _)| made.step == id.step);
        if made().any(|(_, faces)| faces.binary_search(seed).is_ok()) {
            return None;
        }
        let outlines: Vec<&Arc<Outline>> = self.outlines.iter().filter(|o| o.lost(seed)).collect();
        let found: Vec<&(BodyId, Vec<TopoName>)> = made()
            .filter(|(made, faces)| {
                made.index == id.index
                    && faces.iter().all(|face| face.step == id.step)
                    && outlines
                        .iter()
                        .any(|outline| faces.iter().any(|face| outline.renames(seed, face)))
            })
            .collect();
        let [(found, faces)] = found[..] else {
            return None;
        };
        let split = self
            .created
            .iter()
            .any(|(other, held)| other != found && share_uncut(faces, held));
        if split {
            return None;
        }
        bodies.iter().find(|body| body.id() == found)
    }

    /// These origins for a model holding only one of `bodies`, which still tells them all apart.
    #[must_use]
    pub fn of_one(&self, bodies: &[Body]) -> Self {
        Self {
            part: bodies
                .iter()
                .map(|body| (body.id.clone(), body.faces.to_vec()))
                .collect(),
            ..self.clone()
        }
    }

    /// The id the body stored as `id` has now, among the bodies of the part `bodies` are of.
    pub(crate) fn current<'a>(&'a self, bodies: &'a [Body], id: &BodyId) -> Option<&'a BodyId> {
        if self.part.is_empty() {
            self.find(bodies, id, true).map(Known::id)
        } else {
            self.find_known(&self.part, id, true).map(Known::id)
        }
    }

    pub(crate) const fn split_pieces(&self) -> &SplitPieces {
        &self.split
    }

    /// The body of `bodies` with identity `id`, else the only body of its step that still has the
    /// seed face of `id` and no face its step gave another body, and its index with `same_index`,
    /// else the one [`Self::redrawn`] finds.
    ///
    /// A copy's face names hold its source's face names as parents, so faces an earlier step
    /// adds to the source can make another face the copy's seed, while the old seed face stays.
    /// Else it is the piece of a Split that has the face the piece of `id` was known by.
    pub(crate) fn find<'a>(
        &self,
        bodies: &'a [Body],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a Body> {
        self.find_known(bodies, id, same_index)
    }

    fn find_known<'a, B: Known>(
        &self,
        bodies: &'a [B],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a B> {
        bodies
            .iter()
            .find(|body| body.id() == id)
            .or_else(|| self.reordered(bodies, id, same_index))
            .or_else(|| self.redrawn(bodies, id))
    }

    fn reordered<'a, B: Known>(
        &self,
        bodies: &'a [B],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a B> {
        let seed = id.seed.as_ref()?;
        if let Some(now) = self.split.current_name(seed) {
            let seed = Some(now.untwined());
            let is_now = |body: &&B| {
                let now = body.id();
                now.step == id.step && now.seed == seed && now.index == id.index
            };
            if let Some(body) = bodies.iter().find(is_now) {
                return Some(body);
            }
        }
        let holds_seed =
            |step: &Uuid, faces: &[TopoName]| *step == id.step && faces.binary_search(seed).is_ok();
        let [(_, origin)] = self
            .created
            .iter()
            .filter(|(made, faces)| holds_seed(&made.step, faces))
            .collect::<Vec<_>>()[..]
        else {
            return None;
        };
        let [body] = bodies
            .iter()
            .filter(|body| {
                holds_seed(&body.id().step, body.faces())
                    && (!same_index || body.id().index == id.index)
                    && body
                        .faces()
                        .iter()
                        .filter(|face| face.step == id.step)
                        .all(|face| origin.binary_search(face).is_ok())
            })
            .collect::<Vec<_>>()[..]
        else {
            return None;
        };
        Some(body)
    }

    /// The body `id` was cut from or copied from by the step that made it.
    #[must_use]
    pub fn came_from(&self, id: &BodyId) -> Option<&BodyId> {
        self.came_from
            .iter()
            .find(|(new, _)| new == id)
            .map(|(_, from)| from)
    }
}

/// A solid of the model while it is matched to the bodies before a step.
struct Candidate {
    /// Position among the model's solids, the last tie breaker of new bodies.
    index: usize,
    shape: Shape,
    faces: Vec<TopoName>,
    /// Orders the pieces of a split like their names, see [`NameRegistry::rank`].
    rank: Vec<usize>,
}

/// The bodies of the model while walking the steps, in creation order.
#[derive(Debug, Clone)]
pub(crate) struct BodyTracker {
    bodies: Vec<Body>,
    /// Numbers of every body of the walk so far, never given twice.
    taken: BTreeSet<u32>,
    /// Part numbers stored on the steps, which bodies of steps without one skip.
    reserved: BTreeSet<u32>,
    /// What steps said of the new bodies holding these faces.
    given: Vec<(TopoName, Given)>,
    /// The seeds of the new bodies holding these faces, for those that lost their seed face.
    seeds: Vec<(TopoName, TopoName)>,
    /// Whether a body numbered so far skipped `reserved`.
    read_reserved: bool,
    origins: Origins,
    changed: Vec<ChangedRegion>,
    /// Pieces of cut bodies that may have had each other's ids before a region of the step beside
    /// them was drawn again.
    swappable: Vec<(BodyId, Uuid)>,
}

/// The body whose identity the solids of a step take first.
#[derive(Debug, Clone)]
pub(crate) enum Heir {
    /// Solids sharing a face with the body claim it before older bodies.
    Sharing(BodyId),
    /// Every solid that isn't still one of the other bodies claims `id`, also one that is a `consumed` body.
    Every { id: BodyId, consumed: Vec<BodyId> },
    /// The solid with a face of an untwined name continues the body beside it.
    Each(Vec<(TopoName, BodyId)>),
}

/// Finds the body each of the `fresh` solids was cut from by `step` when it holds no face under a
/// name that body had, like a half of a cylinder cut lengthwise.
fn find_owners(
    step: Uuid,
    names: &NameRegistry,
    kept: &[(usize, Candidate)],
    fresh: &mut [(Option<usize>, Candidate)],
) {
    let of_step =
        |face: &TopoName| face.step == step && matches!(face.tag, NameTag::SplitPiece { .. });
    for (owner, piece) in fresh {
        if owner.is_none() && piece.faces.iter().any(of_step) {
            let held = names.ranked_before(step, &piece.shape);
            let shares = |(_, other): &&(usize, Candidate)| {
                let mut other = names.ranked_before(step, &other.shape).into_iter();
                other.any(|(at, _)| held.iter().any(|(position, _)| *position == at))
            };
            *owner = kept.iter().find(shares).map(|(owner, _)| *owner);
        }
    }
}

impl BodyTracker {
    pub(crate) fn new(reserved: BTreeSet<u32>) -> Self {
        Self {
            bodies: Vec::new(),
            taken: BTreeSet::new(),
            reserved,
            given: Vec::new(),
            seeds: Vec::new(),
            read_reserved: false,
            origins: Origins {
                created: Vec::new(),
                outlines: Vec::new(),
                cut_from: Vec::new(),
                came_from: Vec::new(),
                part: Vec::new(),
                split: SplitPieces::default(),
            },
            changed: Vec::new(),
            swappable: Vec::new(),
        }
    }

    pub(crate) fn shapes_mut(&mut self) -> impl Iterator<Item = &mut Shape> {
        self.bodies.iter_mut().map(|body| &mut body.shape)
    }

    pub(crate) const fn reserved(&self) -> &BTreeSet<u32> {
        &self.reserved
    }

    pub(crate) const fn read_reserved(&self) -> bool {
        self.read_reserved
    }

    /// These bodies, numbering the next ones around `reserved`.
    pub(crate) fn with_reserved(&self, reserved: BTreeSet<u32>) -> Self {
        Self {
            reserved,
            ..self.clone()
        }
    }

    /// Gives the body that holds `face` its label and color once a step creates it.
    pub(crate) fn give(&mut self, face: TopoName, given: Given) {
        self.given.push((face, given));
    }

    /// Gives the body that holds `face` the identity of `seed` once a step creates it.
    pub(crate) fn identify(&mut self, face: TopoName, seed: TopoName) {
        self.seeds.push((face, seed));
    }

    /// The body `candidate` claims: the body it still is, else the heir or the oldest earlier body it shares a face with.
    fn claim(&self, candidate: &Candidate, heir: Option<&Heir>) -> Option<usize> {
        let position = |id: &BodyId| self.bodies.iter().position(|b| b.id == *id);
        let same = |b: &Body| b.shape.is_same(&candidate.shape);
        let shares = |b: &Body| {
            candidate
                .faces
                .iter()
                .any(|f| b.faces.binary_search(f).is_ok())
        };
        match heir {
            Some(Heir::Every { id, consumed }) => self
                .bodies
                .iter()
                .position(|b| same(b) && !consumed.contains(&b.id))
                .or_else(|| position(id)),
            Some(Heir::Sharing(id)) => self
                .bodies
                .iter()
                .position(same)
                .or_else(|| position(id).filter(|&h| shares(&self.bodies[h])))
                .or_else(|| self.bodies.iter().position(shares)),
            Some(Heir::Each(faces)) => self
                .bodies
                .iter()
                .position(same)
                .or_else(|| {
                    let (_, id) = faces
                        .iter()
                        .find(|(face, _)| candidate.faces.binary_search(face).is_ok())?;
                    position(id)
                })
                .or_else(|| self.bodies.iter().position(shares)),
            None => self
                .bodies
                .iter()
                .position(same)
                .or_else(|| self.bodies.iter().position(shares)),
        }
    }

    /// Re-identifies the solids of `model` after `step` changed it, numbering
    /// its new bodies from `part_number`. Solids `heir` admits claim it before
    /// older bodies.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn update(
        &mut self,
        step: Uuid,
        part_number: Option<u32>,
        model: &Shape,
        names: &NameRegistry,
        heir: Option<&Heir>,
    ) {
        self.origins.split = names.split_pieces().clone();
        let mut kept: Vec<(usize, Candidate)> = Vec::new();
        // Each with the body it claimed but another solid keeps.
        let mut fresh: Vec<(Option<usize>, Candidate)> = Vec::new();
        for (index, shape) in model.solids().into_iter().enumerate() {
            let mut faces: Vec<TopoName> = shape
                .faces()
                .filter_map(|face| {
                    names
                        .name_of(&Shape::from_face(&face))
                        .map(TopoName::untwined)
                })
                .collect();
            faces.sort();
            faces.dedup();
            let candidate = Candidate {
                index,
                rank: names.rank(&shape),
                shape,
                faces,
            };
            // Only the claimant with the oldest names keeps a body.
            let Some(owner) = self.claim(&candidate, heir) else {
                fresh.push((None, candidate));
                continue;
            };
            match kept.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, holder)) if candidate.rank < holder.rank => {
                    fresh.push((Some(owner), std::mem::replace(holder, candidate)));
                }
                Some(_) => fresh.push((Some(owner), candidate)),
                None => kept.push((owner, candidate)),
            }
        }
        find_owners(step, names, &kept, &mut fresh);
        let swappable = self.swappable_pieces(step, names, &kept, &fresh);
        self.swappable
            .extend(kept.iter().filter_map(|(owner, piece)| {
                let changed = swappable.get(&piece.index)?;
                Some((self.bodies[*owner].id.clone(), *changed))
            }));
        kept.sort_by_key(|(owner, _)| *owner);
        fresh.sort_by(|(_, a), (_, b)| {
            a.faces
                .cmp(&b.faces)
                .then(a.rank.cmp(&b.rank))
                .then(a.index.cmp(&b.index))
        });
        let came_from: Vec<Option<(BodyId, Option<FileColor>)>> = fresh
            .iter()
            .map(|(owner, candidate)| {
                let from = owner.or_else(|| self.made_from(step, candidate))?;
                let from = &self.bodies[from];
                Some((from.id.clone(), from.file_color.clone()))
            })
            .collect();
        let mut bodies: Vec<Body> = kept
            .into_iter()
            .map(|(owner, candidate)| {
                let body = &self.bodies[owner];
                Body {
                    id: body.id.clone(),
                    number: body.number,
                    label: body.label.clone(),
                    file_color: body.file_color.clone(),
                    shape: candidate.shape,
                    faces: if *body.faces == *candidate.faces {
                        Arc::clone(&body.faces)
                    } else {
                        candidate.faces.into()
                    },
                }
            })
            .collect();
        let mut previous: Option<BodyId> = None;
        let mut wanted = part_number.unwrap_or(1);
        for ((owner, candidate), from) in fresh.into_iter().zip(came_from) {
            let seed = self
                .seeds
                .iter()
                .find(|(face, _)| candidate.faces.binary_search(face).is_ok())
                .map_or_else(
                    || candidate.faces.first().cloned(),
                    |(_, seed)| Some(seed.clone()),
                );
            let index = previous
                .as_ref()
                .filter(|p| p.seed == seed)
                .map_or(0, |p| p.index + 1);
            let id = BodyId { step, seed, index };
            previous = Some(id.clone());
            if let Some(owner) = owner {
                let from = self.bodies[owner].id.clone();
                if let Some(changed) = swappable.get(&candidate.index) {
                    self.swappable.push((id.clone(), *changed));
                }
                self.origins.cut_from.push((id.clone(), from));
            }
            let file_color = from.and_then(|(from, color)| {
                self.origins.came_from.push((id.clone(), from));
                color
            });
            self.read_reserved |= part_number.is_none();
            // A step may ask for the highest number there is.
            let number = (wanted..=u32::MAX)
                .chain(1..wanted)
                .find(|n| {
                    !self.taken.contains(n) && (part_number.is_some() || !self.reserved.contains(n))
                })
                .expect("a walk never numbers every u32");
            self.taken.insert(number);
            wanted = number.checked_add(1).unwrap_or(1);
            let given = self
                .given
                .iter()
                .find(|(face, _)| candidate.faces.binary_search(face).is_ok())
                .map_or_else(Given::default, |(_, given)| given.clone());
            self.origins
                .created
                .push((id.clone(), candidate.faces.clone()));
            bodies.push(Body {
                id,
                number,
                label: given.label,
                file_color: given.color.or(file_color),
                shape: candidate.shape,
                faces: candidate.faces.into(),
            });
        }
        self.bodies = bodies;
    }

    /// The solids of bodies `step` split that may have had each other's ids before a changed region
    /// was drawn again, by their index, each with the step of that region, from the solids that
    /// kept their ids and the ones that lost them.
    fn swappable_pieces(
        &self,
        step: Uuid,
        names: &NameRegistry,
        kept: &[(usize, Candidate)],
        fresh: &[(Option<usize>, Candidate)],
    ) -> BTreeMap<usize, Uuid> {
        if self.changed.is_empty() {
            return BTreeMap::new();
        }
        let split: BTreeSet<usize> = fresh.iter().filter_map(|(owner, _)| *owner).collect();
        let kept = kept.iter().map(|(owner, piece)| (*owner, piece, false));
        let fresh = fresh
            .iter()
            .filter_map(|(owner, piece)| Some(((*owner)?, piece, true)));
        let (solids, pieces): (Vec<usize>, Vec<Ranked>) = kept
            .filter(|(owner, ..)| split.contains(owner))
            .chain(fresh)
            .map(|(owner, piece, fresh)| {
                let faces = names.ranked_before(step, &piece.shape);
                let ranked = Ranked {
                    owner,
                    fresh,
                    faces,
                };
                (piece.index, ranked)
            })
            .unzip();
        let mut swappable = BTreeMap::new();
        for (solid, piece) in solids.iter().zip(&pieces) {
            if let Some(changed) = self.swappable_since(&self.bodies[piece.owner].id) {
                swappable.insert(*solid, changed);
            }
        }
        for region in &self.changed {
            for piece in region.may_reorder(&pieces) {
                swappable
                    .entry(solids[piece])
                    .or_insert(region.outline.step);
            }
        }
        swappable
    }

    /// The step whose changed region may have made the piece `id` trade its id with another one.
    fn swappable_since(&self, id: &BodyId) -> Option<Uuid> {
        let mut pieces = self.swappable.iter();
        pieces.find(|(piece, _)| piece == id).map(|(_, step)| *step)
    }

    /// The body before `step` that `candidate` was made from though it shares no face with one: the
    /// oldest with a face `step` divided, whose pieces beside the first take a name of `step`, else
    /// the one whose faces a body Pattern or Mirror copied.
    fn made_from(&self, step: Uuid, candidate: &Candidate) -> Option<usize> {
        let holding = |face: &TopoName| {
            self.bodies
                .iter()
                .position(|body| body.faces.binary_search(face).is_ok())
        };
        let made = || candidate.faces.iter().filter(|face| face.step == step);
        made()
            .filter(|face| {
                matches!(
                    face.tag,
                    NameTag::SplitPiece { .. } | NameTag::SplitOff { .. }
                )
            })
            .filter_map(|face| holding(face.parents.first()?))
            .min()
            .or_else(|| {
                let copied =
                    made().find(|face| matches!(face.tag, NameTag::PatternInstance { .. }))?;
                holding(copied.parents.first()?)
            })
    }

    /// The current body with identity `id`, see [`Origins::find`].
    #[must_use]
    pub(crate) fn body(&self, id: &BodyId) -> Option<&Body> {
        // A step's pick resolves without the index, as the projects saved so far expect.
        self.origins.find(&self.bodies, id, false)
    }

    /// The current body [`Origins::redrawn`] finds for `id`.
    pub(crate) fn redrawn(&self, id: &BodyId) -> Option<&Body> {
        self.origins.redrawn(&self.bodies, id)
    }

    /// The bodies by the body they were one with before cuts.
    pub(crate) fn pieces(&self) -> Pieces<'_> {
        self.origins.pieces(&self.bodies)
    }

    /// The step whose region lost a curve since it was picked, when `id` names a piece of a cut
    /// body that may be another piece than the one picked.
    ///
    /// The piece with the oldest face names keeps the names and the id of a split body, and a curve
    /// drawn again names its face last.
    pub(crate) fn unsure_piece(&self, id: &BodyId) -> Option<Uuid> {
        if self.changed.is_empty() {
            return None;
        }
        let of_cut = |(piece, from): &(BodyId, BodyId)| piece == id || from == id;
        if self.origins.cut_from.iter().any(of_cut) {
            return self.swappable_since(id);
        }
        let created = &self.origins.created;
        let (_, made) = created.iter().find(|(body, _)| body == id)?;
        let (_, whole) = created.iter().find(|(_, faces)| share_uncut(faces, made))?;
        self.changed
            .iter()
            .find(|region| whole.iter().any(|face| region.outline.swept_to(face)))
            .map(|region| region.outline.step)
    }

    /// Remembers the regions `step` sweeps, each with the key its caps are named by, made from the
    /// `chosen` ones among all of its sketch, each with the one stored for it.
    pub(crate) fn sweep(
        &mut self,
        step: Uuid,
        swept: &[SketchRegion],
        chosen: &[(RegionKey, RegionKey)],
        all: &[SketchRegion],
    ) {
        for region in swept {
            let now = region.outline.clone();
            let neighbors = all
                .iter()
                .map(|other| &other.key)
                .filter(|other| chosen.iter().all(|(now, _)| now != *other))
                .filter(|other| other.boundary.iter().any(|curve| now.contains(curve)))
                .cloned()
                .collect();
            let outline = Arc::new(Outline {
                step,
                picked: region.key.clone(),
                now,
                neighbors,
            });
            self.changed
                .extend(ChangedRegion::of(Arc::clone(&outline), chosen));
            self.origins.outlines.push(outline);
        }
    }

    /// The current body the Parts panel lists as `id`, see [`crate::persistent_data::BuiltModel::body`].
    #[must_use]
    pub(crate) fn listed(&self, id: &BodyId) -> Option<&Body> {
        self.origins.find(&self.bodies, id, true)
    }

    /// The current bodies, oldest first.
    #[must_use]
    pub(crate) fn bodies(&self) -> Vec<Body> {
        self.bodies.clone()
    }

    pub(crate) fn origins(&self) -> Origins {
        self.origins.clone()
    }
}
