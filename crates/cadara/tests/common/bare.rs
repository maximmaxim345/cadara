use desktop_mcp::policy::Error;

/// `error` without the sentence of its own, which the tests of the sentences check.
pub fn bare(error: Error) -> Error {
    match error {
        Error::Input(_) => Error::Invalid,
        Error::Outdated(_) => Error::Stale,
        Error::Operation { index, source } => bare(*source).at(index),
        plain => plain,
    }
}
