use std::ops::{Deref, DerefMut};

/// Zeroed memory for pixels that goes back to the system once dropped. The allocator of macOS
/// keeps freed blocks of any size, so an app stays as large as the images it once decoded.
#[derive(Debug)]
pub(in super::super) struct Buffer(
    #[cfg(not(target_arch = "wasm32"))] memmap2::MmapMut,
    #[cfg(target_arch = "wasm32")] Vec<u8>,
);

impl Buffer {
    /// Panics where an allocation would abort.
    pub(super) fn new(len: usize) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return Self(memmap2::MmapMut::map_anon(len).expect("the system has memory left"));
        #[cfg(target_arch = "wasm32")]
        return Self(vec![0; len]);
    }
}

impl From<&[u8]> for Buffer {
    fn from(bytes: &[u8]) -> Self {
        let mut buffer = Self::new(bytes.len());
        buffer.copy_from_slice(bytes);
        buffer
    }
}

#[cfg(target_arch = "wasm32")]
impl From<Vec<u8>> for Buffer {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl Deref for Buffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}
