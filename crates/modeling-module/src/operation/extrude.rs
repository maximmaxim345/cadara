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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Extrude {
    pub sketch_id: Uuid,
    pub extent: ExtrudeExtent,
    /// The mode the user picked, `None` while the depth's sign decides it.
    pub picked_mode: Option<ExtrudeMode>,
    /// Whether Flip set `picked_mode`, which then clears once the depth's sign gives that mode.
    pub flip_pinned: bool,
    pub regions: RegionSelection,
    /// Planar body faces extruded along their outward normals instead of sketch regions.
    pub faces: Vec<TopoRef>,
}

impl Default for Extrude {
    fn default() -> Self {
        Self {
            sketch_id: Uuid::nil(),
            extent: ExtrudeExtent::default(),
            picked_mode: None,
            flip_pinned: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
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
        self.depth_mode()
    }

    const fn depth_mode(&self) -> ExtrudeMode {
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

    /// Runs a Distance extrude the other way along the profile normal, keeping its mode.
    pub fn flip(&mut self) {
        let ExtrudeExtent::Blind { depth } = self.extent else {
            return;
        };
        let mode = self.mode();
        self.extent = ExtrudeExtent::Blind { depth: -depth };
        if self.picked_mode.is_none() || self.flip_pinned {
            let pinned = self.depth_mode() != mode;
            self.picked_mode = pinned.then_some(mode);
            self.flip_pinned = pinned;
        }
    }

    /// Sets a signed depth, dropping a pin of Flip that its sign now gives.
    pub fn set_depth(&mut self, depth: f64) {
        if let ExtrudeExtent::Blind { depth: d } | ExtrudeExtent::Symmetric { depth: d } =
            &mut self.extent
        {
            *d = depth;
        }
        if self.flip_pinned && self.picked_mode == Some(self.depth_mode()) {
            self.picked_mode = None;
            self.flip_pinned = false;
        }
    }

    /// Picks `mode`, turning a positive Distance depth into the body for Subtract and a negative one out of it for Add.
    pub fn pick_mode(&mut self, mode: ExtrudeMode) {
        self.picked_mode = Some(mode);
        self.flip_pinned = false;
        if let ExtrudeExtent::Blind { depth } = &mut self.extent {
            let against = match mode {
                ExtrudeMode::Add => *depth < 0.0,
                ExtrudeMode::Subtract => *depth > 0.0,
                ExtrudeMode::NewBody => false,
            };
            if against {
                *depth = -*depth;
            }
        }
    }

    /// Changes the extent, keeping a cut the depth's sign made when the new extent has no sign.
    pub fn set_extent(&mut self, extent: ExtrudeExtent) {
        let signed = matches!(
            extent,
            ExtrudeExtent::Blind { .. } | ExtrudeExtent::Symmetric { .. }
        );
        if !signed && self.mode() == ExtrudeMode::Subtract {
            self.pin_mode();
        }
        if !signed {
            self.flip_pinned = false;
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExtrudeMode {
    #[default]
    Add,
    Subtract,
    /// Adds a disjoint solid to the part instead of fusing.
    NewBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExtrudeChange {
    SetSketchId(Uuid),
    SetExtent(ExtrudeExtent),
    SetMode(Option<ExtrudeMode>),
    SetFlipPinned(bool),
    SetRegions(RegionSelection),
    SetFaces(Vec<TopoRef>),
}

impl crate::operation::Operation for Extrude {
    type Change = ExtrudeChange;

    fn apply_change(&mut self, change: ExtrudeChange) {
        match change {
            ExtrudeChange::SetSketchId(id) => self.sketch_id = id,
            ExtrudeChange::SetExtent(extent) => self.extent = extent,
            ExtrudeChange::SetMode(m) => self.picked_mode = m,
            ExtrudeChange::SetFlipPinned(pinned) => self.flip_pinned = pinned,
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
        if self.picked_mode != target.picked_mode {
            changes.push(ExtrudeChange::SetMode(target.picked_mode));
        }
        if self.flip_pinned != target.flip_pinned {
            changes.push(ExtrudeChange::SetFlipPinned(target.flip_pinned));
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
            Self::SetMode(_) | Self::SetFlipPinned(_) => "Set mode",
            Self::SetRegions(_) => "Set regions",
            Self::SetFaces(_) => "Set faces",
        }
    }
}
