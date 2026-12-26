//! Move steps: one body of the document turned and shifted in place.
//!
//! The body keeps its identity and the names of its faces and edges, so
//! later steps picked on it follow it. Where it goes is typed or dragged as a
//! [`Placement`], or follows from two picks laid on each other ([`Align`],
//! `docs/specs/align.md`).

use crate::body::BodyId;
use crate::operation::sketch::{ResolvedFrame, SketchPlane};
use crate::persistent_data::BuiltModel;
use crate::placement::{MovedNumbers, Placement};
use crate::snap::{axis_end, body_axis_frame, frame_at, FaceNormal, SnapError, SnapGeometry};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Isometry3, Vector3};
use occara::shape::Shape;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MoveBody {
    /// The body that moves, `None` until one is picked.
    pub body: Option<BodyId>,
    /// The point the rotations turn about, picked with the body.
    pub pivot: [f64; 3],
    /// Rotations about the pivot, then the shift, kept but not applied while aligned.
    pub placement: Placement,
    /// The picks laid on each other, `None` for a move by `placement`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Box<Align>>,
}

/// A body moved so that `from` on it lies on `to`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Align {
    /// The point on the moved body, `None` until one is picked.
    pub from: Option<AlignPick>,
    /// Where it goes, `None` until picked.
    pub to: Option<AlignTo>,
    /// Both look the same way instead of at each other.
    pub flip: bool,
    /// Gap in mm between the two, along the way `to` looks.
    pub offset: f64,
}

impl Align {
    /// Whether a pick is the axis of a round face, which has no outside to look to.
    #[must_use]
    pub fn takes_axis(&self) -> bool {
        let axis = |pick: &AlignPick| matches!(pick.at, SnapGeometry::CylinderAxis(_));
        self.from.as_ref().is_some_and(axis)
            || matches!(&self.to, Some(AlignTo::Snap(to)) if axis(to))
    }

    /// Whether the body turns less with Flip than without it, on `model` built before the move
    /// or with it as the preview. `false` until both are picked.
    #[must_use]
    pub fn turns_less_flipped(&self, model: &BuiltModel) -> bool {
        let looks = |pick: &AlignPick| {
            let frame = pick.frame(&model.names, &model.shape).ok()?;
            Some(frame * Vector3::z())
        };
        let from = || {
            let before = model.preview.as_ref().and_then(|p| p.align_from);
            before
                .map(Vector3::from)
                .or_else(|| looks(self.from.as_ref()?))
        };
        let to = || match self.to.as_ref()? {
            AlignTo::Snap(to) => looks(to),
            AlignTo::Plane(SketchPlane::World(plane)) => Some(ResolvedFrame::world(*plane).normal),
            AlignTo::Plane(plane) => model
                .datum_frames
                .iter()
                .find(|(id, _)| *plane == SketchPlane::Datum(*id))
                .map(|(_, frame)| frame.normal),
        };
        from()
            .zip(to())
            .is_some_and(|(from, to)| from.dot(&to) > 1e-9)
    }
}

impl Eq for Align {}

impl Hash for Align {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.from.hash(state);
        self.to.hash(state);
        self.flip.hash(state);
        self.offset.to_bits().hash(state);
    }
}

/// Where an [`Align`] puts the body.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlignTo {
    /// Boxed: a snap dwarfs the other variant.
    Snap(Box<AlignPick>),
    /// An origin or datum plane, at its origin.
    Plane(SketchPlane),
}

/// A joint snap on the part's own bodies.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AlignPick {
    pub at: SnapGeometry,
    /// The face an edge, vertex or circle snap was picked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Box<TopoRef>>,
    /// The face or rim at the end the axis of a round face points to, which has no outside of its
    /// own to look to. `None` for other snaps and where neither end has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toward: Option<Box<TopoRef>>,
}

impl AlignPick {
    /// The pick of the snap `at` from the face `on`, on the model `shape` named by `names`.
    #[must_use]
    pub fn new(at: SnapGeometry, on: Option<TopoRef>, names: &NameRegistry, shape: &Shape) -> Self {
        let toward = match &at {
            SnapGeometry::CylinderAxis(face) => axis_end(names, shape, face).map(Box::new),
            _ => None,
        };
        Self {
            at,
            on: on.map(Box::new),
            toward,
        }
    }

    /// The snap's frame on the model `shape` named by `names`, Z out of the material, or along
    /// the axis of a round face to the end it was picked toward.
    ///
    /// # Errors
    /// Returns the [`SnapError`] of geometry that is gone or changed its kind.
    pub fn frame(&self, names: &NameRegistry, shape: &Shape) -> Result<Isometry3<f64>, SnapError> {
        if let SnapGeometry::CylinderAxis(face) = &self.at {
            return body_axis_frame(names, shape, face, self.toward.as_deref())
                .map(|(frame, _)| frame);
        }
        frame_at(
            names,
            shape,
            &self.at,
            self.on.as_deref(),
            FaceNormal::Outward,
        )
    }

    /// Whether the end the axis of a round face was picked toward is gone, so the kernel's
    /// direction of the axis counts.
    #[must_use]
    pub fn lost_end(&self, names: &NameRegistry, shape: &Shape) -> bool {
        let SnapGeometry::CylinderAxis(face) = &self.at else {
            return false;
        };
        body_axis_frame(names, shape, face, self.toward.as_deref()).is_ok_and(|(_, lost)| lost)
    }

    /// Whether the pick names a face, edge or vertex of `body`.
    #[must_use]
    pub fn lies_on(&self, names: &NameRegistry, body: &Shape) -> bool {
        self.at
            .references()
            .into_iter()
            .chain(self.on.as_deref())
            .filter_map(|reference| names.resolve_single(reference))
            .any(|sub| {
                body.faces().any(|f| Shape::from_face(&f).is_same(sub))
                    || body.edges().any(|e| Shape::from_edge(&e).is_same(sub))
                    || body.vertices().any(|v| Shape::from_vertex(&v).is_same(sub))
            })
    }

    /// The subshapes the pick names.
    #[must_use]
    pub fn references(&self) -> Vec<&TopoRef> {
        let mut references = self.at.references();
        references.extend(self.on.as_deref());
        references.extend(self.toward.as_deref());
        references
    }

    pub(crate) fn references_mut(&mut self) -> Vec<&mut TopoRef> {
        let mut references = self.at.references_mut();
        references.extend(self.on.as_deref_mut());
        references.extend(self.toward.as_deref_mut());
        references
    }
}

impl Eq for MoveBody {}

impl Hash for MoveBody {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.body.hash(state);
        for c in self.pivot {
            c.to_bits().hash(state);
        }
        self.placement.hash(state);
        self.align.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MoveBodyChange {
    SetBody {
        body: Option<BodyId>,
        pivot: [f64; 3],
    },
    /// The whole placement, which builds before [`Self::MoveNumbers`] wrote for every move.
    SetPlacement(Placement),
    /// Only the numbers that moved, so moves along other axes made apart both stay.
    MoveNumbers(MovedNumbers),
    /// Aligns the body, or moves it by its placement with `None`.
    SetAlign(Option<Box<Align>>),
}

impl Eq for MoveBodyChange {}

impl Hash for MoveBodyChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetBody { body, pivot } => {
                0u8.hash(state);
                body.hash(state);
                for c in pivot {
                    c.to_bits().hash(state);
                }
            }
            Self::SetPlacement(placement) => {
                1u8.hash(state);
                placement.hash(state);
            }
            Self::MoveNumbers(moved) => {
                2u8.hash(state);
                moved.hash(state);
            }
            Self::SetAlign(align) => {
                3u8.hash(state);
                align.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for MoveBody {
    type Change = MoveBodyChange;

    fn apply_change(&mut self, change: MoveBodyChange) {
        match change {
            MoveBodyChange::SetBody { body, pivot } => {
                self.body = body;
                self.pivot = pivot;
            }
            MoveBodyChange::SetPlacement(placement) => self.placement = placement,
            MoveBodyChange::MoveNumbers(moved) => moved.apply(&mut self.placement),
            MoveBodyChange::SetAlign(align) => self.align = align,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<MoveBodyChange> {
        let mut changes = vec![];
        if self.body != target.body
            || self.pivot.map(f64::to_bits) != target.pivot.map(f64::to_bits)
        {
            changes.push(MoveBodyChange::SetBody {
                body: target.body.clone(),
                pivot: target.pivot,
            });
        }
        let moved = MovedNumbers::between(&self.placement, &target.placement);
        if !moved.is_empty() {
            changes.push(MoveBodyChange::MoveNumbers(moved));
        }
        if self.align != target.align {
            changes.push(MoveBodyChange::SetAlign(target.align.clone()));
        }
        changes
    }
}

impl MoveBodyChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBody { .. } => "Set moved body",
            Self::SetPlacement(_) | Self::MoveNumbers(_) => "Move body",
            Self::SetAlign(_) => "Align body",
        }
    }

    /// Whether this sets all that `earlier` set.
    #[must_use]
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::SetPlacement(_), Self::SetPlacement(_) | Self::MoveNumbers(_))
            | (Self::SetBody { .. }, Self::SetBody { .. })
            | (Self::SetAlign(_), Self::SetAlign(_)) => true,
            (Self::MoveNumbers(own), Self::MoveNumbers(earlier)) => own.covers(earlier),
            _ => false,
        }
    }
}

/// The world point a body's rotations turn about by default: its bounding box center.
#[must_use]
pub fn default_pivot(shape: &Shape) -> Option<[f64; 3]> {
    let (min, max) = shape.bounding_box()?;
    Some([0, 1, 2].map(|i| f64::midpoint(min[i], max[i])))
}
