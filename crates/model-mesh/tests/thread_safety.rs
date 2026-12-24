use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::pick_index::PickIndex;
use model_mesh::rich_mesh::RichMesh;

#[test]
fn test_send_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<MeshCache>();
    assert_send_sync::<PickIndex>();
    assert_send_sync::<RichMesh>();
    assert_send_sync::<SharedModel>();
}
