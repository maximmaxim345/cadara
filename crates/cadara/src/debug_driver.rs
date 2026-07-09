//! File-driven UI automation for debugging, active only when the
//! `CADARA_DEBUG_DRIVER` environment variable names a command file.
//!
//! Each tick the file is read, deleted, and its lines executed. Viewport
//! lines inject synthetic mouse events through the real event path; `msg`
//! lines dispatch application messages by name; `shot` writes the window
//! as raw RGBA (`width: u32le, height: u32le, pixels`).

use std::path::PathBuf;

pub struct DebugDriver {
    command_file: PathBuf,
    /// Last synthetic cursor position, in window coordinates.
    pub cursor: iced::Point,
}

impl DebugDriver {
    pub fn from_env() -> Option<Self> {
        std::env::var("CADARA_DEBUG_DRIVER").ok().map(|p| Self {
            command_file: p.into(),
            cursor: iced::Point::ORIGIN,
        })
    }

    /// Reads and deletes the command file, returning its lines.
    pub fn poll(&self) -> Vec<String> {
        let Ok(contents) = std::fs::read_to_string(&self.command_file) else {
            return Vec::new();
        };
        let _ = std::fs::remove_file(&self.command_file);
        contents
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    }
}

/// Writes a screenshot as raw RGBA with a tiny dimensions header.
pub fn write_raw_screenshot(shot: &iced::window::Screenshot, path: &str) {
    let mut out = Vec::with_capacity(shot.rgba.len() + 8);
    out.extend_from_slice(&shot.size.width.to_le_bytes());
    out.extend_from_slice(&shot.size.height.to_le_bytes());
    out.extend_from_slice(&shot.rgba);
    if let Err(e) = std::fs::write(path, out) {
        log::error!("debug screenshot write failed: {e}");
    }
}
