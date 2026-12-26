//! The view from before the on-screen keyboard made the window lower, which comes back with the
//! room the keyboard gives back.

use super::camera::Camera;
use super::navigation::frame_if_covered;
use super::sketch_follow::{follow, SketchFollow};
use super::state::{FitIfCovered, ModelingViewportState};
use iced::time::Instant;
use modeling_module::operation::sketch::Sketch;
use uuid::Uuid;

/// The view before the on-screen keyboard came up, kept until the user moves the view.
#[derive(Debug, Clone, PartialEq)]
pub struct BeforeKeyboard {
    camera: Camera,
    framed_zoom: Option<f32>,
    framed_camera: Option<Camera>,
    framed_free: Option<iced::Rectangle>,
    framed_size: iced::Size,
    before_resize: Option<(Camera, iced::Size)>,
    /// Where framing left the view since. Another view is one the user chose.
    left: Camera,
    /// The first typed change of a sketch the view followed since.
    pub(super) follow: Option<SketchFollow>,
}

impl ModelingViewportState {
    /// Where the camera is or is going.
    fn aimed(&self) -> &Camera {
        let moving = self.view.view_animation.as_ref();
        moving.map_or(&self.view.camera, |animation| animation.end())
    }

    /// Whether both cameras show the same view.
    fn shows_same(&self, a: &Camera, b: &Camera) -> bool {
        a.is_orthographic() == b.is_orthographic() && self.view_of(a).same_as(&self.view_of(b))
    }

    /// Keeps the view, which the on-screen keyboard just gave less height.
    pub fn keyboard_opened(&mut self) {
        let camera = self.aimed().clone();
        self.inbox.keyboard_closed = None;
        self.view.before_keyboard = Some(BeforeKeyboard {
            left: camera.clone(),
            camera,
            framed_zoom: self.view.framed_zoom,
            framed_camera: self.view.framed_camera.clone(),
            framed_free: self.view.framed_free,
            framed_size: self.view.framed_size,
            before_resize: self.view.before_resize.clone(),
            follow: None,
        });
    }

    /// Whether the next frame may bring the view from before the keyboard back.
    #[must_use]
    pub fn returns_from_keyboard(&self) -> bool {
        self.inbox.keyboard_closed.is_some() && self.inbox.fit_if_covered.is_none()
    }

    /// Drops the kept view once something other than framing moved the camera.
    pub(super) fn forget_moved_view(&mut self) {
        let kept = self.view.before_keyboard.as_ref();
        if kept.is_some_and(|kept| !self.shows_same(&kept.left, self.aimed())) {
            self.view.before_keyboard = None;
        }
    }

    /// Notes where framing left the view, so [`Self::forget_moved_view`] tells it from a view the user chose.
    pub(super) fn note_left_view(&mut self) {
        if self.view.before_keyboard.is_some() {
            let left = self.aimed().clone();
            if let Some(kept) = &mut self.view.before_keyboard {
                kept.left = left;
            }
        }
    }
}

/// Goes back to the view from before the on-screen keyboard once that closed, if framing moved it
/// since and the user did not, then brings what was typed meanwhile into the room there is now.
pub(super) fn after_keyboard(
    state: &mut ModelingViewportState,
    active: Option<(Uuid, &Sketch)>,
    settled: bool,
    [points, changed]: [&[glam::Vec3]; 2],
    bounds: iced::Rectangle,
    now: Instant,
) {
    if state.inbox.keyboard_closed.is_none() {
        return;
    }
    // What was typed last may still move the view for the keyboard.
    if state.view.before_keyboard.is_some()
        && (!settled
            || state.view.view_animation.is_some()
            || state.view.sketch_follow.is_some()
            || state.inbox.fit_if_covered.is_some()
            || state.view.recognizer.holding())
    {
        return;
    }
    let covers = state.inbox.keyboard_closed.take();
    let Some((covers, kept)) = covers.zip(state.view.before_keyboard.take()) else {
        return;
    };
    let from = state.view.camera.clone();
    if state.shows_same(&kept.camera, &from) {
        return;
    }
    let view = &mut *state.view;
    view.camera = Camera {
        aspect: from.aspect,
        ..kept.camera
    };
    view.framed_zoom = kept.framed_zoom;
    view.framed_camera = kept.framed_camera;
    view.framed_free = kept.framed_free;
    view.framed_size = kept.framed_size;
    view.before_resize = kept.before_resize;
    view.camera.clip_to(view.scene_bounds);
    if view.last_active_sketch.is_some() {
        if let Some(typed) = kept.follow {
            view.sketch_follow = Some(typed);
            let frame = iced::Event::Window(iced::window::Event::RedrawRequested(now));
            follow(state, active, &frame, bounds, now);
            state.view.sketch_follow = None;
        }
    } else {
        let request = FitIfCovered {
            covers,
            zoom_out: true,
            pan_first: true,
            changed: true,
            ..FitIfCovered::default()
        };
        frame_if_covered(state, &request, points, changed, bounds);
    }
    if let Some(moved) = state.view.view_animation.take() {
        state.view.camera = moved.end().clone();
    }
    state.view.restored = None;
    state.animate_to(from);
}
