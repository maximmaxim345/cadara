use std::sync::Arc;

use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::persistent_data::PersistentData;

fn model() -> SharedModel {
    SharedModel(Arc::new(PersistentData::default().build()), true)
}

#[test]
fn a_model_shown_again_keeps_its_mesh() {
    let cache = MeshCache::default();
    let shown = model();
    let first = cache.mesh(&shown);
    drop(cache.mesh(&model()));
    assert!(Arc::ptr_eq(&first, &cache.mesh(&shown)));
}

#[test]
fn another_model_is_meshed_anew() {
    let cache = MeshCache::default();
    let (before, after) = (model(), model());
    let mesh = cache.mesh(&after);
    assert!(!Arc::ptr_eq(&cache.mesh(&before), &mesh));
    assert_eq!(mesh.model.as_ref(), Some(&after));
}

#[test]
fn a_model_nothing_shows_is_let_go() {
    let cache = MeshCache::default();
    let gone = model();
    let held = Arc::downgrade(&gone.0);
    drop(cache.mesh(&gone));
    drop(gone);
    drop(cache.mesh(&model()));
    assert!(held.upgrade().is_none());
}

#[test]
fn only_the_meshes_used_last_are_kept() {
    let cache = MeshCache::default();
    let models: Vec<SharedModel> = (0..9).map(|_| model()).collect();
    let first = cache.mesh(&models[0]);
    let second = cache.mesh(&models[1]);
    for shown in &models[2..8] {
        drop(cache.mesh(shown));
    }
    drop(cache.mesh(&models[0]));
    drop(cache.mesh(&models[8]));
    assert!(Arc::ptr_eq(&first, &cache.mesh(&models[0])));
    assert!(!Arc::ptr_eq(&second, &cache.mesh(&models[1])));
}

#[test]
fn a_model_standing_in_for_a_build_keeps_its_mesh_and_takes_the_flag() {
    let cache = MeshCache::default();
    let settled = model();
    let standing_in = SharedModel(Arc::clone(&settled.0), false);
    let first = cache.mesh(&settled);
    let meanwhile = cache.mesh(&standing_in);
    assert_eq!(meanwhile.mesh.id, first.mesh.id);
    assert_eq!(meanwhile.model.as_ref(), Some(&standing_in));
    let landed = cache.mesh(&settled);
    assert_eq!(landed.mesh.id, first.mesh.id);
    assert_eq!(landed.model.as_ref(), Some(&settled));
}
