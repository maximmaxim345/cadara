//! Documents that place a cube or each other, among them a base with a lid.

use super::{assembly_of, data_id, face_at, source_cube, source_rod};
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, SourceError, Sources};
use assembly_module::flexible::{Flexible, PlacedWith};
use assembly_module::joint::{Joint, JointKind, Snap};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::{Isometry3, Point3};
use project::DataId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const BASE: u128 = 900;
pub const LID: u128 = 901;
/// Fixed to the end of the lid.
pub const HANDLE: u128 = 902;

pub const HINGE: u128 = 1;
pub const HOLD: u128 = 2;

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];

pub const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

type Built = HashMap<(DataId, Option<Flexible>), Arc<BuiltAssembly>>;

/// Documents that place a cube, a rod of 4 mm or each other.
pub struct Documents {
    pub cube: (DataId, Arc<BuiltModel>),
    pub rod: (DataId, Arc<BuiltModel>),
    pub assemblies: HashMap<DataId, Assembly>,
    built: Mutex<Built>,
}

impl Sources for Documents {
    fn built(&self, data: DataId, with: PlacedWith<'_>) -> Result<Arc<BuiltModel>, SourceError> {
        for (part, model) in [&self.cube, &self.rod] {
            if data == *part {
                return Ok(Arc::clone(model));
            }
        }
        let built = self.assembly(data, with).ok_or(SourceError::Missing)?;
        Ok(Arc::clone(&built.model))
    }

    fn assembly(&self, data: DataId, with: PlacedWith<'_>) -> Option<Arc<BuiltAssembly>> {
        let assembly = self.assemblies.get(&data)?;
        let flexible = with.flexible.map(|flexible| flexible.effective(assembly));
        let key = (data, flexible.filter(|flexible| !flexible.is_empty()));
        let known = self.built.lock().unwrap().get(&key).cloned();
        Some(known.unwrap_or_else(|| {
            let built = Arc::new((key.1.as_ref()).map_or_else(
                || assembly.build(None, self),
                |flexible| assembly.build_flexed(flexible, None, self),
            ));
            self.built.lock().unwrap().insert(key, Arc::clone(&built));
            built
        }))
    }
}

impl Documents {
    pub fn new() -> Self {
        Self {
            cube: (data_id(), source_cube()),
            rod: (data_id(), source_rod(0.5, 4.0)),
            assemblies: HashMap::new(),
            built: Mutex::default(),
        }
    }

    pub fn add(&mut self, assembly: Assembly) -> DataId {
        let data = data_id();
        self.assemblies.insert(data, assembly);
        data
    }

    /// Puts `assembly` in place of the document `data`.
    pub fn edit(&mut self, data: DataId, assembly: Assembly) {
        self.assemblies.insert(data, assembly);
        self.built.lock().unwrap().clear();
    }

    pub fn document(&self, data: DataId) -> Arc<BuiltAssembly> {
        self.assembly(data, PlacedWith::NOTHING).unwrap()
    }

    /// The face of the cube at `path` whose center lies `at` in it, on the instance leading there.
    pub fn snap(&self, assembly: &Assembly, path: &[u128], at: [f64; 3]) -> Option<Box<Snap>> {
        let (first, inside) = path.split_first().unwrap();
        let mut source = assembly.instance(id(*first)).unwrap().source;
        let face = if inside.is_empty() {
            face_at(&self.cube.1, at)
        } else {
            let model = &self.document(source).model;
            let mut place = Isometry3::identity();
            for part in inside {
                let around = self.document(source);
                let inner = around.model.occurrences.iter().find(|o| o.id == id(*part));
                place *= inner.unwrap().placement;
                source = self.assemblies[&source].instance(id(*part)).unwrap().source;
            }
            face_at(model, (place * Point3::from(at)).into())
        };
        let at = SnapGeometry::FaceCenter(face);
        Some(Box::new(Snap::new(id(*first), at, None)))
    }

    /// Joins the bottom of the first part to the top of the second, `along` X from it and `up`.
    pub fn join(
        &self,
        assembly: &mut Assembly,
        (joint, kind): (u128, JointKind),
        parts: [&[u128]; 2],
        [along, up]: [f64; 2],
        angle: f64,
    ) {
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: id(joint),
            name: format!("Joint {joint}"),
            kind,
            first: self.snap(assembly, parts[0], BOTTOM),
            second: self.snap(assembly, parts[1], TOP),
            offset: [along, 0.0, up],
            angle_deg: angle,
            together: true,
            ..Joint::default()
        }));
    }

    /// A lid of 40 mm hinged on a base, open by `angle`, with a handle fixed to its end.
    pub fn lid(&self, angle: f64) -> Assembly {
        let mut lid = assembly_of(
            self.cube.0,
            &[(BASE, 0.0, true), (LID, 5.0, false), (HANDLE, 10.0, false)],
        );
        let hinge = (HINGE, JointKind::Revolute);
        self.join(&mut lid, hinge, [&[LID], &[BASE]], [0.0, 0.0], angle);
        let hold = (HOLD, JointKind::Rigid);
        self.join(&mut lid, hold, [&[HANDLE], &[LID]], [40.0, 0.0], 0.0);
        lid
    }

    pub fn build(&self, assembly: &Assembly) -> BuiltAssembly {
        assembly.build(None, self)
    }
}

pub fn flexible(instance: u128) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: id(instance),
        change: InstanceChange::SetFlexible(true),
    }
}

/// An assembly placing `source` flexible and grounded as `part`, `x` along X.
pub fn placing(part: u128, source: DataId, x: f64) -> Assembly {
    let mut assembly = assembly_of(source, &[(part, x, true)]);
    assembly.apply(flexible(part));
    assembly
}

/// The placements of the cubes, by their own ids.
pub fn cubes(built: &BuiltAssembly) -> HashMap<u128, Isometry3<f64>> {
    let mut cubes = HashMap::new();
    for part in &built.model.occurrences {
        if let Some(inner) = built.inside(part.id) {
            assert!(Arc::ptr_eq(&inner.model, &part.source));
            let within = self::cubes(inner).into_iter();
            cubes.extend(within.map(|(cube, at)| (cube, part.placement * at)));
        } else {
            cubes.insert(part.id.as_u128(), part.placement);
        }
    }
    cubes
}
