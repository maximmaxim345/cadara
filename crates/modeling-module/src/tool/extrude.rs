//! The inputs of the Extrude dialog: its profiles, its extent with the End face, its mode and
//! Flip, and how a new Extrude starts from the part and the selection.

use super::sizes::{default_depth, default_face_depth};
use super::StepTool;
use crate::expression::{Expression, Parameter};
use crate::number::{Input, Number};
use crate::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use crate::operation::sketch::Sketch;
use crate::operation::ModelingOperation;
use crate::persistent_data::Step;
use crate::topo::name::TopoRef;
use uuid::Uuid;

/// The Extent choices of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtentKind {
    /// Distance.
    Blind,
    Symmetric,
    ThroughAll,
    /// To face, ending on a picked face or datum plane.
    UpToFace,
    UpToNext,
}

impl ExtentKind {
    /// The choice showing `extent`, `None` for one the dialog does not offer.
    #[must_use]
    pub const fn of(extent: &ExtrudeExtent) -> Option<Self> {
        match extent {
            ExtrudeExtent::Blind { .. } => Some(Self::Blind),
            ExtrudeExtent::Symmetric { .. } => Some(Self::Symmetric),
            ExtrudeExtent::ThroughAll => Some(Self::ThroughAll),
            ExtrudeExtent::UpToFace(_) | ExtrudeExtent::UpToDatum(_) => Some(Self::UpToFace),
            ExtrudeExtent::UpToNext | ExtrudeExtent::UpToNextBackward => Some(Self::UpToNext),
            ExtrudeExtent::TwoSides { .. } => None,
        }
    }
}

/// An input Accept waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtrudeInput {
    Profiles,
    EndFace,
}

impl ExtrudeInput {
    /// The sentence asking for this input's picks.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Profiles => "Pick the regions or faces to extrude.",
            Self::EndFace => "Pick the face or plane to extrude up to.",
        }
    }
}

/// The first input `extrude` still needs before Accept, `end_face_pending` while To face
/// waits for its pick.
#[must_use]
pub const fn missing(extrude: &Extrude, end_face_pending: bool) -> Option<ExtrudeInput> {
    if extrude.faces.is_empty()
        && matches!(&extrude.regions, RegionSelection::Regions(list) if list.is_empty())
    {
        Some(ExtrudeInput::Profiles)
    } else if end_face_pending && !extrude.extent.ends_on_face_or_datum() {
        Some(ExtrudeInput::EndFace)
    } else {
        None
    }
}

/// Starts a new Extrude on the newest unsuppressed sketch of `steps`, the built ones
/// ([`StepTool::built_steps`]), half as deep as the sketch is large, with no profiles picked yet.
pub fn start(extrude: &mut Extrude, steps: &[Step]) {
    let last_sketch =
        steps
            .iter()
            .rev()
            .filter(|s| !s.suppressed)
            .find_map(|s| match &s.operation {
                ModelingOperation::Sketch(sketch) => Some((s.id, sketch)),
                _ => None,
            });
    if let Some((sketch_id, sketch)) = last_sketch {
        extrude.sketch_id = sketch_id;
        extrude.extent = ExtrudeExtent::Blind {
            depth: default_depth(sketch),
        };
    }
    extrude.regions = RegionSelection::Regions(vec![]);
}

/// Ends `extrude` on the one selected datum plane `datums` holds, when the selection also has
/// profiles: regions or a flat face.
pub fn end_on_selected_datum(extrude: &mut Extrude, datums: &[Uuid], profiles: bool) {
    if let ([datum], true) = (datums, profiles) {
        extrude.set_extent(ExtrudeExtent::UpToDatum(*datum));
    }
}

/// Extrudes the flat faces `faces` along their normals in place of sketch regions.
pub fn take_faces(extrude: &mut Extrude, faces: Vec<TopoRef>) {
    // Every face of a step reads its normal out of the material once its faces change.
    extrude.faces_oriented |= faces != extrude.faces;
    extrude.faces = faces;
    extrude.regions = RegionSelection::Regions(vec![]);
}

/// Extrudes the regions `regions` of the sketch `sketch_id` in place of faces.
pub fn take_regions(extrude: &mut Extrude, sketch_id: Uuid, regions: RegionSelection) {
    extrude.faces.clear();
    extrude.sketch_id = sketch_id;
    extrude.regions = regions;
}

/// Ends `extrude` on the flat face `face`.
pub fn end_on_face(extrude: &mut Extrude, face: TopoRef) {
    extrude.set_extent(ExtrudeExtent::UpToFace(Box::new(face)));
}

/// Ends `extrude` on the plane of the datum step `datum`.
pub fn end_on_datum(extrude: &mut Extrude, datum: Uuid) {
    extrude.set_extent(ExtrudeExtent::UpToDatum(datum));
}

/// Sizes a new Extrude's depth to its first profiles: half the first face, or half the sketch
/// `sketch` it extrudes.
pub fn size_to_profiles(extrude: &mut Extrude, sketch: Option<&Sketch>) {
    if let ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } = &mut extrude.extent
    {
        if !extrude.faces.is_empty() {
            *depth = default_face_depth(&extrude.faces);
        } else if let Some(sketch) = sketch {
            *depth = default_depth(sketch);
        }
    }
}

/// What choosing an Extent does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtentChoice {
    /// The Extrude with the new extent.
    Set(Extrude),
    /// To face, which waits for its End face, `true` while the extent does not end on one yet.
    AwaitsEndFace(bool),
}

impl StepTool<'_> {
    /// The drafted Extrude.
    fn drafted_extrude(&self) -> Option<&Extrude> {
        match &self.draft()?.item.operation {
            ModelingOperation::Extrude(e) => Some(e),
            _ => None,
        }
    }

    /// What choosing `kind` as the drafted Extrude's Extent does: a Distance keeps the depth it
    /// has or starts from the profiles' size, To face waits for its End face.
    #[must_use]
    pub fn extent(&self, kind: ExtentKind) -> Option<ExtentChoice> {
        let extrude = self.drafted_extrude()?;
        let depth = Number::Depth
            .get(&ModelingOperation::Extrude(extrude.clone()))
            .or_else(|| {
                if !extrude.faces.is_empty() {
                    return Some(default_face_depth(&extrude.faces));
                }
                match self.step(extrude.sketch_id).map(|s| &s.operation) {
                    Some(ModelingOperation::Sketch(sketch)) => Some(default_depth(sketch)),
                    _ => None,
                }
            })
            .unwrap_or(1.0);
        let extent = match kind {
            ExtentKind::UpToFace => {
                return Some(ExtentChoice::AwaitsEndFace(
                    !extrude.extent.ends_on_face_or_datum(),
                ));
            }
            ExtentKind::Blind => ExtrudeExtent::Blind { depth },
            ExtentKind::Symmetric => ExtrudeExtent::Symmetric { depth },
            ExtentKind::ThroughAll => ExtrudeExtent::ThroughAll,
            ExtentKind::UpToNext if extrude.extent.ends_on_next() => extrude.extent.clone(),
            ExtentKind::UpToNext => ExtrudeExtent::UpToNext,
        };
        let mut extrude = extrude.clone();
        extrude.set_extent(extent);
        Some(ExtentChoice::Set(extrude))
    }

    /// Whether Flip has turned the drafted Extrude against the profile normal, by the value its
    /// depth has now. `None` for an extent Flip can't turn. `outer` holds the parameters of the
    /// assembly around the part.
    #[must_use]
    pub fn flip_pressed(&self, outer: &[Parameter]) -> Option<bool> {
        match self.resolved(outer)? {
            ModelingOperation::Extrude(extrude) => extrude.extent.flipped(),
            _ => None,
        }
    }

    /// The drafted Extrude run the other way, and the expression its depth reads then, negated,
    /// when Flip turned the depth around. An Extrude keeps adding while the part has no body.
    #[must_use]
    pub fn flipped(&self) -> Option<(Extrude, Option<Expression>)> {
        let before = self.drafted_extrude()?;
        let mut after = before.clone();
        after.flip();
        after.settle_mode(self.body_before());
        let depth = |e: &Extrude| match e.extent {
            ExtrudeExtent::Blind { depth } => depth,
            _ => 0.0,
        };
        let input = Input::Number(Number::Depth);
        let negated = (depth(before) * depth(&after) < 0.0)
            .then(|| {
                self.draft()?
                    .item
                    .expressions
                    .iter()
                    .find(|(i, _)| *i == input)
            })
            .flatten()
            .map(|(_, expression)| expression.negated());
        Some((after, negated))
    }
}
