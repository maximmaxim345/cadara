//! Assemblies of cubes with an exploded view.

use super::{assembly_of, data_id, face_at, instance, source_cube, Fixed};
use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance};
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::{Along, ExplodeStep, Exploded, Explosion, Extent};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::session::AssemblySession;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use project::DataId;
use uuid::Uuid;

pub const VIEW: Uuid = Uuid::from_u128(100);
pub const X: Along = Along::of_assembly([1.0, 0.0, 0.0]);
pub const Y: Along = Along::of_assembly([0.0, 1.0, 0.0]);
pub const Z: Along = Along::of_assembly([0.0, 0.0, 1.0]);

pub fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// Moves `parts` by `distance` `along` a line.
pub fn step(number: u128, parts: &[u128], along: Along, distance: f64) -> ExplodeStep {
    ExplodeStep {
        id: id(200 + number),
        instances: parts.iter().map(|p| id(*p)).collect(),
        along,
        distance,
        evenly: false,
    }
}

pub fn explosion(steps: Vec<ExplodeStep>) -> Explosion {
    Explosion {
        id: VIEW,
        name: "Exploded 1".into(),
        steps,
        trails: true,
    }
}

/// Three cubes at x 0, 2 and 4, the first grounded, with `steps` as an exploded view.
pub fn row(steps: Vec<ExplodeStep>) -> (Assembly, Fixed) {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 2.0, false), (3, 4.0, false)]);
    assembly.apply(AssemblyTransaction::AddExplosion(explosion(steps)));
    (assembly, Fixed::of(&[(cube, source_cube())]))
}

/// A cube held on the top of a grounded one by a joint of `kind` turned by `angle_deg`.
pub fn stacked(kind: JointKind, angle_deg: f64) -> (Assembly, Fixed) {
    let cube = data_id();
    let source = source_cube();
    let snap = |part: u128, z: f64| {
        Some(Box::new(Snap::new(
            id(part),
            SnapGeometry::FaceCenter(face_at(&source, [0.5, 0.5, z])),
            None,
        )))
    };
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 5.0, false)]);
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(10),
        kind,
        first: snap(2, 0.0),
        second: snap(1, 1.0),
        angle_deg,
        ..Joint::default()
    }));
    (assembly, Fixed::of(&[(cube, source)]))
}

/// A session showing the exploded view up to the step `until`, or fully apart.
pub fn apart(until: Option<Uuid>) -> AssemblySession {
    AssemblySession {
        exploded: Some(Exploded {
            explosion: VIEW,
            extent: until.map_or(Extent::APART, Extent::UpTo),
        }),
        ..AssemblySession::default()
    }
}

/// Where `built` shows the origin of each part.
pub fn shown(built: &BuiltAssembly) -> Vec<(Uuid, [f64; 3])> {
    built
        .model
        .occurrences
        .iter()
        .map(|o| (o.id, o.placement.translation.vector.into()))
        .collect()
}

/// `source` placed at `at`.
pub fn placed(part: u128, source: DataId, at: [f64; 3], grounded: bool) -> Instance {
    Instance {
        placement: Placement {
            translation: at,
            rotation_deg: [0.0; 3],
        },
        ..instance(part, source, 0.0, grounded)
    }
}

/// An assembly placing `parts`.
pub fn assembly_with(parts: Vec<Instance>) -> Assembly {
    let mut assembly = Assembly::default();
    for part in parts {
        assembly.apply(AssemblyTransaction::AddInstance(part));
    }
    assembly
}

/// The assembly built with `steps` shown apart.
pub fn shown_apart(
    mut assembly: Assembly,
    sources: &Fixed,
    steps: Vec<ExplodeStep>,
) -> BuiltAssembly {
    assembly.apply(AssemblyTransaction::AddExplosion(explosion(steps)));
    assembly.build(Some(&apart(None)), sources)
}
