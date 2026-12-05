//! What the kernel reports when it fails.

/// A kernel failure: the C++ exception's type and message, or why an algorithm gave no result.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct KernelError(String);

impl KernelError {
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl From<cxx::Exception> for KernelError {
    /// Logs the failure, since callers often keep only that the operation failed.
    fn from(exception: cxx::Exception) -> Self {
        log::warn!("A kernel operation failed: {}", exception.what());
        Self(exception.what().to_owned())
    }
}

/// The value, or `None` after logging the failure, for queries whose callers treat a failure like no answer.
pub fn logged<T>(result: Result<T, cxx::Exception>) -> Option<T> {
    result
        .map_err(|exception| log::debug!("A kernel query failed: {}", exception.what()))
        .ok()
}
