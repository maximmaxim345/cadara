//! The stores are shared by every thread of the app, so they are `Send + Sync`.

const fn shared<T: Send + Sync + ?Sized>() {}

#[test]
fn stores_are_send_and_sync() {
    shared::<dyn storage::fs::Store>();
    shared::<storage::fs::MemoryStore>();
    shared::<storage::fs::FolderId>();
    #[cfg(not(target_arch = "wasm32"))]
    shared::<storage::fs::DiskStore>();
    #[cfg(not(target_arch = "wasm32"))]
    shared::<storage::building::BuildNote>();
    #[cfg(target_arch = "wasm32")]
    shared::<storage::fs::BrowserStore>();
}
