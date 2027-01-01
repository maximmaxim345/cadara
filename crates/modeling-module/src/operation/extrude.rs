use super::sweep::is_default;
use crate::profile::RegionRef;
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// How far an extrude reaches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExtrudeExtent {
    /// A fixed depth along the sketch normal (negative extrudes backward).
    Blind { depth: f64 },
    /// Half the depth on each side of the sketch plane.
    Symmetric { depth: f64 },
    /// Independent distances behind and in front of the sketch plane.
    TwoSides { start: f64, end: f64 },
    /// Far enough to pass the whole body in both directions.
    ThroughAll,
    /// Up to the plane of the referenced flat face, or to the referenced curved face itself.
    UpToFace(Box<TopoRef>),
    /// Up to the first face of the body hit along the sketch normal.
    UpToNext,
    /// Up to the whole plane of a datum step.
    UpToDatum(Uuid),
    /// Like `UpToNext`, looking for the body against the sketch normal first.
    UpToNextBackward,
}

impl ExtrudeExtent {
    /// Whether the extent ends on a picked face or datum plane.
    #[must_use]
    pub const fn ends_on_face_or_datum(&self) -> bool {
        matches!(self, Self::UpToFace(_) | Self::UpToDatum(_))
    }

    /// Whether the length of the tool may come from the triangles of the body.
    pub(crate) const fn measures_body(&self) -> bool {
        matches!(
            self,
            Self::ThroughAll | Self::UpToFace(_) | Self::UpToNext | Self::UpToNextBackward
        )
    }

    /// To next, looking for the body against the sketch normal first for `backward`.
    #[must_use]
    pub const fn to_next(backward: bool) -> Self {
        if backward {
            Self::UpToNextBackward
        } else {
            Self::UpToNext
        }
    }

    /// Whether the extent ends where the profile first meets the body.
    #[must_use]
    pub const fn ends_on_next(&self) -> bool {
        matches!(self, Self::UpToNext | Self::UpToNextBackward)
    }

    /// Whether Flip has turned the extent against the profile normal, `None` for one Flip
    /// can't turn.
    #[must_use]
    pub const fn flipped(&self) -> Option<bool> {
        match self {
            Self::Blind { depth } => Some(*depth < 0.0),
            Self::UpToNext => Some(false),
            Self::UpToNextBackward => Some(true),
            _ => None,
        }
    }
}

impl Default for ExtrudeExtent {
    fn default() -> Self {
        Self::Blind { depth: 1.0 }
    }
}

impl Eq for ExtrudeExtent {}

impl Hash for ExtrudeExtent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Blind { depth } => {
                0u8.hash(state);
                depth.to_bits().hash(state);
            }
            Self::Symmetric { depth } => {
                1u8.hash(state);
                depth.to_bits().hash(state);
            }
            Self::TwoSides { start, end } => {
                2u8.hash(state);
                start.to_bits().hash(state);
                end.to_bits().hash(state);
            }
            Self::ThroughAll => 3u8.hash(state),
            Self::UpToFace(reference) => {
                4u8.hash(state);
                reference.hash(state);
            }
            Self::UpToNext => 5u8.hash(state),
            Self::UpToDatum(id) => {
                6u8.hash(state);
                id.hash(state);
            }
            Self::UpToNextBackward => 7u8.hash(state),
        }
    }
}

/// Which enclosed sketch areas an extrude targets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegionSelection {
    /// Every region of the sketch.
    #[default]
    All,
    Regions(Vec<RegionRef>),
}

impl RegionSelection {
    /// Whether no region is picked.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Regions(list) if list.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extrude {
    pub sketch_id: Uuid,
    pub extent: ExtrudeExtent,
    /// The mode the user picked, `None` while the depth's sign decides it.
    pub picked_mode: Option<ExtrudeMode>,
    /// Gives a New body its own copy of a face, edge or corner it shares with another body, extruded
    /// from it, up to it or from the same region. Extrudes saved before it keep sharing it, and a
    /// later step may then make another body of theirs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owns_faces: bool,
    pub regions: RegionSelection,
    /// Planar body faces extruded along their outward normals instead of sketch regions.
    pub faces: Vec<TopoRef>,
    /// Reads the normals of `faces` out of the material, which extrudes saved before it read
    /// from the face's plane axis, into the material on some revolved, mirrored and chamfered faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub faces_oriented: bool,
    /// Ends a flat To face on the face's plane, slanting under a tilted one, where extrudes saved
    /// before it end flat at the depth the plane has on the sketch plane's normal through its origin.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ends_on_plane: bool,
    /// How far the sides of a Distance extrude lean out along it, in radians, negative leaning in.
    #[serde(default, skip_serializing_if = "is_default")]
    pub taper: f64,
}

impl Eq for Extrude {}

impl Hash for Extrude {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sketch_id.hash(state);
        self.extent.hash(state);
        self.picked_mode.hash(state);
        self.regions.hash(state);
        self.faces.hash(state);
        self.faces_oriented.hash(state);
        self.ends_on_plane.hash(state);
        self.taper.to_bits().hash(state);
    }
}

impl Default for Extrude {
    fn default() -> Self {
        Self {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::default(),
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }
    }
}

impl Extrude {
    /// How the extrude combines with the part: the picked mode, else
    /// Subtract for a negative depth and Add otherwise.
    #[must_use]
    pub const fn mode(&self) -> ExtrudeMode {
        if let Some(mode) = self.picked_mode {
            return mode;
        }
        match self.extent {
            ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } if depth < 0.0 => {
                ExtrudeMode::Subtract
            }
            _ => ExtrudeMode::Add,
        }
    }

    /// Keeps the mode the depth gives now, whatever the depth becomes later.
    pub fn pin_mode(&mut self) {
        let mode = self.mode();
        self.picked_mode.get_or_insert(mode);
    }

    /// Runs a Distance or To next extrude the other way along the profile normal.
    pub fn flip(&mut self) {
        match &mut self.extent {
            ExtrudeExtent::Blind { depth } => *depth = -*depth,
            extent @ ExtrudeExtent::UpToNext => *extent = ExtrudeExtent::UpToNextBackward,
            extent @ ExtrudeExtent::UpToNextBackward => *extent = ExtrudeExtent::UpToNext,
            _ => {}
        }
    }

    /// Picks `mode`, keeping the direction the depth runs.
    pub const fn pick_mode(&mut self, mode: ExtrudeMode) {
        self.picked_mode = Some(mode);
    }

    /// Changes the extent, keeping a cut the depth's sign made when the new extent has no sign.
    /// Another end face ends on its plane.
    pub fn set_extent(&mut self, extent: ExtrudeExtent) {
        if let ExtrudeExtent::UpToFace(face) = &extent {
            if !matches!(&self.extent, ExtrudeExtent::UpToFace(old) if old.name == face.name) {
                self.ends_on_plane = true;
            }
        }
        let signed = matches!(
            extent,
            ExtrudeExtent::Blind { .. } | ExtrudeExtent::Symmetric { .. }
        );
        if !signed && self.mode() == ExtrudeMode::Subtract {
            self.pin_mode();
        }
        self.extent = extent;
    }

    /// Keeps a negative depth adding while the part has no body to cut, `body_before` telling whether it has one.
    pub fn settle_mode(&mut self, body_before: bool) {
        if !body_before && matches!(self.mode(), ExtrudeMode::Subtract) {
            self.picked_mode.get_or_insert(ExtrudeMode::Add);
        }
    }
}

/// How the warning of an extrude that adds nothing starts.
pub const ADDS_NOTHING: &str = "This adds nothing.";
/// How the warning of an extrude that cuts nothing starts.
pub const REMOVES_NOTHING: &str = "This cut removes nothing.";

/// The warning of a Subtract that removes nothing while Flip would run it into the body.
pub const CUTS_FLIPPED: &str = "This cut removes nothing. Press Flip to cut the other way.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExtrudeMode {
    #[default]
    Add,
    Subtract,
    /// Adds a disjoint solid to the part instead of fusing.
    NewBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ExtrudeChange {
    SetSketchId(Uuid),
    SetExtent(ExtrudeExtent),
    SetMode(Option<ExtrudeMode>),
    SetRegions(RegionSelection),
    SetFaces(Vec<TopoRef>),
    SetFacesOriented(bool),
    SetEndsOnPlane(bool),
    SetOwnsFaces(bool),
    SetTaper(f64),
}

impl Eq for ExtrudeChange {}

impl Hash for ExtrudeChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::SetSketchId(id) => id.hash(state),
            Self::SetExtent(extent) => extent.hash(state),
            Self::SetMode(mode) => mode.hash(state),
            Self::SetRegions(regions) => regions.hash(state),
            Self::SetFaces(faces) => faces.hash(state),
            Self::SetFacesOriented(on) | Self::SetEndsOnPlane(on) | Self::SetOwnsFaces(on) => {
                on.hash(state);
            }
            Self::SetTaper(angle) => angle.to_bits().hash(state),
        }
    }
}

impl crate::operation::Operation for Extrude {
    type Change = ExtrudeChange;

    fn apply_change(&mut self, change: ExtrudeChange) {
        match change {
            ExtrudeChange::SetSketchId(id) => self.sketch_id = id,
            ExtrudeChange::SetExtent(extent) => self.extent = extent,
            ExtrudeChange::SetMode(m) => self.picked_mode = m,
            ExtrudeChange::SetRegions(r) => self.regions = r,
            ExtrudeChange::SetFaces(faces) => self.faces = faces,
            ExtrudeChange::SetFacesOriented(oriented) => self.faces_oriented = oriented,
            ExtrudeChange::SetEndsOnPlane(on_plane) => self.ends_on_plane = on_plane,
            ExtrudeChange::SetOwnsFaces(owns) => self.owns_faces = owns,
            ExtrudeChange::SetTaper(angle) => self.taper = angle,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ExtrudeChange> {
        let mut changes = vec![];
        if self.sketch_id != target.sketch_id {
            changes.push(ExtrudeChange::SetSketchId(target.sketch_id));
        }
        if self.extent != target.extent {
            changes.push(ExtrudeChange::SetExtent(target.extent.clone()));
        }
        if self.picked_mode != target.picked_mode {
            changes.push(ExtrudeChange::SetMode(target.picked_mode));
        }
        if self.regions != target.regions {
            changes.push(ExtrudeChange::SetRegions(target.regions.clone()));
        }
        if self.faces != target.faces {
            changes.push(ExtrudeChange::SetFaces(target.faces.clone()));
        }
        if self.faces_oriented != target.faces_oriented {
            changes.push(ExtrudeChange::SetFacesOriented(target.faces_oriented));
        }
        if self.ends_on_plane != target.ends_on_plane {
            changes.push(ExtrudeChange::SetEndsOnPlane(target.ends_on_plane));
        }
        if self.owns_faces != target.owns_faces {
            changes.push(ExtrudeChange::SetOwnsFaces(target.owns_faces));
        }
        if self.taper.to_bits() != target.taper.to_bits() {
            changes.push(ExtrudeChange::SetTaper(target.taper));
        }
        changes
    }
}

impl ExtrudeChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSketchId(_) => "Set sketch",
            Self::SetExtent(_) | Self::SetEndsOnPlane(_) => "Set extent",
            Self::SetMode(_) | Self::SetOwnsFaces(_) => "Set operation",
            Self::SetRegions(_) => "Set regions",
            Self::SetFaces(_) | Self::SetFacesOriented(_) => "Set faces",
            Self::SetTaper(_) => "Set taper",
        }
    }
}
