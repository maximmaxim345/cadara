//! Pure application-side UI state helpers.

#[cfg(target_arch = "wasm32")]
pub mod download;
pub mod draw_variants;
pub mod install_user;
pub mod lessons;
pub mod library;
pub mod numbers;
pub mod recovery;
pub mod thumbnail;
#[cfg(target_arch = "wasm32")]
pub mod upload;
