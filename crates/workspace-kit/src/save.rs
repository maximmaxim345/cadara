//! A finished file, written where the user says or downloaded in a browser.

use crate::words;

/// Why a finished file reached nobody.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("{}", words::kit_save_failed(.0))]
    Write(#[from] std::io::Error),
    #[cfg(target_arch = "wasm32")]
    #[error(transparent)]
    Download(#[from] crate::ui::download::DownloadError),
}

/// Asks where to save `bytes`, a file of the `kind` called `stem` with this `extension`, and writes
/// them there, or downloads them in a browser. Returns the name of the file, `None` when the user
/// saved none.
///
/// # Errors
/// Returns [`SaveError`] when the file can't be written.
pub fn save(
    stem: &str,
    (kind, extension): (&str, &str),
    bytes: &[u8],
) -> Result<Option<String>, SaveError> {
    let name = format!("{stem}.{extension}");
    #[cfg(not(target_arch = "wasm32"))]
    {
        let asked = rfd::FileDialog::new()
            .add_filter(kind, &[extension])
            .set_file_name(&name)
            .save_file();
        let Some(path) = asked else {
            return Ok(None);
        };
        write(&path, bytes).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = kind;
        crate::ui::download::offer(&name, bytes)?;
        Ok(Some(name))
    }
}

/// Writes `bytes` to `path`, returning the name of the file. An older file there stays whole until
/// the new one is on the disk.
///
/// # Errors
/// Returns [`SaveError`] when the file can't be written.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(path: &std::path::Path, bytes: &[u8]) -> Result<String, SaveError> {
    crate::export::files::put(path, bytes)?;
    let name = path.file_name().unwrap_or_default();
    Ok(name.to_string_lossy().into_owned())
}
