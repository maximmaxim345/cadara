//! No weaker transport fallback on systems without a verified local peer boundary.

use std::{io, path::Path};

use serde_json::Value;
use uuid::Uuid;

use super::{Channel, Request};

/// No listener can be constructed on this platform.
pub enum Listener {}

impl Listener {
    /// # Errors
    /// The platform has no supported local transport.
    pub fn start() -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// # Errors
    /// The platform has no supported local transport.
    pub fn start_in(_: &Path) -> io::Result<Self> {
        Self::start()
    }

    pub fn poll(&mut self) -> Vec<Request> {
        match *self {}
    }

    #[must_use]
    pub const fn channels(&self) -> Vec<Channel> {
        match *self {}
    }

    #[must_use]
    pub const fn is_live(&self, _: Uuid) -> bool {
        match *self {}
    }

    #[must_use]
    pub const fn sending(&self, _: Uuid) -> bool {
        match *self {}
    }

    pub fn stop(&mut self, _: Uuid) {
        match *self {}
    }

    pub fn respond(&mut self, _: Uuid, _: Value) -> bool {
        match *self {}
    }
}

/// No helper connection can be constructed on this platform.
#[derive(Clone)]
pub enum Client {}

impl Client {
    /// # Errors
    /// The platform has no supported local transport.
    pub async fn connect() -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// # Errors
    /// The platform has no supported local transport.
    pub async fn connect_in(_: &Path) -> io::Result<Self> {
        Self::connect().await
    }

    #[must_use]
    pub const fn label(&self) -> &str {
        match *self {}
    }

    /// # Errors
    /// The platform has no supported local transport.
    pub async fn request(&self, _: Value) -> io::Result<Value> {
        match *self {}
    }

    pub async fn closed(&self) {
        match *self {}
    }

    pub const fn stop(&self) {
        match *self {}
    }
}
