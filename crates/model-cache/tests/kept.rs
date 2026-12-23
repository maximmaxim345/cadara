//! Instances keeping a version of their part, built beside the part as it is now.

use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, JointError, SourceError};
use assembly_module::joint::{Joint, Snap};
use assembly_module::AssemblyModule;
use model_cache::{ModelCache, Shown};
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction};
use modeling_module::snap::{SnapError, SnapGeometry};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use project::{ChangeBuilder, DataId, LogKey, TakenHistory};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

const KEPT: u128 = 1;
const FOLLOWING: u128 = 2;

fn keep(f: &mut Fixture, assembly: DataId, id: u128) {
    let kept = TakenHistory {
        branch: f.project().current_branch(),
        taken: f.project().heads(),
    };
    set_kept(f, assembly, id, Some(kept));
}

fn set_kept(f: &mut Fixture, assembly: DataId, id: u128, kept: Option<TakenHistory>) {
    f.change(
        assembly,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(id),
            change: InstanceChange::SetKept(kept),
        },
    );
}

/// The bodies each instance of `assembly` shows, in list order.
fn bodies(built: &BuiltModel) -> Vec<usize> {
    built
        .occurrences
        .iter()
        .map(|o| o.source.bodies.len())
        .collect()
}

fn delete_document(f: &mut Fixture, data: DataId) {
    let view = f.view();
    let mut cb = ChangeBuilder::from(&*view);
    let document = view.owner_of(data).unwrap();
    view.open_document(document).unwrap().delete(&mut cb);
    f.apply(cb);
}

fn assembled(f: &Fixture, assembly: DataId) -> Arc<BuiltAssembly> {
    let shown = ModelCache::new(modules::kinds()).shown(&f.view(), assembly);
    shown.as_ref().and_then(Shown::output).unwrap()
}

/// An assembly placing a part of one cube twice, the first keeping it so, then a second cube in the part.
fn two_versions() -> (Fixture, DataId, DataId) {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, KEPT, part, 0.0);
    f.place(assembly, FOLLOWING, part, 20.0);
    keep(&mut f, assembly, KEPT);
    f.cube(part, 5.0, 3);
    (f, part, assembly)
}

#[test]
fn one_view_builds_a_part_at_two_histories() {
    let (mut f, part, assembly) = two_versions();
    let cache = ModelCache::new(modules::kinds());
    let built = cache.built(&f.view(), assembly).unwrap();
    assert_eq!(bodies(&built), [1, 2]);

    f.cube(part, 10.0, 5);
    let later = cache.built(&f.view(), assembly).unwrap();
    assert_eq!(bodies(&later), [1, 3]);
    assert!(
        Arc::ptr_eq(&built.occurrences[0].source, &later.occurrences[0].source),
        "a change of the part does not build the kept version again"
    );

    keep(&mut f, assembly, KEPT);
    set_kept(&mut f, assembly, FOLLOWING, None);
    let updated = cache.built(&f.view(), assembly).unwrap();
    assert_eq!(bodies(&updated), [3, 3]);
}

#[test]
fn a_kept_version_builds_after_its_part_is_deleted() {
    let (mut f, part, assembly) = two_versions();
    delete_document(&mut f, part);

    let built = assembled(&f, assembly);
    assert_eq!(bodies(&built.model), [1]);
    let following = (Uuid::from_u128(FOLLOWING), SourceError::Missing);
    assert_eq!(built.instance_errors, [following]);
}

#[test]
fn a_kept_assembly_holds_its_parts_as_they_were() {
    let (mut f, part, inner) = two_versions();
    let outer = f.assembly();
    f.place(outer, KEPT, inner, 0.0);
    keep(&mut f, outer, KEPT);
    f.cube(part, 10.0, 5);
    keep(&mut f, inner, KEPT);

    let cache = ModelCache::new(modules::kinds());
    let built = cache.built(&f.view(), outer).unwrap();
    assert_eq!(bodies(&built.occurrences[0].source), [1, 2]);
    assert_eq!(bodies(&cache.built(&f.view(), inner).unwrap()), [3, 3]);
}

#[test]
fn a_version_that_is_not_in_the_project_says_so_on_its_row() {
    let (mut f, part, assembly) = two_versions();
    let mut key: LogKey = f.project().heads()[0];
    key.lamport += 1000;
    let unknown = TakenHistory {
        branch: f.project().current_branch(),
        taken: vec![key],
    };
    set_kept(&mut f, assembly, KEPT, Some(unknown));
    let built = assembled(&f, assembly);
    let error = (Uuid::from_u128(KEPT), SourceError::MissingVersion);
    assert_eq!(built.instance_errors, [error]);

    delete_document(&mut f, part);
    let missing = [KEPT, FOLLOWING].map(|id| (Uuid::from_u128(id), SourceError::Missing));
    let built = assembled(&f, assembly);
    assert_eq!(built.instance_errors, missing, "nothing is left to follow");
}

/// The flat face of `part` as it is now whose center lies at `center`.
fn face_at(f: &Fixture, part: DataId, center: [f64; 3]) -> TopoRef {
    let built = ModelCache::new(modules::kinds())
        .built(&f.view(), part)
        .unwrap();
    let mut faces = built.shape.faces().map(|f| Shape::from_face(&f));
    let face = faces
        .find(|face| {
            let c = face.as_face().unwrap().centroid().unwrap();
            let off = [c.x() - center[0], c.y() - center[1], c.z() - center[2]];
            off.iter().all(|d| d.abs() < 1e-9)
        })
        .expect("the part has a face there");
    TopoRef {
        name: built.names.name_of(&face).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&face),
        adjacency: Vec::new(),
    }
}

#[test]
fn a_joint_on_a_face_the_update_lost_says_so() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 5.0, 3);
    let assembly = f.assembly();
    f.place(assembly, FOLLOWING, part, 0.0);
    f.place(assembly, KEPT, part, 20.0);
    let snap = |f: &Fixture, id, center| {
        let at = SnapGeometry::FaceCenter(face_at(f, part, center));
        Some(Box::new(Snap::new(Uuid::from_u128(id), at, None)))
    };
    let joint = Joint {
        id: Uuid::from_u128(9),
        first: snap(&f, KEPT, [5.5, 0.5, 0.0]),
        second: snap(&f, FOLLOWING, [0.5, 0.5, 1.0]),
        ..Joint::default()
    };
    f.change(assembly, AssemblyTransaction::AddJoint(joint));
    keep(&mut f, assembly, KEPT);
    for step in [4, 3] {
        let delete = Delete {
            id: Uuid::from_u128(step),
            name: String::new(),
        };
        f.modeling(part, ModelingTransaction::Delete(delete));
    }
    assert_eq!(assembled(&f, assembly).joint_errors, []);

    keep(&mut f, assembly, KEPT);
    let gone = JointError::Snap(SnapError::FaceGone);
    let built = assembled(&f, assembly);
    assert_eq!(built.joint_errors, [(Uuid::from_u128(9), gone)]);
    assert_eq!(built.instance_errors, []);
}

#[test]
fn an_assembly_keeping_a_part_does_not_use_the_part_as_it_is_now() {
    let (mut f, part, assembly) = two_versions();
    assert!(f.view().users(part).contains(&assembly));
    keep(&mut f, assembly, FOLLOWING);
    let view = f.view();
    assert!(view.users(part).is_empty());
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    assert_eq!(data.persistent.next_number(part), 2);
}
