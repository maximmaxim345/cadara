//! The vocabulary of topological names, serializable and orderable.

use super::place::Place;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SubshapeKind {
    Face,
    Edge,
    Vertex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CapSide {
    Start,
    End,
}

/// Stable identity of one split sketch curve fragment in a solved profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CurveFragmentKey {
    pub entity: Uuid,
    pub start: FragmentStart,
}

/// Where a fragment starts along its entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FragmentStart {
    /// At the entity's own start point, or anywhere on an uncut full circle.
    Own,
    /// At the `nth` crossing by entity `by`, counted along the one of the two that has a start.
    ///
    /// Where a closed spline or ellipse meets a closed curve twice, 0 is the way into `by` and 1 the way out. Where it meets one more often or crosses itself, `nth` has its highest bit set and holds a hash of the spline's points or the quarters of the ellipse each crossing lies behind along with the count, so the name is gone once a crossing passes one instead of moving to another crossing.
    Cut { by: Uuid, nth: u32 },
}

/// Stable identity of one sketch region computed by the profile module.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RegionKey {
    pub sketch: Uuid,
    pub boundary: Vec<CurveFragmentKey>,
    /// Disambiguates genuinely identical boundary sets after deterministic sorting, [`u32::MAX`] for the key of a text.
    pub ordinal: u32,
}

impl RegionKey {
    /// The ordinal of a text's key, which no region reaches, so the pick of a deleted text reads as no deleted curve.
    const TEXT: u32 = u32::MAX;

    /// All letters of a text, whatever it says: the key of the text itself.
    #[must_use]
    pub fn of_text(sketch: Uuid, text: Uuid) -> Self {
        Self {
            sketch,
            boundary: vec![CurveFragmentKey {
                entity: text,
                start: FragmentStart::Own,
            }],
            ordinal: Self::TEXT,
        }
    }

    /// The text this key stands for, also one that is gone, `None` for a region.
    #[must_use]
    pub fn text(&self) -> Option<Uuid> {
        match self.boundary[..] {
            [CurveFragmentKey { entity, .. }] if self.ordinal == Self::TEXT => Some(entity),
            _ => None,
        }
    }
}

/// Persistent identity of one subshape of the built model.
///
/// `step` is the feature step whose operation first created the subshape. `tag` encodes
/// why it exists within that step. `parents` are the named inputs that caused this
/// topology to exist. Names never encode B-Rep indices or coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoName {
    pub step: Uuid,
    pub kind: SubshapeKind,
    pub tag: NameTag,
    pub parents: Vec<Self>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NameTag {
    /// Cap face of an extrude. The source region is part of the tag because
    /// a single extrude step can extrude several profile regions.
    ExtrudeCap { region: RegionKey, side: CapSide },
    /// Side face swept from one profile boundary fragment.
    ExtrudeSide { boundary: CurveFragmentKey },
    /// Edge of an extrude cap swept from one profile boundary fragment.
    ExtrudeCapEdge {
        boundary: CurveFragmentKey,
        side: CapSide,
    },
    /// Edge swept from one profile vertex. `incident` are the two boundary
    /// fragments that meet at that vertex, sorted deterministically.
    ExtrudeSpineEdge { incident: [CurveFragmentKey; 2] },
    /// Cap face of an extruded body face. The first parent is the source face.
    FaceExtrudeCap { side: CapSide },
    /// Side face swept from one source face edge. The parents are the source
    /// face and the neighbor face across that edge, `index` orders the edges
    /// they share.
    FaceExtrudeSide { index: u32 },
    /// Edge of a face extrude cap on the side face with the same parents and `index`.
    FaceExtrudeCapEdge { side: CapSide, index: u32 },
    /// Edge swept from one source face vertex. The parents are the source
    /// face and the neighbor faces meeting at that vertex, `index` orders
    /// the vertices they share.
    FaceExtrudeSpineEdge { index: u32 },
    /// Face created by filleting the first parent edge.
    FilletFace,
    /// Face created by chamfering the first parent edge.
    ChamferFace,
    /// Cylindrical or conical wall of the hole at `center`, its position among the
    /// hole's centers. `section` is the [`hole_section`] the wall bounds.
    HoleWall { center: u32, section: u8 },
    /// Inner face of a shell, offset from the first parent face.
    ShellInnerFace,
    /// Side face of a sweep: one profile fragment swept along one path fragment.
    SweepSide {
        profile: CurveFragmentKey,
        path: CurveFragmentKey,
    },
    /// Lateral face of a loft, attributed to one fragment of the lower of
    /// the two sections it spans.
    LoftSide {
        section: u32,
        boundary: CurveFragmentKey,
    },
    /// Subshape copied by a pattern instance. The first parent is the
    /// source subshape's name.
    PatternInstance { index: u32 },
    /// Face, edge or vertex of an imported solid. `body` is the solid's
    /// position in the file, `index` the subshape's position in that solid.
    Imported { body: u32, index: u32 },
    /// Subshape of an instance. The first parent is the name of the
    /// subshape in its source.
    Inserted,
    /// Fragment of the first parent's subshapes that a split left on another
    /// solid than the first one. `index` orders the solids by their oldest face names.
    SplitPiece { index: u32 },
    /// Face no step names on purpose. The parents are the names of its
    /// named neighbor faces, `index` orders faces with the same parents.
    FaceAmong { index: u32 },
    /// Edge no step names on purpose. The parents are the two faces it lies
    /// between (the same face twice for a seam), `index` orders edges with the same parents.
    EdgeBetween { index: u32 },
    /// Vertex. The parents are the edges meeting at it, `index` orders
    /// vertices with the same parents.
    VertexOf { index: u32 },
    /// Subshape its step's naming rule names alike with others. The first
    /// parent is that shared name, `index` tells the subshapes apart, from
    /// [`LATER_TWIN`] on for those the shared name never resolved to.
    Twin { index: u32 },
    /// Flat floor of the hole at `center`: a blind bore's bottom or a counterbore's
    /// shoulder, for the [`hole_section`] `section`.
    HoleFloor { center: u32, section: u8 },
    /// Subshape of the copy of a tool body a Combine keeps. The first parent
    /// is the name of the subshape in the tool.
    CombineTool,
    /// Face of a coil swept from the section side `side` along turn `turn`, counted from its start.
    CoilSide { side: u8, turn: u32 },
    /// Flat end of a coil at its first or last section.
    CoilCap { side: CapSide },
    /// Face of a coil swept from one profile boundary fragment along turn `turn`, counted from its start.
    CoilProfileSide {
        boundary: CurveFragmentKey,
        turn: u32,
    },
    /// Free face of a rib along one curve of its chain.
    RibEdge { entity: Uuid },
    /// Free face of a rib where its chain's start or end runs on to the body.
    RibEnd { side: CapSide },
    /// Flat side of a rib at the lower or upper end of its thickness along the sketch's normal.
    RibFlank { side: CapSide },
    /// Face of a thickened solid moved off the first parent face.
    ThickenOffset,
    /// Face of a thickened solid lying on the first parent face.
    ThickenBase,
    /// Face of a thickened solid along the first parent edge, a border of the picked faces.
    ThickenSide,
    /// Face of a lid. The parents are the rim it lies on and, for a face along an edge, the face beside that edge.
    Lid { part: LidPart },
    /// Face of a gear on `tooth`, counted counterclockwise from the one its turn points, seen
    /// against the way it grows.
    GearTooth { tooth: u32, face: GearFace },
    /// Flat end of a gear, the start where it sits.
    GearEnd { side: CapSide },
}

/// The faces of one tooth of a gear, seen against the way the gear grows with the tooth pointing up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GearFace {
    /// The bottom of the gap on the tooth's right.
    Gap,
    Right,
    Tip,
    Left,
}

/// The faces of a lid its names tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LidPart {
    Top,
    /// The plate's side along an edge of the rim.
    Side,
    /// The face lying on the rim.
    Underside,
    /// The lip's side facing the body.
    LipOutside,
    /// The lip's side facing the middle of the opening.
    LipInside,
    LipEnd,
    /// The plate's lower face within a lip.
    Ceiling,
    /// A face of a ridge the snap adds to the lip.
    Ridge(SnapFace),
    /// A face of a groove the snap cuts into the body, across from the ridge's.
    Groove(SnapFace),
}

/// A face of a snap and where it is. The places are counted before any is left out for want of
/// room, so a ridge that goes away changes the name of no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SnapFace {
    /// Which of the lip's edges beside the same face of the body, by their middles.
    pub side: OneOf,
    /// Which place along that edge, looking at the rim with the opening to the right.
    pub place: OneOf,
    pub part: SnapPart,
}

/// One of several in an order. With more or fewer of them the same number may be another one, so
/// the name holds how many there are and is lost instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct OneOf {
    /// Counted from 0.
    pub nth: u32,
    pub of: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SnapPart {
    /// The slope next to the plate.
    Top,
    Crest,
    /// The slope next to the end of the lip.
    Bottom,
    /// The end the places along the edge are counted from.
    Start,
    End,
}

/// The first index of twins merged after a subshape that keeps the shared name.
///
/// The extrudes of several faces with one name each came with names of their own, and builds before
/// they were told apart took that name for the first one only. Other twins shared one entry, which
/// resolved by neighbors and position.
pub const LATER_TWIN: u32 = 1 << 31;

/// The sections of a drilled hole its face names tell apart.
pub mod hole_section {
    pub const BORE: u8 = 0;
    /// The counterbore or the countersink.
    pub const COUNTER: u8 = 1;
    /// The cone of an angled drill tip.
    pub const TIP: u8 = 2;
}

impl NameTag {
    /// This tag with its index set to 0 when it numbers subshapes in fingerprint order, else `None`.
    const fn unordered(&self) -> Option<Self> {
        Some(match *self {
            Self::FaceExtrudeSide { .. } => Self::FaceExtrudeSide { index: 0 },
            Self::FaceExtrudeCapEdge { side, .. } => Self::FaceExtrudeCapEdge { side, index: 0 },
            Self::FaceExtrudeSpineEdge { .. } => Self::FaceExtrudeSpineEdge { index: 0 },
            Self::FaceAmong { .. } => Self::FaceAmong { index: 0 },
            Self::EdgeBetween { .. } => Self::EdgeBetween { index: 0 },
            Self::VertexOf { .. } => Self::VertexOf { index: 0 },
            _ => return None,
        })
    }
}

impl TopoName {
    /// About how many bytes the name takes besides its own struct: its parents and the outline
    /// of the region an extrude cap names.
    #[must_use]
    pub fn heap_size(&self) -> usize {
        let outline = match &self.tag {
            NameTag::ExtrudeCap { region, .. } => size_of_val(&region.boundary[..]),
            _ => 0,
        };
        outline
            + size_of_val(&self.parents[..])
            + self.parents.iter().map(Self::heap_size).sum::<usize>()
    }

    /// This name told apart from the other subshapes it names by `index`.
    #[must_use]
    pub fn twin(self, index: u32) -> Self {
        Self {
            step: self.step,
            kind: self.kind,
            tag: NameTag::Twin { index },
            parents: vec![self],
        }
    }

    /// This name for the `nth` subshape merged after the one that keeps it, see [`LATER_TWIN`].
    #[must_use]
    pub(crate) fn later_twin(self, nth: u32) -> Self {
        self.twin(LATER_TWIN + nth)
    }

    /// Whether this is a later twin or a piece a split left of one.
    #[must_use]
    pub(crate) fn is_later_twin(&self) -> bool {
        match self.tag {
            NameTag::Twin { index } => index >= LATER_TWIN,
            NameTag::SplitPiece { .. } => self.parents.first().is_some_and(Self::is_later_twin),
            _ => false,
        }
    }

    /// Whether this name or one of its parents is numbered from [`LATER_TWIN`] on.
    #[must_use]
    pub(crate) fn holds_later_twin(&self) -> bool {
        matches!(self.tag, NameTag::Twin { index } if index >= LATER_TWIN)
            || self.parents.iter().any(Self::holds_later_twin)
    }

    /// This name with every later twin replaced by its shared name and the parents in the order
    /// that gives them, equal for all names that were one before later twins had names of their own.
    #[must_use]
    pub(crate) fn before_later_twins(&self) -> Self {
        if let (NameTag::Twin { index }, Some(shared)) = (&self.tag, self.parents.first()) {
            if *index >= LATER_TWIN {
                return shared.before_later_twins();
            }
        }
        let mut parents: Vec<Self> = self.parents.iter().map(Self::before_later_twins).collect();
        // The first parent of these is the extruded face, whatever the others are.
        let fixed = usize::from(matches!(
            self.tag,
            NameTag::FaceExtrudeSide { .. }
                | NameTag::FaceExtrudeCapEdge { .. }
                | NameTag::FaceExtrudeSpineEdge { .. }
        ));
        if let Some(sorted) = parents.get_mut(fixed..) {
            sorted.sort_unstable();
        }
        Self {
            step: self.step,
            kind: self.kind,
            tag: self.tag.clone(),
            parents,
        }
    }

    /// The name a [`NameTag::SplitPiece`] had before the split, `None` for other names.
    #[must_use]
    pub fn before_split(&self) -> Option<&Self> {
        matches!(self.tag, NameTag::SplitPiece { .. })
            .then(|| self.parents.first())
            .flatten()
    }

    /// Whether this is `whole` or names a piece splits made of it.
    #[must_use]
    pub fn is_piece_of(&self, whole: &Self) -> bool {
        std::iter::successors(Some(self), |name| name.before_split()).any(|name| name == whole)
    }

    /// Whether `shared` is this name with every [`NameTag::Twin`] replaced by
    /// its first parent, the name builds gave before twins had names of their own.
    #[must_use]
    pub fn untwins_to(&self, shared: &Self) -> bool {
        if let NameTag::Twin { .. } = self.tag {
            return self.parents.first().is_some_and(|p| p.untwins_to(shared));
        }
        if self.step != shared.step
            || self.kind != shared.kind
            || self.tag != shared.tag
            || self.parents.len() != shared.parents.len()
        {
            return false;
        }
        // Parents sort by name, so a twin may sit elsewhere than its shared name did.
        let mut taken = vec![false; shared.parents.len()];
        self.parents.iter().all(|parent| {
            let found = shared
                .parents
                .iter()
                .zip(&mut taken)
                .find(|(other, taken)| !**taken && parent.untwins_to(other));
            found.is_some_and(|(_, taken)| {
                *taken = true;
                true
            })
        })
    }

    /// The instances holding the subshape, from the one the model places down to the one placing
    /// its part, none for a subshape of the model's own.
    pub fn instances(&self) -> impl Iterator<Item = Uuid> + '_ {
        std::iter::successors(Some(self), |name| name.parents.first())
            .take_while(|name| name.tag == NameTag::Inserted)
            .map(|name| name.step)
    }

    /// The nested instances this name lies on, outermost first, then the step that made it.
    fn makers(&self) -> Vec<Uuid> {
        let mut makers = vec![self.step];
        let mut name = self;
        while let (NameTag::Inserted, Some(source)) = (&name.tag, name.parents.first()) {
            makers.push(source.step);
            name = source;
        }
        makers
    }

    /// Whether the same step of the same instance made this name and `other`.
    pub(crate) fn made_alike(&self, other: &Self) -> bool {
        self.makers() == other.makers()
    }

    /// Whether this name lies on the same instance as `other`, as all do outside an assembly.
    pub(crate) fn on_same_instance(&self, other: &Self) -> bool {
        let (own, others) = (self.makers(), other.makers());
        own.split_last().map(|(_, on)| on) == others.split_last().map(|(_, on)| on)
    }

    /// Whether this names the face that rounds or chamfers the edge `edge` names, or the copy of
    /// that face lying on the same copy as `edge`.
    pub(crate) fn rounds(&self, edge: &Self) -> bool {
        match (&self.tag, self.parents.as_slice()) {
            (NameTag::Twin { .. }, [shared]) => shared.rounds(edge),
            // A corner patch has the edges meeting there as parents, so it rounds none alone.
            (NameTag::FilletFace | NameTag::ChamferFace, [rounded]) => rounded == edge,
            (
                NameTag::Inserted | NameTag::PatternInstance { .. } | NameTag::CombineTool,
                [source],
            ) => {
                self.step == edge.step
                    && self.tag == edge.tag
                    && matches!(edge.parents.as_slice(), [own] if source.rounds(own))
            }
            _ => false,
        }
    }

    /// Whether the subshape belongs to what the instances of `path` place, each inside the one
    /// before it.
    #[must_use]
    pub fn placed_by(&self, path: &[Uuid]) -> bool {
        let mut instances = self.instances();
        !path.is_empty() && path.iter().all(|id| instances.next() == Some(*id))
    }

    /// Whether this name or one of its parents is numbered by fingerprint order.
    #[must_use]
    pub fn holds_order_index(&self) -> bool {
        self.tag.unordered().is_some() || self.parents.iter().any(Self::holds_order_index)
    }

    /// Whether `other` is this name with other indices numbered by fingerprint order, twins counting as their shared name.
    #[must_use]
    pub fn alike_but_order(&self, other: &Self) -> bool {
        self.alike(other, |tag| matches!(tag, NameTag::Twin { .. }))
    }

    /// Whether `other` is [`Self::alike_but_order`] once the pieces a cut left on several solids
    /// count as the subshape they were.
    #[must_use]
    pub fn alike_but_pieces(&self, other: &Self) -> bool {
        self.alike(other, |tag| {
            matches!(tag, NameTag::Twin { .. } | NameTag::SplitPiece { .. })
        })
    }

    /// Whether `other` is this name but for indices numbered by fingerprint order, names with a tag
    /// `skipped` passes counting as their first parent.
    fn alike(&self, other: &Self, skipped: fn(&NameTag) -> bool) -> bool {
        if skipped(&self.tag) {
            let shared = self.parents.first();
            return shared.is_some_and(|shared| shared.alike(other, skipped));
        }
        if skipped(&other.tag) {
            let shared = other.parents.first();
            return shared.is_some_and(|shared| self.alike(shared, skipped));
        }
        let same_tag = match (self.tag.unordered(), other.tag.unordered()) {
            (Some(a), Some(b)) => a == b,
            _ => self.tag == other.tag,
        };
        if !same_tag
            || self.step != other.step
            || self.kind != other.kind
            || self.parents.len() != other.parents.len()
        {
            return false;
        }
        // Parents sort by name, so a renumbered parent may sit elsewhere.
        let mut taken = vec![false; other.parents.len()];
        self.parents.iter().all(|parent| {
            let found = other
                .parents
                .iter()
                .zip(&mut taken)
                .find(|(o, taken)| !**taken && parent.alike(o, skipped));
            found.is_some_and(|(_, taken)| {
                *taken = true;
                true
            })
        })
    }

    /// This name without what tells it apart only by a number or a cut: pieces, twins and
    /// fragments of a curve count as the whole, positions in a list or in an order as 0. Names
    /// an edit can swap or split into each other come out equal.
    ///
    /// Saved comment pins hold the middles of all with one such name, so a change here is a
    /// format change (`docs/specs/saved-format.md` section 14.18).
    #[must_use]
    pub fn unnumbered(&self) -> Self {
        if let (NameTag::Twin { .. } | NameTag::SplitPiece { .. }, Some(first)) =
            (&self.tag, self.parents.first())
        {
            return first.unnumbered();
        }
        let uncut = |fragment: CurveFragmentKey| CurveFragmentKey {
            start: FragmentStart::Own,
            ..fragment
        };
        let tag = match self.tag {
            NameTag::HoleWall { section, .. } => NameTag::HoleWall { center: 0, section },
            NameTag::HoleFloor { section, .. } => NameTag::HoleFloor { center: 0, section },
            NameTag::ExtrudeSide { boundary } => NameTag::ExtrudeSide {
                boundary: uncut(boundary),
            },
            NameTag::ExtrudeCapEdge { boundary, side } => NameTag::ExtrudeCapEdge {
                boundary: uncut(boundary),
                side,
            },
            _ => self.tag.unordered().unwrap_or_else(|| self.tag.clone()),
        };
        let mut parents: Vec<Self> = self.parents.iter().map(Self::unnumbered).collect();
        parents.sort_unstable();
        Self {
            step: self.step,
            kind: self.kind,
            tag,
            parents,
        }
    }

    /// This name with every copy of a pattern in it counted as the first.
    #[must_use]
    pub fn first_copy(&self) -> Self {
        Self {
            step: self.step,
            kind: self.kind,
            tag: match self.tag {
                NameTag::PatternInstance { .. } => NameTag::PatternInstance { index: 1 },
                _ => self.tag.clone(),
            },
            parents: self.parents.iter().map(Self::first_copy).collect(),
        }
    }

    /// The patterns whose copies it is part of or borders on, each with the number of the copy,
    /// its own before those of its parents. Saved comment pins keep this order.
    #[must_use]
    pub fn copies(&self) -> Vec<(Uuid, u32)> {
        let mut copies: Vec<(Uuid, u32)> = match self.tag {
            NameTag::PatternInstance { index } => vec![(self.step, index)],
            _ => Vec::new(),
        };
        for (step, index) in self.parents.iter().flat_map(Self::copies) {
            if copies.iter().all(|(of, _)| *of != step) {
                copies.push((step, index));
            }
        }
        copies
    }

    /// The first of its parents, or of theirs, that is a wall or floor of a hole. Saved comment
    /// pins depend on it like on [`Self::unnumbered`].
    #[must_use]
    pub fn hole(&self) -> Option<&Self> {
        self.parents.iter().find_map(|parent| match parent.tag {
            NameTag::HoleWall { .. } | NameTag::HoleFloor { .. } => Some(parent),
            _ => parent.hole(),
        })
    }

    /// Whether this name or one of its parents is a [`NameTag::Twin`].
    #[must_use]
    pub fn holds_twin(&self) -> bool {
        matches!(self.tag, NameTag::Twin { .. }) || self.parents.iter().any(Self::holds_twin)
    }

    /// The step and the part of the snap of a lid the face is, also one that rounds or cuts off an
    /// edge of it.
    #[must_use]
    pub fn snap(&self) -> Option<(Uuid, LidPart)> {
        match &self.tag {
            NameTag::Lid {
                part: part @ (LidPart::Ridge(_) | LidPart::Groove(_)),
            } => Some((self.step, *part)),
            NameTag::Twin { .. }
            | NameTag::EdgeBetween { .. }
            | NameTag::FilletFace
            | NameTag::ChamferFace
            | NameTag::SplitPiece { .. } => self.parents.iter().find_map(Self::snap),
            _ => None,
        }
    }

    /// The name the subshape had before a split left pieces of it on several solids.
    #[must_use]
    pub fn uncut(&self) -> &Self {
        match (&self.tag, self.parents.first()) {
            (NameTag::SplitPiece { .. }, Some(whole)) => whole.uncut(),
            _ => self,
        }
    }

    /// This name with every [`NameTag::Twin`] replaced by its first parent and
    /// the parents sorted, equal for every name that untwins to one shared name.
    #[must_use]
    pub fn untwined(&self) -> Self {
        if let (NameTag::Twin { .. }, Some(shared)) = (&self.tag, self.parents.first()) {
            return shared.untwined();
        }
        let mut parents: Vec<Self> = self.parents.iter().map(Self::untwined).collect();
        parents.sort_unstable();
        Self {
            step: self.step,
            kind: self.kind,
            tag: self.tag.clone(),
            parents,
        }
    }
}

/// `parents` untwined and sorted, so subshapes numbered among equal parents
/// count across twins as they did when the twins shared a name.
#[must_use]
pub fn untwined_parents(parents: &[TopoName]) -> Vec<TopoName> {
    let mut untwined: Vec<TopoName> = parents.iter().map(TopoName::untwined).collect();
    untwined.sort_unstable();
    untwined
}

/// Sorts `parents` and keeps one of those that were one name before later twins had names of
/// their own, so a name counts as many parents as it did.
pub(crate) fn sort_parents(parents: &mut Vec<TopoName>) {
    parents.sort_unstable();
    parents.dedup();
    if parents.iter().any(TopoName::holds_later_twin) {
        let mut seen = HashSet::new();
        parents.retain(|parent| seen.insert(parent.before_later_twins()));
    }
}

/// Geometric snapshot used to repair references when a name no longer resolves.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub centroid: [f64; 3],
    /// Area for faces, length for edges, 0.0 for vertices.
    pub size: f64,
    pub geometry: GeometryKey,
}

/// The kind of surface or curve a subshape lies on, with its orientation and size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GeometryKey {
    /// `normal` is the plane's axis turned by the face's orientation, out of the material on a
    /// right-handed plane.
    Plane {
        normal: [f64; 3],
    },
    Cylinder {
        axis: [f64; 3],
        radius: f64,
    },
    Cone {
        axis: [f64; 3],
        half_angle: f64,
    },
    Sphere {
        radius: f64,
    },
    Torus {
        axis: [f64; 3],
        major: f64,
        minor: f64,
    },
    OtherSurface,
    Line {
        direction: [f64; 3],
    },
    Circle {
        axis: [f64; 3],
        radius: f64,
    },
    OtherCurve,
    Point,
    /// A subshape the kernel can't measure, never repaired by fingerprint.
    Unknown,
}

impl GeometryKey {
    /// The unit normal, axis or direction, `None` for a kind without one.
    #[must_use]
    pub const fn direction(&self) -> Option<[f64; 3]> {
        match *self {
            Self::Plane { normal: along }
            | Self::Line { direction: along }
            | Self::Cylinder { axis: along, .. }
            | Self::Cone { axis: along, .. }
            | Self::Torus { axis: along, .. }
            | Self::Circle { axis: along, .. } => Some(along),
            Self::Sphere { .. }
            | Self::OtherSurface
            | Self::OtherCurve
            | Self::Point
            | Self::Unknown => None,
        }
    }

    /// The variant and its numbers, for a total order and hashing.
    const fn parts(&self) -> (u8, [f64; 5]) {
        match *self {
            Self::Plane { normal: [x, y, z] } => (0, [x, y, z, 0.0, 0.0]),
            Self::Cylinder {
                axis: [x, y, z],
                radius,
            } => (1, [x, y, z, radius, 0.0]),
            Self::Cone {
                axis: [x, y, z],
                half_angle,
            } => (2, [x, y, z, half_angle, 0.0]),
            Self::Sphere { radius } => (3, [radius, 0.0, 0.0, 0.0, 0.0]),
            Self::Torus {
                axis: [x, y, z],
                major,
                minor,
            } => (4, [x, y, z, major, minor]),
            Self::OtherSurface => (5, [0.0; 5]),
            Self::Line {
                direction: [x, y, z],
            } => (6, [x, y, z, 0.0, 0.0]),
            Self::Circle {
                axis: [x, y, z],
                radius,
            } => (7, [x, y, z, radius, 0.0]),
            Self::OtherCurve => (8, [0.0; 5]),
            Self::Point => (9, [0.0; 5]),
            Self::Unknown => (10, [0.0; 5]),
        }
    }

    /// This key with its direction mapped by `rotate`.
    #[must_use]
    pub fn rotated(self, rotate: impl Fn([f64; 3]) -> [f64; 3]) -> Self {
        match self {
            Self::Plane { normal } => Self::Plane {
                normal: rotate(normal),
            },
            Self::Cylinder { axis, radius } => Self::Cylinder {
                axis: rotate(axis),
                radius,
            },
            Self::Cone { axis, half_angle } => Self::Cone {
                axis: rotate(axis),
                half_angle,
            },
            Self::Torus { axis, major, minor } => Self::Torus {
                axis: rotate(axis),
                major,
                minor,
            },
            Self::Line { direction } => Self::Line {
                direction: rotate(direction),
            },
            Self::Circle { axis, radius } => Self::Circle {
                axis: rotate(axis),
                radius,
            },
            other => other,
        }
    }
}

impl Fingerprint {
    /// The distance between the centroids plus the change of size.
    #[must_use]
    pub fn distance(&self, other: &Self) -> f64 {
        let apart = self
            .centroid
            .iter()
            .zip(&other.centroid)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt();
        apart + (self.size - other.size).abs()
    }

    /// This fingerprint seen through `placement`.
    #[must_use]
    pub fn transformed(&self, placement: &nalgebra::Isometry3<f64>) -> Self {
        let centroid = placement.transform_point(&self.centroid.into());
        Self {
            centroid: centroid.coords.into(),
            size: self.size,
            geometry: self.geometry.rotated(|v| {
                placement
                    .transform_vector(&nalgebra::Vector3::from(v))
                    .into()
            }),
        }
    }
}

/// Fingerprint numbers closer than this are equal up to rounding noise, which is far smaller, while modeled distances are far larger.
pub const NOISE: f64 = 1e-6;

impl Fingerprint {
    /// Its numbers, in the order [`Self::cmp`] compares them.
    #[must_use]
    pub fn numbers(&self) -> [f64; 10] {
        let (variant, geometry) = self.geometry.parts();
        let mut numbers = [0.0; 10];
        numbers[..3].copy_from_slice(&self.centroid);
        numbers[3] = self.size;
        numbers[4] = f64::from(variant);
        numbers[5..].copy_from_slice(&geometry);
        numbers
    }

    /// Whether `other` measures the same subshape, its numbers apart by no more than rounding noise.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        self.numbers()
            .iter()
            .zip(other.numbers())
            .all(|(a, b)| (a - b).abs() < NOISE)
    }
}

/// `items` in the order of [`Fingerprint::cmp`], except that numbers tie while each gap between them in sorted order is under [`NOISE`] and the next number decides.
pub fn sort_by_fingerprint<T>(items: Vec<T>, fingerprint: impl Fn(&T) -> Fingerprint) -> Vec<T> {
    fn sort_from<T>(items: &mut [([f64; 10], T)], level: usize) {
        if level == 10 || items.len() < 2 {
            return;
        }
        items.sort_by(|(a, _), (b, _)| a[level].total_cmp(&b[level]));
        // Ties chain and end at gaps, unlike rounding to a grid, so only a gap about NOISE wide can turn the order.
        let mut start = 0;
        for end in 1..=items.len() {
            if end == items.len() || items[end].0[level] - items[end - 1].0[level] >= NOISE {
                sort_from(&mut items[start..end], level + 1);
                start = end;
            }
        }
    }
    let mut keyed: Vec<([f64; 10], T)> = items
        .into_iter()
        .map(|item| (fingerprint(&item).numbers(), item))
        .collect();
    sort_from(&mut keyed, 0);
    keyed.into_iter().map(|(_, item)| item).collect()
}

impl Eq for Fingerprint {}

impl Hash for Fingerprint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (variant, numbers) = self.geometry.parts();
        variant.hash(state);
        for x in self.centroid.iter().chain([&self.size]).chain(&numbers) {
            x.to_bits().hash(state);
        }
    }
}

impl Ord for Fingerprint {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, a_numbers) = self.geometry.parts();
        let (b, b_numbers) = other.geometry.parts();
        self.centroid
            .iter()
            .zip(&other.centroid)
            .map(|(x, y)| x.total_cmp(y))
            .chain([self.size.total_cmp(&other.size), a.cmp(&b)])
            .chain(
                a_numbers
                    .iter()
                    .zip(&b_numbers)
                    .map(|(x, y)| x.total_cmp(y)),
            )
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}

impl PartialOrd for Fingerprint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// How a [`TopoRef`] chooses among the live fragments its name resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RefSelector {
    /// Select every live subshape currently produced by this semantic name.
    All,
    /// Select one live subshape using adjacency first, then fingerprint repair.
    Single,
    /// Select one fragment by index into the deterministically sorted live list.
    Fragment { index: u32 },
    /// Like `Single`, but once the name is gone only what lies where the pick lay is taken, every
    /// piece of it, else what lies on the one line or surface near it between the same neighbors.
    Near(Box<Place>),
}

impl RefSelector {
    /// Whether both choose the same of the subshapes with one name, wherever each was picked.
    #[must_use]
    pub fn chooses_like(&self, other: &Self) -> bool {
        let one = |selector: &Self| matches!(selector, Self::Single | Self::Near(_));
        self == other || one(self) && one(other)
    }
}

/// A user-held reference: semantic name plus enough context to choose a live fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TopoRef {
    pub name: TopoName,
    pub selector: RefSelector,
    pub fingerprint: Fingerprint,
    pub adjacency: Vec<TopoName>,
}
