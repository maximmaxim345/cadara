//! Whether the app runs in the sandbox of its Flatpak, where some of the system is out of reach.

/// Whether the app came as a Flatpak. Flatpak puts the file it goes by into every sandbox.
#[cfg(target_os = "linux")]
#[must_use]
pub fn flatpak() -> bool {
    static FLATPAK: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::path::Path::new("/.flatpak-info").exists());
    *FLATPAK
}

/// Whether the app came as a Flatpak, which only Linux has.
#[cfg(not(target_os = "linux"))]
#[must_use]
pub const fn flatpak() -> bool {
    false
}

/// Where the app puts a file that another program opens. The sandbox of a Flatpak has temporary
/// folders of its own, which no program outside sees, but for this one.
#[must_use]
pub fn temporary_folder() -> std::path::PathBuf {
    let shared = || {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        let app = std::env::var_os("FLATPAK_ID")?;
        Some(std::path::Path::new(&runtime).join("app").join(app))
    };
    (flatpak().then(shared).flatten()).unwrap_or_else(std::env::temp_dir)
}
