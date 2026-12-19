//! The display choices of a tab. Only the renderer writes its progress.

use iced::futures::channel::mpsc;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Finish {
    #[default]
    Satin,
    Aluminium,
    Brass,
    Plastic,
}

impl Finish {
    #[must_use]
    pub(crate) const fn look(self) -> scene::Look {
        let (base_color, base_metalness, specular_roughness) = match self {
            Self::Satin => ([0.42, 0.49, 0.58], 0.70, 0.30),
            Self::Aluminium => ([0.91, 0.92, 0.92], 1.0, 0.23),
            Self::Brass => ([0.91, 0.59, 0.23], 1.0, 0.25),
            Self::Plastic => ([0.055, 0.23, 0.44], 0.0, 0.3),
        };
        scene::Look {
            base_color,
            base_metalness,
            specular_roughness,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Appearance {
    pub ray_traced: bool,
    pub finish: Finish,
    pub guides: bool,
    /// Ground shadows and a neutral backdrop, suspended during sketching.
    pub studio: bool,
    progress: Progress,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            ray_traced: false,
            finish: Finish::default(),
            guides: false,
            studio: true,
            progress: Progress::default(),
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Progress(Arc<Mutex<RenderStatus>>);

// A new sample never changes what the user asked the view to draw.
impl PartialEq for Progress {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderStatus {
    #[default]
    Modeling,
    Unsupported,
    TooLarge,
    /// Ray traced is chosen, but the view shows no faces.
    Empty,
    Preparing,
    Tracing {
        backend: &'static str,
        samples: u32,
        size: [u32; 2],
        refining: bool,
    },
}

impl Appearance {
    #[must_use]
    pub fn status(&self) -> RenderStatus {
        *self
            .progress
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn set_status(&self, status: RenderStatus) {
        *self
            .progress
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    #[must_use]
    pub(super) fn show_guides(&self) -> bool {
        !self.ray_traced || self.guides || !matches!(self.status(), RenderStatus::Tracing { .. })
    }
}

static FRAMES: Mutex<Option<mpsc::Sender<()>>> = Mutex::new(None);

/// Requests another frame only while the surface has more work.
pub fn frames() -> iced::Subscription<()> {
    iced::Subscription::run(|| {
        let (request, frames) = mpsc::channel(0);
        *FRAMES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(request);
        frames
    })
}

pub(super) fn refine() {
    if let Some(request) = FRAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        let _ = request.try_send(());
    }
}
