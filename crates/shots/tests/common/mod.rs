#![allow(dead_code)]

use shots::{Info, Shot};
use std::path::PathBuf;

/// A `width` x `height` shot filled with `color`.
pub fn filled(width: u32, height: u32, color: [u8; 4]) -> Shot {
    Shot {
        width,
        height,
        rgba: color.repeat((width * height) as usize),
        info: Info::default(),
    }
}

/// `shot` with the pixel at `x`, `y` set to `color`.
pub fn with_pixel(mut shot: Shot, x: u32, y: u32, color: [u8; 4]) -> Shot {
    let at = ((y * shot.width + x) * 4) as usize;
    shot.rgba[at..at + 4].copy_from_slice(&color);
    shot
}

/// An empty folder of its own for `name`.
pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shots-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the temporary folder is writable");
    dir
}
