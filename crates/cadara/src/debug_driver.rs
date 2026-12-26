//! File-driven UI automation for debugging, active only when the
//! `CADARA_DEBUG_DRIVER` environment variable names a command file. Native
//! builds with debug assertions or the `debug-driver` feature compile it.
//!
//! Each tick the file is read, deleted, and its lines executed. Viewport
//! lines inject synthetic mouse events through the real event path, `ui*`
//! lines replay mouse, wheel and finger events into the widget tree; `msg`
//! lines dispatch application messages by name; `shot` writes the window
//! as raw RGBA (`width: u32le, height: u32le, pixels`).

use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::state::{DriverSketchPoint, ModelingViewportState};
use std::collections::VecDeque;
use std::path::PathBuf;

pub struct DebugDriver {
    command_file: PathBuf,
    /// Lines of the last command file still waiting to run.
    pub pending: VecDeque<String>,
    /// Last synthetic cursor position, in window coordinates.
    pub cursor: iced::Point,
    /// Queue replayed into the whole widget tree (`ui*` commands).
    pub ui: UiInjector,
    /// Where each synthetic finger touches, by id.
    pub fingers: std::collections::HashMap<u64, iced::Point>,
    /// When the next line started waiting for background builds to land.
    pub build_wait: Option<iced::time::Instant>,
    /// How many frames the view had drawn when the next line started waiting.
    pub wait_frames: Option<u64>,
    /// The size the last `resize` asked for and when, until the window has it.
    pub resizing: Option<(iced::Size, iced::time::Instant)>,
    /// Whether the next line saw something still run, so what landed gets a tick to show.
    pub landing: bool,
    /// Ticks the pending lines still wait after a `tick` line.
    pub skip_ticks: u32,
    /// The path of the shot being taken, which later lines wait for.
    pub shot: Option<String>,
}

impl DebugDriver {
    pub fn from_env() -> Option<Self> {
        let path = std::env::var("CADARA_DEBUG_DRIVER").ok()?;
        icara::system_keyboard::install(DebugKeyboard);
        workspace_kit::export::slicer::stand_in(None);
        #[cfg(target_os = "macos")]
        keep_awake();
        Some(Self {
            command_file: path.into(),
            pending: VecDeque::new(),
            cursor: iced::Point::ORIGIN,
            ui: UiInjector::default(),
            fingers: std::collections::HashMap::new(),
            build_wait: None,
            wait_frames: None,
            resizing: None,
            landing: false,
            skip_ticks: 0,
            shot: None,
        })
    }

    /// Ticks every 20 ms while lines wait, else only once the command file exists.
    pub fn subscription(&self) -> iced::Subscription<crate::Message> {
        let every = iced::time::every(iced::time::Duration::from_millis(20));
        if self.pending.is_empty() {
            every
                .with(self.command_file.clone())
                .filter_map(|(file, _)| file.exists().then_some(crate::Message::DebugTick))
        } else {
            every.map(|_| crate::Message::DebugTick)
        }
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

/// Opts out of App Nap and timer coalescing, which delay the command file polls
/// and screenshots of an idle app whose window is hidden.
#[cfg(target_os = "macos")]
fn keep_awake() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep
            | NSActivityOptions::LatencyCritical,
        &NSString::from_str("CADARA_DEBUG_DRIVER automation"),
    );
    // The activity ends when its token is released, so it is kept for the process lifetime.
    std::mem::forget(activity);
}

/// The world point of `point` in the sketch `viewport` edits.
pub fn sketch_world(viewport: &viewport::Viewport, point: Point2D) -> Result<[f64; 3], String> {
    let frame = viewport
        .state
        .plugin_state::<ModelingViewportState>()
        .and_then(|s| s.view.last_sketch_frame.clone())
        .ok_or("no sketch is being edited")?;
    let world = frame.origin + frame.x_axis * point.x + frame.y_axis * point.y;
    Ok([world.x, world.y, world.z])
}

/// Where the world point `world` lies in the window through the camera of `viewport`.
pub fn on_screen(viewport: &viewport::Viewport, world: [f64; 3]) -> Result<iced::Point, String> {
    let state = viewport
        .state
        .plugin_state::<ModelingViewportState>()
        .ok_or("the view has not drawn yet")?;
    state
        .view
        .camera
        .world_to_screen(world, viewport.bounds())
        .ok_or_else(|| "the point lies outside the camera's depth range".into())
}

/// Lets the next pointer event at `at` stand for the exact sketch point `exact`, or for the pixel without it.
pub fn aim(viewport: &viewport::Viewport, at: iced::Point, exact: Option<Point2D>) {
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| {
            s.tools.driver_sketch_point =
                exact
                    .zip(s.view.last_active_sketch)
                    .map(|(point, sketch)| DriverSketchPoint {
                        at,
                        point,
                        camera: s.view.camera.clone(),
                        sketch,
                    });
        });
}

/// Writes a screenshot as a PNG recording `info` and its scale when `path` ends in `.png`,
/// else as raw RGBA with a tiny dimensions header.
pub fn write_screenshot(shot: &iced::window::Screenshot, path: &str, info: shots::Info) {
    let written = if std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        shots::Shot {
            width: shot.size.width,
            height: shot.size.height,
            rgba: shot.rgba.to_vec(),
            info: shots::Info {
                scale: Some(shot.scale_factor),
                ..info
            },
        }
        .write_png(std::path::Path::new(path))
        .map_err(|e| e.to_string())
    } else {
        let mut out = Vec::with_capacity(shot.rgba.len() + 8);
        out.extend_from_slice(&shot.size.width.to_le_bytes());
        out.extend_from_slice(&shot.size.height.to_le_bytes());
        out.extend_from_slice(&shot.rgba);
        std::fs::write(path, out).map_err(|e| e.to_string())
    };
    if let Err(e) = written {
        log::error!("debug screenshot write failed: {e}");
    }
}

/// The key `name` names: a named key like `Enter`, else the character itself.
pub fn key_named(name: &str) -> iced::keyboard::Key {
    use iced::keyboard::{key::Named, Key};
    match name {
        "Escape" => Key::Named(Named::Escape),
        "Delete" => Key::Named(Named::Delete),
        "Backspace" => Key::Named(Named::Backspace),
        "Enter" => Key::Named(Named::Enter),
        "Tab" => Key::Named(Named::Tab),
        "ArrowUp" => Key::Named(Named::ArrowUp),
        "ArrowDown" => Key::Named(Named::ArrowDown),
        "ArrowLeft" => Key::Named(Named::ArrowLeft),
        "ArrowRight" => Key::Named(Named::ArrowRight),
        "Home" => Key::Named(Named::Home),
        "End" => Key::Named(Named::End),
        "Space" => Key::Named(Named::Space),
        "F2" => Key::Named(Named::F2),
        "F6" => Key::Named(Named::F6),
        "F10" => Key::Named(Named::F10),
        "Menu" => Key::Named(Named::ContextMenu),
        c => Key::Character(c.into()),
    }
}

/// A key press wrapped in modifier changes, since widgets track modifiers from those.
pub fn key_press<'a>(
    name: &str,
    modifier_names: impl Iterator<Item = &'a str>,
) -> [iced::Event; 3] {
    use iced::keyboard::{key, Key, Modifiers};
    let key = key_named(name);
    let modifiers = modifier_names.fold(Modifiers::empty(), |m, part| match part {
        "cmd" => m | Modifiers::LOGO,
        "ctrl" => m | Modifiers::CTRL,
        "shift" => m | Modifiers::SHIFT,
        "alt" => m | Modifiers::ALT,
        _ => m,
    });
    let text = match &key {
        Key::Character(c) if !modifiers.command() => Some(c.clone()),
        Key::Named(key::Named::Space) if !modifiers.command() => Some(" ".into()),
        _ => None,
    };
    [
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: iced::keyboard::Location::Standard,
            modifiers,
            text,
            repeat: false,
        }),
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::empty())),
    ]
}

use std::sync::{Arc, Mutex};

/// A synthetic event and the UI-level cursor it was queued at.
pub type Queued = (iced::Event, Option<iced::Point>);

/// The control with the keyboard's ring as `dump` logs it, like `"Flip" in Dialog`.
pub fn ring() -> String {
    icara::focus::shown().map_or_else(
        || "none".into(),
        |ring| format!("{:?} in {:?}", ring.name, ring.area),
    )
}

/// Synthetic events waiting to be replayed into the whole widget tree,
/// each with the UI-level cursor it was queued at. Once set, the synthetic
/// cursor also stands in for the real one, so hover states and tooltips
/// show in shots.
#[derive(Clone, Default)]
pub struct UiInjector {
    pub queue: Arc<Mutex<Vec<Queued>>>,
    pub cursor: Arc<Mutex<Option<iced::Point>>>,
    /// The window to capture with its next frame and since when, `None` once it draws that frame.
    pub capture: Arc<Mutex<Option<(iced::window::Id, iced::time::Instant)>>>,
}

impl UiInjector {
    pub fn push(&self, event: iced::Event) {
        let cursor = *self.cursor.lock().unwrap();
        self.queue.lock().unwrap().push((event, cursor));
    }

    fn cursor_or(&self, real: iced::advanced::mouse::Cursor) -> iced::advanced::mouse::Cursor {
        self.cursor
            .lock()
            .unwrap()
            .map_or(real, iced::advanced::mouse::Cursor::Available)
    }
}

/// Wraps the application root and replays queued synthetic events into it
/// with the injector's cursor, so the debug driver can click real widgets.
/// Each replayed event then goes to every `listeners` entry with its capture
/// status, like the runtime hands events to subscriptions. The frame drawn for a shot sends
/// `capture`.
pub fn inject<'a, Message: 'a>(
    content: impl Into<iced::Element<'a, Message>>,
    injector: UiInjector,
    capture: fn(iced::window::Id) -> Message,
    listeners: &'a [fn(&iced::Event, iced::event::Status) -> Option<Message>],
) -> iced::Element<'a, Message> {
    iced::Element::new(Inject {
        content: content.into(),
        injector,
        capture,
        listeners,
    })
}

struct Inject<'a, Message> {
    content: iced::Element<'a, Message>,
    injector: UiInjector,
    capture: fn(iced::window::Id) -> Message,
    listeners: &'a [fn(&iced::Event, iced::event::Status) -> Option<Message>],
}

impl<Message> Inject<'_, Message> {
    /// Hands `event` to the overlays first (a floating list, a menu), as the runtime does, and
    /// returns the cursor the widgets below them see: none while it rests on an overlay.
    #[allow(clippy::too_many_arguments)]
    fn replay_overlay(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::advanced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) -> iced::advanced::mouse::Cursor {
        let Some(overlay) = self.content.as_widget_mut().overlay(
            tree,
            layout,
            renderer,
            viewport,
            iced::Vector::ZERO,
        ) else {
            return cursor;
        };
        let mut overlay = iced::advanced::overlay::Nested::new(overlay);
        let node = overlay.layout(renderer, layout.bounds().size());
        let at = iced::advanced::Layout::new(&node);
        overlay.update(event, at, cursor, renderer, clipboard, shell);
        let over = cursor.position().is_some_and(|position| {
            overlay.mouse_interaction(
                at,
                iced::advanced::mouse::Cursor::Available(position),
                renderer,
            ) != iced::advanced::mouse::Interaction::None
        });
        if over {
            iced::advanced::mouse::Cursor::Unavailable
        } else {
            cursor
        }
    }
}

impl<Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for Inject<'_, Message> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::advanced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let cursor = self.injector.cursor_or(cursor);
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::advanced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) {
        // A window action sent while a frame is drawn runs right after it, before the next update.
        // The renderer drops texts the page changed since the frame, so a later capture lacks them.
        if let iced::Event::Window(iced::window::Event::RedrawRequested(_)) = event {
            let window = self.injector.capture.lock().unwrap().take();
            if let Some((window, _)) = window {
                shell.publish((self.capture)(window));
            }
        }
        let cursor = self.injector.cursor_or(cursor);
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let queued = std::mem::take(&mut *self.injector.queue.lock().unwrap());
        if queued.is_empty() {
            return;
        }
        for (synthetic, at) in &queued {
            let synthetic_cursor = at.map_or(
                iced::advanced::mouse::Cursor::Unavailable,
                iced::advanced::mouse::Cursor::Available,
            );
            // A fresh shell per event: the real event's captured flag (or a
            // previous synthetic one's) must not swallow the replay.
            let mut messages = Vec::new();
            let mut local = iced::advanced::Shell::new(&mut messages);
            let base_cursor = self.replay_overlay(
                tree,
                synthetic,
                layout,
                synthetic_cursor,
                renderer,
                clipboard,
                &mut local,
                viewport,
            );
            if !local.is_event_captured() {
                self.content.as_widget_mut().update(
                    tree,
                    synthetic,
                    layout,
                    base_cursor,
                    renderer,
                    clipboard,
                    &mut local,
                    viewport,
                );
            }
            let status = local.event_status();
            for message in self.listeners.iter().filter_map(|l| l(synthetic, status)) {
                local.publish(message);
            }
            shell.merge(local, std::convert::identity);
        }
        shell.request_redraw();
    }

    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::advanced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::advanced::mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

thread_local! {
    static KEYBOARD_EDIT: std::cell::RefCell<Option<icara::system_keyboard::Edit>> =
        const { std::cell::RefCell::new(None) };
    static KEYBOARD_SHOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The system keyboard of debug sessions: it logs what fields ask of it at
/// ERROR level and makes the edits of `msg kbtype:` and `msg kbdismiss`.
pub struct DebugKeyboard;

impl DebugKeyboard {
    /// Types `value` as the field's whole text, with the caret at its end.
    pub fn type_text(value: String) {
        if !KEYBOARD_SHOWN.get() {
            log::error!("debug keyboard: no field has the keyboard");
            return;
        }
        KEYBOARD_EDIT.with(|edit| {
            *edit.borrow_mut() = Some(icara::system_keyboard::Edit::Text {
                selection: value.len()..value.len(),
                value,
                typed: true,
            });
        });
    }

    pub fn dismiss() {
        if !KEYBOARD_SHOWN.get() {
            log::error!("debug keyboard: no field has the keyboard");
            return;
        }
        KEYBOARD_EDIT
            .with(|edit| *edit.borrow_mut() = Some(icara::system_keyboard::Edit::Dismissed));
    }
}

impl icara::system_keyboard::Keyboard for DebugKeyboard {
    fn prepare(&self, bounds: Option<iced::Rectangle>) {
        log::error!("debug keyboard: prepare {bounds:?}");
    }

    fn expect(&self) {
        log::error!("debug keyboard: expect");
    }

    fn show(&self, bounds: iced::Rectangle) {
        KEYBOARD_SHOWN.set(true);
        KEYBOARD_EDIT.with(|edit| edit.borrow_mut().take());
        log::error!(
            "debug keyboard: show {} {} {} {}",
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height
        );
    }

    fn sync(&self, value: &str, selection: std::ops::Range<usize>) {
        log::error!("debug keyboard: sync {value:?} {selection:?}");
    }

    fn hide(&self) {
        KEYBOARD_SHOWN.set(false);
        KEYBOARD_EDIT.with(|edit| edit.borrow_mut().take());
        log::error!("debug keyboard: hide");
    }

    fn take(&self) -> Option<icara::system_keyboard::Edit> {
        KEYBOARD_EDIT.with(|edit| edit.borrow_mut().take())
    }
}
