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
    /// Up to the referenced planar face of the model.
    UpToFace(Box<TopoRef>),
    /// Up to the first face of the body hit along the sketch normal.
    UpToNext,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extrude {
    pub sketch_id: Uuid,
    pub extent: ExtrudeExtent,
    pub mode: ExtrudeMode,
    pub regions: RegionSelection,
    /// Planar body faces extruded along their outward normals instead of sketch regions.
    pub faces: Vec<TopoRef>,
}

impl Eq for Extrude {}

impl Hash for Extrude {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sketch_id.hash(state);
        self.extent.hash(state);
        self.mode.hash(state);
        self.regions.hash(state);
        self.faces.hash(state);
    }
}

impl Default for Extrude {
    fn default() -> Self {
        Self {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::default(),
            mode: ExtrudeMode::Add,
            regions: RegionSelection::All,
            faces: Vec::new(),
        }
    }
}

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
    SetMode(ExtrudeMode),
    SetRegions(RegionSelection),
    SetFaces(Vec<TopoRef>),
}

impl Eq for ExtrudeChange {}

impl Hash for ExtrudeChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetSketchId(id) => {
                0u8.hash(state);
                id.hash(state);
            }
            Self::SetExtent(extent) => {
                1u8.hash(state);
                extent.hash(state);
            }
            Self::SetMode(m) => {
                3u8.hash(state);
                m.hash(state);
            }
            Self::SetRegions(r) => {
                4u8.hash(state);
                r.hash(state);
            }
            Self::SetFaces(faces) => {
                5u8.hash(state);
                faces.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for Extrude {
    type Change = ExtrudeChange;

    fn apply_change(&mut self, change: ExtrudeChange) {
        match change {
            ExtrudeChange::SetSketchId(id) => self.sketch_id = id,
            ExtrudeChange::SetExtent(extent) => self.extent = extent,
            ExtrudeChange::SetMode(m) => self.mode = m,
            ExtrudeChange::SetRegions(r) => self.regions = r,
            ExtrudeChange::SetFaces(faces) => self.faces = faces,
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
        if self.mode != target.mode {
            changes.push(ExtrudeChange::SetMode(target.mode));
        }
        if self.regions != target.regions {
            changes.push(ExtrudeChange::SetRegions(target.regions.clone()));
        }
        if self.faces != target.faces {
            changes.push(ExtrudeChange::SetFaces(target.faces.clone()));
        }
        changes
    }
}

impl ExtrudeChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetSketchId(_) => "Set sketch",
            Self::SetExtent(_) => "Set extent",
            Self::SetMode(_) => "Set mode",
            Self::SetRegions(_) => "Set regions",
            Self::SetFaces(_) => "Set faces",
        }
    }
}
