//! Debug driver command handling.

use crate::copy_to_project::CopyMessage;
use crate::debug_driver;
use crate::explorer::ExplorerMessage;
use crate::home::HomeMessage;
use crate::project_io::FileMessage;
use crate::search::SearchMessage;
use crate::settings::SettingsMessage;
use crate::step_dialog::StepImportMessage;
use crate::step_import::Place;
use crate::tabs::TabMessage;
use crate::title::TitleMessage;
use crate::tool_search::ToolSearchMessage;
use crate::{App, Message};
use modeling_module::expression::LengthUnit;
use modeling_module::operation::sketch::Point2D;
use modeling_workspace::viewport::appearance::RenderStatus;
use modeling_workspace::viewport::navigation::{view_cube, PivotKind};
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace_kit::kinds::Kind;

/// How long `shot`, `dump`, `meshdump` and lines at model coordinates wait for background builds to land.
const BUILD_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// How long the lines after a `shot` wait for the window to begin its frame.
const SHOT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// How long `wait` waits without a limit of its own.
const WAIT_DEFAULT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long lines wait for a `resize` to arrive, which a system may refuse or change.
const RESIZE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
/// What the view waits for while a background output of its scene graph is computed.
pub const VIEW_WAITS: &str = "the view's mesh or another background output";

/// What a line waits for before it runs.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a line waits for each of them or not"
)]
struct LineWait {
    /// How long it waits at most.
    limit: std::time::Duration,
    /// Whether it also waits for the camera to stand still.
    camera: bool,
    /// Whether it also waits for a ray traced view to finish refining.
    refined: bool,
    /// Whether it also waits for the view to know the plane of the sketch being edited.
    sketch: bool,
    /// Whether it also waits for exports, which a line looking at the app shows running.
    export: bool,
}

/// What `line` waits for, `None` for lines that run at once.
fn line_wait(line: &str) -> Option<LineWait> {
    let mut words = line.split_whitespace();
    let builds = |camera, sketch| LineWait {
        limit: BUILD_WAIT,
        camera,
        refined: false,
        sketch,
        export: false,
    };
    match words.next()? {
        "shot" | "dump" | "meshdump" | "timing" => Some(builds(false, false)),
        "where" => Some(builds(true, words.next() == Some("sketch"))),
        "wait" => Some(LineWait {
            limit: words
                .next()
                .and_then(|s| std::time::Duration::try_from_secs_f64(s.parse().ok()?).ok())
                .unwrap_or(WAIT_DEFAULT),
            camera: true,
            refined: true,
            sketch: false,
            export: true,
        }),
        "move" | "press" | "release" | "rpress" | "rrelease" | "click" => match words.next() {
            Some("sketch") => Some(builds(true, true)),
            Some("world") => Some(builds(true, false)),
            _ => None,
        },
        _ => None,
    }
}

impl App {
    /// Executes pending debug automation, returning its follow-up tasks.
    pub(crate) fn run_debug_commands(&mut self) -> iced::Task<Message> {
        let Some(mut driver) = self.debug.take() else {
            return iced::Task::none();
        };
        if driver.skip_ticks > 0 {
            driver.skip_ticks -= 1;
            self.debug = Some(driver);
            return iced::Task::none();
        }
        if let Some(path) = &driver.shot {
            // A frame that began is waited for however long it takes, as software renderers need seconds.
            let given_up = driver
                .ui
                .capture
                .lock()
                .unwrap()
                .take_if(|(_, aimed)| aimed.elapsed() >= SHOT_WAIT);
            if given_up.is_none() {
                self.debug = Some(driver);
                return iced::Task::none();
            }
            log::error!("debug shot: no frame was drawn for {path}");
            driver.shot = None;
        }
        if driver.pending.is_empty() {
            driver.pending = driver.poll().into();
        }
        let mut tasks = Vec::new();
        // Widget tree lines replay on the next UI event, so later lines wait for that replay.
        // Lines that look at the app wait for a tick after others, so the app has drawn their changes.
        while let Some(line) = driver.pending.front() {
            if driver.shot.is_some() {
                break;
            }
            let replays = line.starts_with("ui") || line.starts_with("key");
            let wait = line_wait(line);
            if (!replays && !driver.ui.queue.lock().unwrap().is_empty())
                || (wait.is_some() && !tasks.is_empty())
            {
                break;
            }
            // The refresh after this tick asks for the builds the lines before it need.
            let waited = match wait {
                Some(wait) => match self.settled(&mut driver, wait) {
                    None => break,
                    Some(waited) => Some((wait.limit, waited)),
                },
                None => None,
            };
            let line = driver.pending.pop_front().expect("front checked above");
            let command = line.split_whitespace().next().unwrap_or_default();
            if command == "tick" {
                let ticks: u32 = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1);
                if ticks == 0 {
                    continue;
                }
                if !driver.pending.is_empty() {
                    driver.skip_ticks = ticks - 1;
                }
                break;
            }
            match waited {
                Some((_, Ok(took))) if command == "wait" => {
                    log::error!("debug wait: settled after {:.2} s", took.as_secs_f64());
                }
                Some((limit, Err(running))) => log::error!(
                    "debug: {command} waited {:.2} s, still running: {}{}",
                    limit.as_secs_f64(),
                    running.join(", "),
                    if command == "wait" {
                        ""
                    } else {
                        ", running the line anyway"
                    }
                ),
                _ => {}
            }
            tasks.push(self.run_debug_line(&mut driver, &line));
        }
        self.debug = Some(driver);
        iced::Task::batch(tasks)
    }

    /// What still runs that the debug driver's `wait` waits for, besides exports.
    pub(crate) fn debug_busy(&self) -> Vec<String> {
        self.still_running(LineWait {
            limit: std::time::Duration::from_secs(5),
            camera: true,
            refined: false,
            sketch: false,
            export: false,
        })
    }

    /// What still runs that a waiting line waits for: background builds, files being read, measured bodies,
    /// the replay of what others wrote, thumbnails on the Projects page,
    /// the tab's stand-ins for background outputs and, as `wait` asks, a camera animation,
    /// a ray traced view refining, the plane of the sketch being edited and exports.
    fn still_running(&self, wait: LineWait) -> Vec<String> {
        let mut running = Vec::new();
        if !self.model_cache.idle() {
            let tabs: Vec<String> = self
                .tabs
                .iter()
                .filter(|tab| self.model_cache.building(tab.data))
                .map(|tab| self.tab_name(tab))
                .collect();
            running.push(if tabs.is_empty() {
                "model builds".into()
            } else {
                format!("model builds of {}", tabs.join(", "))
            });
        }
        if self.model_cache.drawing_lines() {
            running.push("the lines of a view".into());
        }
        if workspace_kit::picked_file::working() {
            running.push("a file being read or compared".into());
        }
        if !self.step_placings.is_empty() {
            running.push("a STEP file waiting for its assembly".into());
        }
        if workspace_kit::analysis::measure_computing() {
            running.push("a measurement".into());
        }
        if part_workspace::laying_flat() {
            running.push("a flat pattern".into());
        }
        if workspace_kit::analysis::interference_checking() {
            running.push("an interference check".into());
        }
        if workspace_kit::export::laying() {
            running.push("laying parts flat for Print".into());
        }
        if wait.export && workspace_kit::export::running() {
            running.push("an export".into());
        }
        if self.arriving() {
            running.push("the replay of what others wrote".into());
        }
        if modeling_workspace::viewport::reference_images::image_decoding() {
            running.push("a reference image decoding".into());
        }
        let on_projects = self.active_tab != crate::home::ActiveTab::Document;
        if on_projects && self.page_thumbnails_rendering() {
            running.push("thumbnails of the Projects page".into());
        }
        if self.reads_cards() {
            running.push("the cards of the Projects page".into());
        }
        if self.reads_history() && !self.history_manner.held {
            running.push("the history being read".into());
        }
        let review = self.shown_history().and_then(|history| history.review());
        if review.is_some_and(crate::history_mode::MergeReview::unsettled) {
            running.push("the merge review".into());
        }
        let Some(tab) = self.tab() else {
            return running;
        };
        if tab.viewport.state.pending() {
            running.push(VIEW_WAITS.into());
        }
        let state = tab.viewport.state.plugin_state::<ModelingViewportState>();
        // These move on with every frame of the view, and behind the Projects page nothing draws it.
        let drawn = !on_projects;
        let moving = state
            .as_ref()
            .is_some_and(|s| s.view.view_animation.is_some() || s.view.sketch_view_pending);
        if wait.camera && drawn && moving {
            running.push("the camera animation".into());
        }
        let refining = state.as_ref().is_some_and(|s| {
            s.view.appearance.ray_traced
                && matches!(
                    s.view.appearance.status(),
                    RenderStatus::Preparing | RenderStatus::Tracing { refining: true, .. }
                )
        });
        if wait.refined && drawn && refining {
            running.push("the ray traced view refining".into());
        }
        if wait.sketch && state.is_some_and(|s| s.view.last_sketch_frame.is_none()) {
            running.push("the view taking up the sketch plane".into());
        }
        running
    }

    /// `None` while the next line still waits, else how long it waited until nothing ran and
    /// the last thing to land had a tick to show, or what still runs after `limit`.
    fn settled(
        &self,
        driver: &mut debug_driver::DebugDriver,
        wait: LineWait,
    ) -> Option<Result<std::time::Duration, Vec<String>>> {
        let limit = wait.limit;
        // The view's frames count from the new size on.
        if let Some((size, asked)) = driver.resizing {
            let arrived = (self.screen.width - size.width).abs() < 1.0
                && (self.screen.height - size.height).abs() < 1.0;
            if !arrived && asked.elapsed() >= RESIZE_WAIT {
                log::error!("debug resize: the window kept {:?}", self.screen);
            }
            if arrived || asked.elapsed() >= RESIZE_WAIT {
                driver.resizing = None;
                driver.wait_frames = None;
            }
        }
        let since = *driver
            .build_wait
            .get_or_insert_with(iced::time::Instant::now);
        let first = *driver
            .wait_frames
            .get_or_insert_with(viewport::frame_timing::frames_drawn);
        let mut running = self.still_running(wait);
        if driver.resizing.is_some() {
            running.push("the window resizing".into());
        }
        // What the lines before start, such as a preview build or the sketch plane, shows only once the view draws.
        let drawing = self.active_tab == crate::home::ActiveTab::Document && self.tab().is_some();
        if drawing && viewport::frame_timing::frames_drawn() < first + 2 {
            running.push("the view drawing the lines before it".into());
        }
        if running.is_empty() {
            if std::mem::take(&mut driver.landing) {
                return None;
            }
            driver.build_wait = None;
            driver.wait_frames = None;
            return Some(Ok(since.elapsed()));
        }
        driver.landing = true;
        if since.elapsed() < limit {
            return None;
        }
        driver.build_wait = None;
        driver.wait_frames = None;
        driver.landing = false;
        Some(Err(running))
    }

    /// One debug automation line: synthetic viewport input, a screenshot,
    /// or an application message by name.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn run_debug_line(
        &mut self,
        driver: &mut debug_driver::DebugDriver,
        line: &str,
    ) -> iced::Task<Message> {
        use iced::mouse::{Button, Event as Mouse};
        let mut parts = line.split_whitespace();
        let inject = |app: &Self, event: Mouse, cursor: iced::Point| {
            icara::pointer::note_kind(icara::pointer::Kind::Mouse);
            if let Some(tab) = app.tab() {
                tab.viewport.inject_event(iced::Event::Mouse(event), cursor);
            }
        };
        match parts.next() {
            Some(command @ ("move" | "press" | "release" | "rpress" | "rrelease" | "click")) => {
                let words: Vec<&str> = parts.collect();
                match self.debug_pointer_target(&words) {
                    Ok(Some((at, exact))) => {
                        let named = match (exact, words.as_slice()) {
                            (Some(point), _) => Some(format!("sketch ({}, {})", point.x, point.y)),
                            (None, ["world", x, y, z]) => Some(format!("world ({x}, {y}, {z})")),
                            _ => None,
                        };
                        if let (Some(named), Some(place)) = (named, self.debug_unreachable(at)) {
                            log::error!(
                                "debug {command}: {named} at {:.2} {:.2} lies {place}",
                                at.x,
                                at.y
                            );
                        }
                        driver.cursor = at;
                        if let Some(tab) = self.tab() {
                            debug_driver::aim(&tab.viewport, at, exact);
                        }
                        inject(self, Mouse::CursorMoved { position: at }, at);
                    }
                    Ok(None) if command != "move" => {}
                    Ok(None) => {
                        log::error!("debug move: name a point as X Y, sketch X Y or world X Y Z");
                        return iced::Task::none();
                    }
                    Err(e) => {
                        log::error!("debug {command}: {e}");
                        return iced::Task::none();
                    }
                }
                let button = if matches!(command, "rpress" | "rrelease") {
                    Button::Right
                } else {
                    Button::Left
                };
                if matches!(command, "press" | "rpress" | "click") {
                    inject(self, Mouse::ButtonPressed(button), driver.cursor);
                }
                if matches!(command, "release" | "rrelease" | "click") {
                    inject(self, Mouse::ButtonReleased(button), driver.cursor);
                }
            }
            Some("where") => match self.debug_where(&parts.collect::<Vec<_>>()) {
                Ok(line) => log::error!("debug where: {line}"),
                Err(e) => log::error!("debug where: {e}"),
            },
            // `ui*` commands go into the widget tree instead of the
            // viewport, so real buttons and inputs are clickable.
            Some("uimove") => {
                let (Some(x), Some(y)) = (
                    parts.next().and_then(|v| v.parse().ok()),
                    parts.next().and_then(|v| v.parse().ok()),
                ) else {
                    return iced::Task::none();
                };
                *driver.ui.cursor.lock().unwrap() = Some(iced::Point::new(x, y));
                driver.ui.push(iced::Event::Mouse(Mouse::CursorMoved {
                    position: iced::Point::new(x, y),
                }));
            }
            Some("uipress") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)));
            }
            Some("uirelease") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonReleased(Button::Left)));
            }
            Some("uirpress") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonPressed(Button::Right)));
            }
            Some("uirrelease") => {
                driver
                    .ui
                    .push(iced::Event::Mouse(Mouse::ButtonReleased(Button::Right)));
            }
            Some("uiscroll") => {
                let y = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                driver.ui.push(iced::Event::Mouse(Mouse::WheelScrolled {
                    delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y },
                }));
            }
            Some("key") => {
                if let Some(name) = parts.next() {
                    for event in debug_driver::key_press(name, parts) {
                        driver.ui.push(event);
                    }
                }
            }
            Some("scroll") => {
                let y = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                inject(
                    self,
                    Mouse::WheelScrolled {
                        delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y },
                    },
                    driver.cursor,
                );
            }
            Some("pixelscroll") => {
                let mut values = parts.by_ref().take(2).filter_map(|v| v.parse().ok());
                let (Some(x), Some(y)) = (values.next(), values.next()) else {
                    return iced::Task::none();
                };
                let modifiers = parts.fold(iced::keyboard::Modifiers::empty(), |m, word| {
                    m | match word {
                        "ctrl" => iced::keyboard::Modifiers::CTRL,
                        "shift" => iced::keyboard::Modifiers::SHIFT,
                        _ => iced::keyboard::Modifiers::empty(),
                    }
                });
                icara::pointer::note_kind(icara::pointer::Kind::Mouse);
                if let Some(tab) = self.tab() {
                    let changed =
                        |m| iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
                    for event in [
                        changed(modifiers),
                        iced::Event::Mouse(Mouse::WheelScrolled {
                            delta: iced::mouse::ScrollDelta::Pixels { x, y },
                        }),
                        changed(iced::keyboard::Modifiers::empty()),
                    ] {
                        tab.viewport.inject_event(event, driver.cursor);
                    }
                }
            }
            Some("hold") => {
                let modifiers = parts.fold(iced::keyboard::Modifiers::empty(), |m, word| {
                    m | match word {
                        "cmd" => iced::keyboard::Modifiers::LOGO,
                        "ctrl" => iced::keyboard::Modifiers::CTRL,
                        "shift" => iced::keyboard::Modifiers::SHIFT,
                        _ => iced::keyboard::Modifiers::empty(),
                    }
                });
                let changed =
                    iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers));
                if let Some(tab) = self.tab() {
                    tab.viewport.inject_event(changed.clone(), driver.cursor);
                }
                driver.ui.push(changed);
            }
            #[cfg(target_os = "macos")]
            Some("pinch") => {
                if let Some(magnification) = parts.next().and_then(|v| v.parse().ok()) {
                    self.pinch(magnification);
                }
            }
            Some(command @ ("touch" | "uitouch")) => {
                let Some(id) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
                    return iced::Task::none();
                };
                let phase = parts.next();
                let mut coordinates = parts.filter_map(|v| v.parse().ok());
                let at = match (coordinates.next(), coordinates.next()) {
                    (Some(x), Some(y)) => iced::Point::new(x, y),
                    _ => driver.fingers.get(&id).copied().unwrap_or(driver.cursor),
                };
                let finger = iced::touch::Finger(id);
                let event = match phase {
                    Some("down") => iced::touch::Event::FingerPressed {
                        id: finger,
                        position: at,
                    },
                    Some("move") => iced::touch::Event::FingerMoved {
                        id: finger,
                        position: at,
                    },
                    Some("up") => iced::touch::Event::FingerLifted {
                        id: finger,
                        position: at,
                    },
                    Some("lost") => iced::touch::Event::FingerLost {
                        id: finger,
                        position: at,
                    },
                    _ => {
                        log::error!("debug touch: unknown phase {phase:?}");
                        return iced::Task::none();
                    }
                };
                if matches!(phase, Some("up" | "lost")) {
                    driver.fingers.remove(&id);
                } else {
                    driver.fingers.insert(id, at);
                }
                if command == "uitouch" {
                    *driver.ui.cursor.lock().unwrap() = Some(at);
                    driver.ui.push(iced::Event::Touch(event));
                } else if let Some(tab) = self.tab() {
                    icara::pointer::note_kind(icara::pointer::Kind::Touch);
                    tab.viewport.inject_event(iced::Event::Touch(event), at);
                }
            }
            Some("shot") => {
                if let Some(path) = parts.next() {
                    driver.shot = Some(path.to_string());
                    return iced::window::latest()
                        .and_then(|window| iced::Task::done(Message::DebugAimShot(window)));
                }
            }
            Some("resize") => {
                let mut size = parts.filter_map(|v| v.parse().ok());
                if let (Some(width), Some(height)) = (size.next(), size.next()) {
                    let size = iced::Size::new(width, height);
                    driver.resizing = Some((size, iced::time::Instant::now()));
                    // iced takes the size in pixels of the page.
                    let page = size * (1.0 / self.interface_scale);
                    return iced::window::latest()
                        .and_then(move |id| iced::window::resize(id, page));
                }
            }
            Some("timing") => Self::debug_timing(parts.next(), parts.next()),
            Some("meshdump") => self.log_workspace_dump("meshdump"),
            Some("dump") => {
                log::error!("debug dump build: {}", crate::BUILD_ID);
                self.debug_dump_attachments();
                self.debug_dump_branches();
                self.debug_dump_data();
                self.debug_dump_materials();
                self.debug_dump_pivot();
                self.debug_dump_camera();
                self.debug_dump_tool_search();
                log::error!("debug dump ring: {}", crate::debug_driver::ring());
                self.debug_dump_layout();
                self.debug_dump_row_drag();
                for line in self.debug_session_dump() {
                    log::error!("{line}");
                }
                #[cfg(not(target_arch = "wasm32"))]
                for line in self.debug_assistant_dump() {
                    log::error!("{line}");
                }
                if let Some(settings) = self.debug_settings_dump() {
                    log::error!("debug dump settings: {settings}");
                }
                self.debug_dump_page_undo();
                self.debug_dump_lost_text();
                for line in self.debug_history_dump() {
                    log::error!("{line}");
                }
                log::error!("debug dump lesson: {}", self.debug_lesson());
                log::error!("debug dump goal: {}", self.debug_goal());
                self.debug_dump_document();
                self.log_workspace_dump("dump");
            }
            Some("msg") => {
                let name = line.trim_start()["msg".len()..].trim();
                if let Some(file) = name.strip_prefix("attach:") {
                    self.debug_attach(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("importstep:") {
                    self.debug_import_step(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("importinto:") {
                    self.debug_import_into(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("replaceassembly:") {
                    self.debug_replace_file(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("importproject:") {
                    self.read_archive(file.into());
                } else if let Some(file) = name.strip_prefix("sessioncode:") {
                    let code = self.debug_session_code().unwrap_or_default();
                    if let Err(e) = std::fs::write(file, code) {
                        log::error!("debug sessioncode: {e}");
                    }
                } else if let Some(text) = name.strip_prefix("kbtype:") {
                    debug_driver::DebugKeyboard::type_text(text.replace('_', " "));
                } else if name == "kbdismiss" {
                    debug_driver::DebugKeyboard::dismiss();
                } else if let Some(density) = name.strip_prefix("density:") {
                    self.update_settings(SettingsMessage::TouchSized(density == "on"));
                    if density == "off" {
                        icara::density::set_touched(false);
                    }
                } else if let Some(motion) = name.strip_prefix("motion:") {
                    self.motion.debug_set(motion);
                } else if let Some(command) = crate::debug_materials::library_command(name) {
                    self.debug_material(command);
                } else if let Some(n) = name.strip_prefix("opendata:") {
                    self.debug_open_data(n);
                } else if let Some(region) = name.strip_prefix("cube:") {
                    self.debug_click_cube(driver, region);
                } else if name == "quit" {
                    return iced::window::latest()
                        .and_then(|id| iced::Task::done(Message::CloseRequested(id)));
                } else if let Some(message) = self.debug_message(name) {
                    return self.handle(message);
                } else {
                    let (head, arg) = name.split_once(':').unwrap_or((name, ""));
                    let task = self
                        .with_workspace(|workspace, lend| workspace.debug_message(lend, head, arg))
                        .flatten();
                    if let Some(task) = task {
                        return task.map(Message::Workspace);
                    }
                }
            }
            _ => {}
        }
        iced::Task::none()
    }

    /// The window point that `X Y` (window pixels), `sketch X Y` (mm in the active sketch) or
    /// `world X Y Z` (mm in the model) names, with the exact sketch point for a sketch point,
    /// `None` for no words.
    fn debug_pointer_target(
        &self,
        words: &[&str],
    ) -> Result<Option<(iced::Point, Option<Point2D>)>, String> {
        match words {
            [] => Ok(None),
            [x, y] => {
                let (x, y) = (debug_number(x)?, debug_number(y)?);
                #[allow(clippy::cast_possible_truncation)]
                Ok(Some((iced::Point::new(x as f32, y as f32), None)))
            }
            ["sketch", x, y] => {
                let point = Point2D::new(debug_number(x)?, debug_number(y)?);
                let at = self.debug_on_screen(self.debug_sketch_point(point)?)?;
                Ok(Some((at, Some(point))))
            }
            ["world", x, y, z] => {
                let world = [debug_number(x)?, debug_number(y)?, debug_number(z)?];
                Ok(Some((self.debug_on_screen(world)?, None)))
            }
            _ => Err(format!(
                "expected X Y, sketch X Y or world X Y Z, got {:?}",
                words.join(" ")
            )),
        }
    }

    /// Where a real click could not reach the window point `at`: outside the view, or outside the
    /// part of it the floating panels leave free.
    fn debug_unreachable(&self, at: iced::Point) -> Option<&'static str> {
        let tab = self.tab()?;
        let bounds = tab.viewport.bounds();
        if !bounds.contains(at) {
            return Some("outside the view");
        }
        let free = tab
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .inbox
            .free_frame?;
        let free = iced::Rectangle {
            x: free.x.mul_add(bounds.width, bounds.x),
            y: free.y.mul_add(bounds.height, bounds.y),
            width: free.width * bounds.width,
            height: free.height * bounds.height,
        };
        (!free.contains(at)).then_some("outside the part of the view the panels leave free")
    }

    /// The world point of `point` in the active sketch.
    fn debug_sketch_point(&self, point: Point2D) -> Result<[f64; 3], String> {
        debug_driver::sketch_world(
            &self.tab().ok_or("no sketch is being edited")?.viewport,
            point,
        )
    }

    /// Where the world point `world` lies in the window through the camera of the tab on screen.
    fn debug_on_screen(&self, world: [f64; 3]) -> Result<iced::Point, String> {
        debug_driver::on_screen(
            &self.tab().ok_or("no document tab is on screen")?.viewport,
            world,
        )
    }

    /// Where a world point (`X Y Z`) or a point of the active sketch (`sketch X Y`) lies in the window.
    fn debug_where(&self, words: &[&str]) -> Result<String, String> {
        let (world, sketch) = match words {
            ["sketch", x, y] => {
                let (x, y) = (debug_number(x)?, debug_number(y)?);
                let world = self.debug_sketch_point(Point2D::new(x, y))?;
                (world, format!("sketch ({x}, {y}) "))
            }
            [x, y, z] => (
                [debug_number(x)?, debug_number(y)?, debug_number(z)?],
                String::new(),
            ),
            _ => return Err("expected X Y Z or sketch X Y".into()),
        };
        let at = self.debug_on_screen(world)?;
        let in_view = self
            .tab()
            .is_some_and(|tab| tab.viewport.bounds().contains(at));
        let [x, y, z] = world;
        Ok(format!(
            "{sketch}world ({x:.4}, {y:.4}, {z:.4}) at {:.2} {:.2} in_view={in_view}",
            at.x, at.y
        ))
    }

    /// Logs the workspace's lines for the debug driver's `command`.
    fn log_workspace_dump(&self, command: &str) {
        if let Some((workspace, show)) = self.shown_workspace() {
            for line in workspace.debug_dump(show, command) {
                log::error!("{line}");
            }
        }
    }

    /// Imports the STEP `file` into the project and folder the Projects tab shows.
    pub(crate) fn debug_import_step(&mut self, file: &std::path::Path) {
        let crate::home::HomeView::Project { path, folder } = self.home_view.clone() else {
            log::error!("debug importstep: no project is shown");
            return;
        };
        let folder = folder.map_or(project::FolderPath::Root, project::FolderPath::Path);
        self.read_step(&path, Place::Folder(folder), file);
    }

    /// Reads the STEP `file` as the new file of the Assembly on screen.
    pub(crate) fn debug_replace_file(&mut self, file: &std::path::Path) {
        let Some((path, data)) = self.tab().map(|tab| (tab.path.clone(), tab.data)) else {
            log::error!("debug replaceassembly: no document is shown");
            return;
        };
        self.read_step(&path, Place::Replace(data), file);
    }

    /// Imports the STEP `file` into the document on screen.
    pub(crate) fn debug_import_into(&mut self, file: &std::path::Path) {
        let Some((path, data)) = self.tab().map(|tab| (tab.path.clone(), tab.data)) else {
            log::error!("debug importinto: no document is shown");
            return;
        };
        self.read_step(&path, Place::Document(data), file);
    }

    /// Adds the bytes of `file` as an attachment of the project the Projects tab shows.
    fn debug_attach(&mut self, file: &std::path::Path) {
        let Some(path) = self
            .home_view
            .project_path()
            .map(std::path::Path::to_path_buf)
        else {
            log::error!("debug attach: no project is shown");
            return;
        };
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) => {
                log::error!("debug attach: {e}");
                return;
            }
        };
        let attached = self.edit_project(&path, None, |_, cb| {
            log::error!("debug attach: {}", cb.add_attachment(bytes));
            Ok::<(), std::convert::Infallible>(())
        });
        if let Err(e) = attached {
            log::error!("debug attach: {e}");
        }
    }

    /// Clicks the view cube region named by face words joined with `-`,
    /// e.g. `front`, `top-front` or `top-front-right`, through real
    /// viewport input at a visible point of it.
    fn debug_click_cube(&self, driver: &mut debug_driver::DebugDriver, name: &str) {
        use iced::mouse::{Button, Event as Mouse};
        let mut region = [0i8; 3];
        for word in name.split('-') {
            let (axis, sign) = match word {
                "right" => (0, 1),
                "left" => (0, -1),
                "back" => (1, 1),
                "front" => (1, -1),
                "top" => (2, 1),
                "bottom" => (2, -1),
                _ => {
                    log::error!("debug cube: unknown face {word:?}");
                    return;
                }
            };
            region[axis] = sign;
        }
        let Some(tab) = self.tab() else {
            return;
        };
        let Some(state) = tab.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let rect = state.view_cube_rect(tab.viewport.bounds());
        let Some(point) =
            view_cube::region_point(&state.view.camera, rect, view_cube::CubeRegion(region))
        else {
            log::error!("debug cube: {name} faces away from the camera");
            return;
        };
        driver.cursor = point;
        icara::pointer::note_kind(icara::pointer::Kind::Mouse);
        for event in [
            Mouse::CursorMoved { position: point },
            Mouse::ButtonPressed(Button::Left),
            Mouse::ButtonReleased(Button::Left),
        ] {
            tab.viewport.inject_event(iced::Event::Mouse(event), point);
        }
    }

    /// Opens the `n`-th data of the document on screen in its tab.
    fn debug_open_data(&mut self, n: &str) {
        let Some(tab) = self.tab() else {
            return;
        };
        let (path, document) = (tab.path.clone(), tab.document);
        let data = self
            .project_view_of(&path)
            .and_then(|view| view.open_document(document))
            .and_then(|d| d.data().get(n.parse::<usize>().ok()?).copied());
        match data {
            Some(data) => self.open_data(&path, document, data),
            None => log::error!("debug opendata: no data {n} in the document on screen"),
        }
    }

    /// Logs the data of the tab on screen and its kind.
    fn debug_dump_data(&self) {
        let Some(tab) = self.tab() else {
            return;
        };
        let kind = self
            .project_view_of(&tab.path)
            .and_then(|view| view.module_of(tab.data))
            .and_then(crate::workspaces::kind_of)
            .map_or("none", Kind::label);
        let inline = self
            .inline_of(tab)
            .map_or_default(|(_, name, host)| format!(" inline {name} in {host}"));
        let embedded = tab.host.as_ref().map_or_default(|host| {
            format!(
                " in place in {} {} at instance {} ({})",
                host.workspace.kind().label(),
                host.at.around.uuid(),
                host.at.instance,
                host.names.instance()
            )
        });
        log::error!(
            "debug dump data: {} kind {kind}{inline}{embedded} tab {}",
            tab.data.uuid(),
            self.tab_name(tab)
        );
    }

    /// Logs [`App::document_dump`] and [`App::copy_dialog_dump`].
    fn debug_dump_document(&self) {
        for line in self
            .document_dump()
            .into_iter()
            .chain(self.copy_dialog_dump())
        {
            log::error!("{line}");
        }
    }

    /// The selected row of the Projects page and its folder, else the document on screen, its
    /// folder and whether Duplicate opened its tab.
    pub(crate) fn document_dump(&self) -> Option<String> {
        let folder = |view: &project::ProjectView, document| {
            view.open_document(document)
                .and_then(|d| {
                    d.path().map(|p| match p.parent() {
                        project::FolderPath::Root => "/".to_string(),
                        project::FolderPath::Path(folder) => folder.to_string(),
                    })
                })
                .unwrap_or_default()
        };
        if self.active_tab == crate::home::ActiveTab::Projects {
            let view = self
                .home_view
                .project_path()
                .and_then(|p| self.project_view_of(p))?;
            let selected = match &self.home.selected {
                Some(crate::explorer::Item::Document(id)) => {
                    view.open_document(*id).map_or_default(|d| {
                        format!(
                            "document {:?} {} in {:?}",
                            d.name(),
                            id.uuid(),
                            folder(view, *id)
                        )
                    })
                }
                Some(crate::explorer::Item::Folder(f)) => format!("folder {:?}", f.to_string()),
                Some(crate::explorer::Item::Part(data)) => format!("part {}", data.uuid()),
                None => "nothing".into(),
            };
            return Some(format!(
                "debug dump page: selected {selected} filter {:?}",
                self.home.filter
            ));
        }
        let tab = self.tab()?;
        let view = self.project_view_of(&tab.path)?;
        Some(format!(
            "debug dump document: {:?} {} in {:?} duplicated {}",
            view.open_document(tab.document)
                .map_or_default(|d| d.name().into_owned()),
            tab.document.uuid(),
            folder(view, tab.document),
            tab.duplicated
        ))
    }

    /// Logs where a row dragged from the Projects page would land.
    fn debug_dump_row_drag(&self) {
        if let Some(drag) = self.home.drag.as_ref().filter(|d| d.moved) {
            log::error!(
                "debug dump row drag: {:?} landing={:?}",
                drag.item,
                self.landing()
            );
        }
    }

    /// Logs what Undo of the project page reaches and the notice at its bottom.
    fn debug_dump_page_undo(&self) {
        if self.active_tab != crate::home::ActiveTab::Projects {
            return;
        }
        let Some(path) = self.home_view.project_path() else {
            return;
        };
        log::error!(
            "debug dump page undo: next={:?} notice={:?}",
            self.page_step_name(path, false),
            self.page_notice_dump()
        );
    }

    /// Logs what the notice about a text typed for something deleted says and keeps.
    fn debug_dump_lost_text(&self) {
        if let Some(lost) = self.lost_text_dump() {
            log::error!("debug dump lost text: {lost}");
        }
    }

    /// Logs where the last orbit of the tab on screen turned.
    fn debug_dump_pivot(&self) {
        let Some(state) = self
            .tab()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
        else {
            return;
        };
        let Some(pivot) = state.view.pivot else {
            return;
        };
        let place = match pivot.kind {
            PivotKind::Grabbed => "on the model",
            PivotKind::Middle => "in the air at the middle of the view",
            PivotKind::Target => "in the air at the camera target",
        };
        log::error!(
            "debug dump pivot: {:.2} {:.2} {:.2} {place} dot={}",
            pivot.point.x,
            pivot.point.y,
            pivot.point.z,
            state.view.pivot_dot.is_some()
        );
    }

    /// Logs the camera of the tab on screen.
    fn debug_dump_camera(&self) {
        let Some(state) = self
            .tab()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
        else {
            return;
        };
        let appearance = &state.view.appearance;
        log::error!(
            "debug dump renderer: ray={} finish={:?} guides={} studio={} status={:?}",
            appearance.ray_traced,
            appearance.finish,
            appearance.guides,
            appearance.studio,
            appearance.status(),
        );
        let c = &state.view.camera;
        log::error!(
            "debug dump camera: pos=({:.3}, {:.3}, {:.3}) target=({:.3}, {:.3}, {:.3}) yaw={} pitch={} roll={} projection={:?} lens_shift=({}, {})",
            c.pos.x,
            c.pos.y,
            c.pos.z,
            c.target.x,
            c.target.y,
            c.target.z,
            c.yaw,
            c.pitch,
            c.roll,
            c.projection,
            c.lens_shift.x,
            c.lens_shift.y,
        );
    }

    /// The document on screen for a timing report: its tab's name and kind.
    pub(crate) fn debug_timed_document(&self) -> String {
        self.tab().map_or_else(
            || "none".into(),
            |tab| {
                let kind = self
                    .project_view_of(&tab.path)
                    .and_then(|view| view.module_of(tab.data))
                    .and_then(crate::workspaces::kind_of)
                    .map_or("none", Kind::label);
                format!("{} ({kind})", self.tab_name(tab))
            },
        )
    }

    /// What a shot of the window shows: the build and the renderer of the tab on screen.
    pub(crate) fn debug_shot_info(&self) -> shots::Info {
        let status = (self.active_tab == crate::home::ActiveTab::Document)
            .then(|| self.tab())
            .flatten()
            .and_then(|tab| tab.viewport.state.plugin_state::<ModelingViewportState>())
            .map(|state| state.view.appearance.status());
        let (renderer, refining) = match status {
            Some(RenderStatus::Tracing {
                backend, refining, ..
            }) => (Some(format!("ray tracer ({backend})")), Some(refining)),
            Some(_) => (Some("rasterizer".into()), None),
            None => (None, None),
        };
        shots::Info {
            scale: None,
            renderer,
            refining,
            build: Some(crate::BUILD_ID.into()),
        }
    }

    /// Starts a frame timing measurement, or stops it and writes its report to `path`.
    fn debug_timing(action: Option<&str>, path: Option<&str>) {
        use viewport::frame_timing;
        match (action, path) {
            (Some("start"), None) => {
                frame_timing::start();
                log::error!("debug timing: started");
            }
            (Some("stop"), Some(path)) => {
                let Some(measurement) = frame_timing::stop() else {
                    log::error!("debug timing: no measurement runs");
                    return;
                };
                let profile = if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                };
                let report =
                    measurement.report(&[("build", format!("{} {profile}", crate::BUILD_ID))]);
                let cpu = measurement
                    .series()
                    .into_iter()
                    .find(|(name, _)| *name == "cpu")
                    .and_then(|(_, times)| frame_timing::Summary::of(&times));
                match std::fs::write(path, report) {
                    Ok(()) => log::error!(
                        "debug timing: {} frames, cpu median {:.3} ms p90 {:.3} ms max {:.3} ms, wrote {path}",
                        measurement.frames.len(),
                        cpu.map_or(0.0, |s| s.median.as_secs_f64() * 1000.0),
                        cpu.map_or(0.0, |s| s.p90.as_secs_f64() * 1000.0),
                        cpu.map_or(0.0, |s| s.max.as_secs_f64() * 1000.0),
                    ),
                    Err(e) => log::error!("debug timing: writing {path} failed: {e}"),
                }
            }
            _ => log::error!("debug timing: write timing start or timing stop PATH"),
        }
    }

    /// Logs the branches of the project of the tab on screen, else of the one the Projects page
    /// shows, the open one marked.
    fn debug_dump_branches(&self) {
        let path = match self.active_tab {
            crate::home::ActiveTab::Document => self.tab().map(|tab| tab.path.as_path()),
            crate::home::ActiveTab::Projects => self.home_view.project_path(),
        };
        let Some((project, _)) = path.and_then(|p| self.project_of(p)) else {
            return;
        };
        let Ok(branches) = project.branches(&self.reg) else {
            return;
        };
        let open = project.current_branch();
        let lines: Vec<_> = branches
            .iter()
            .map(|b| {
                let mark = if b.id == open { "*" } else { "" };
                let by = b.author_name.as_deref().unwrap_or("-");
                format!("{mark}{} by {by}", b.name)
            })
            .collect();
        log::error!("debug dump branches: {}", lines.join(", "));
    }

    fn debug_dump_attachments(&self) {
        let Some((project, _)) = self
            .home_view
            .project_path()
            .and_then(|p| self.project_of(p))
        else {
            return;
        };
        let missing = project.missing_attachments();
        for id in project.attachment_ids() {
            let held = if missing.contains(&id) {
                "missing"
            } else {
                "held"
            };
            log::error!("debug dump attachment: {id} {held}");
        }
    }

    /// Maps a debug command of the drawer, the tool gallery, the tool search, a sheet, the card of a lesson or goal or the phone's search button to its message.
    fn debug_layout_message(&self, head: &str, arg: &str) -> Option<Message> {
        use crate::layout::{Gallery, SheetMessage};
        Some(match (head, arg) {
            ("drawer", "") => Message::TogglePanels,
            ("recent", "") => Message::Home(HomeMessage::ToggleRecent),
            ("switcher", "") => Message::Tab(TabMessage::ToggleSwitcher),
            ("reopentab", "") => Message::Tab(TabMessage::Reopen),
            ("gallery", "") => Message::Gallery(self.gallery.is_none().then_some(Gallery::Toolbar)),
            ("gallery", "more") => Message::Gallery(Some(Gallery::Suggestions)),
            ("gallery", "close") => Message::Gallery(None),
            ("toolsearch", "") => Message::ToolSearch(ToolSearchMessage::Open),
            ("toolsearch", "run") => Message::ToolSearch(ToolSearchMessage::Run(None)),
            ("toolsearch", "close") => Message::ToolSearch(ToolSearchMessage::Close),
            ("toolsearch", typed) => Message::ToolSearch(ToolSearchMessage::Input(
                typed.strip_prefix("type:")?.replace('_', " "),
            )),
            ("sheet", "full") => Message::Sheet(SheetMessage::Set(true)),
            ("sheet", "short") => Message::Sheet(SheetMessage::Set(false)),
            ("sheet", "collapse") => Message::Sheet(SheetMessage::Collapse),
            ("showinproject", "") => Message::Title(TitleMessage::ShowInProject),
            ("chip", "open") => Message::Sheet(SheetMessage::Chip(true)),
            ("chip", "close") => Message::Sheet(SheetMessage::Chip(false)),
            ("safearea", edges) => {
                let edges: Vec<f32> = edges
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .ok()?;
                let [left, top, right, bottom] = edges[..] else {
                    return None;
                };
                Message::SafeArea(iced::Padding {
                    top,
                    right,
                    bottom,
                    left,
                })
            }
            ("lesson", name) => Message::Lesson(crate::lessons::debug_message(name)?),
            ("goal", name) => Message::Goal(crate::goals::debug_message(name, &self.goals)?),
            ("openlamp", "") => Message::OpenLamp,
            ("searchbutton", "") => Message::Home(HomeMessage::ToggleSearch),
            _ => return None,
        })
    }

    /// Opens the variants menu of the toolbar button labeled `label`.
    fn debug_tool_menu(&self, label: &str) -> Option<Message> {
        let (group, tool) =
            self.toolbar_groups(false)
                .iter()
                .enumerate()
                .find_map(|(group, g)| {
                    let tool = g.tools.iter().position(|t| {
                        !t.variants.is_empty() && t.label.eq_ignore_ascii_case(label)
                    })?;
                    Some((group, tool))
                })?;
        Some(Message::OpenMenu(
            crate::tabs::ShellMenu::Toolbar(icara::Dropdown::Variants { group, tool }),
            iced::Point::new(
                workspace_kit::view_frame::COLUMN_MARGIN,
                workspace_kit::view_frame::PANEL_TOP,
            ),
        ))
    }

    /// Maps a debug command on builds, files being read and the dialogs asking about them to its message.
    fn debug_import_message(&self, head: &str, arg: &str) -> Option<Message> {
        Some(match head {
            "build" if arg == "stop" => Message::StopBuild,
            "build" if arg == "again" => Message::BuildAgain,
            "stopread" => Message::StopStepRead(self.oldest_step_read()?),
            "stepimport" => Message::StepImport(match arg {
                "assembly" => StepImportMessage::AsAssembly(true),
                "part" => StepImportMessage::AsAssembly(false),
                _ if arg.starts_with("unit=") => {
                    let unit = arg.strip_prefix("unit=")?;
                    let mut units = LengthUnit::ALL.into_iter();
                    StepImportMessage::Unit(units.find(|u| u.suffix() == unit)?)
                }
                "accept" => StepImportMessage::Accept,
                "open" => StepImportMessage::Open(self.waiting_step_import()?),
                "cancel" => StepImportMessage::Cancel(self.waiting_step_import()?),
                _ if arg.starts_with("gone=") => {
                    let index = arg.strip_prefix("gone=")?.parse().ok()?;
                    let (item, removed) = self.nth_gone(index)?;
                    StepImportMessage::Remove(item, !removed)
                }
                _ if arg.starts_with("take=") => {
                    let index = arg.strip_prefix("take=")?.parse().ok()?;
                    let (step, taken) = self.nth_kept(index)?;
                    StepImportMessage::Take(step, !taken)
                }
                _ => return None,
            }),
            _ => return None,
        })
    }

    /// The folder of the project the Projects page lists at `index`.
    fn debug_project(&self, index: &str) -> Option<std::path::PathBuf> {
        let index = index.parse::<usize>().ok()?;
        Some(self.home_listing.projects.get(index)?.path.clone())
    }

    /// Maps the debug commands of Duplicate, Copy to project, the document row menu and the filter to their
    /// message.
    fn debug_row_message(&self, head: &str, arg: &str) -> Option<Message> {
        Some(match head {
            "duplicate" => Message::Title(TitleMessage::Duplicate),
            "renamerow" => explorer(ExplorerMessage::StartRename(self.debug_document_item(arg)?)),
            "duplicaterow" => explorer(ExplorerMessage::Duplicate(self.debug_document(arg)?)),
            "copyto" if arg.is_empty() => Message::CopyDocument(CopyMessage::FromTab),
            "copyto" => Message::CopyDocument(CopyMessage::FromPage(self.debug_document(arg)?)),
            "copydialog" => Message::CopyDocument(match arg.split_once('=').unwrap_or((arg, "")) {
                ("project", name) => {
                    CopyMessage::Choose(self.debug_copy_target(&name.replace('_', " "))?)
                }
                ("new", _) => CopyMessage::ChooseNew,
                ("name", name) => CopyMessage::NewName(name.replace('_', " ")),
                ("filter", filter) => CopyMessage::Filter(filter.replace('_', " ")),
                ("accept", _) => CopyMessage::Accept,
                ("cancel", _) => CopyMessage::Cancel,
                _ => return None,
            }),
            "docmenu" => Message::Home(HomeMessage::OpenMenu(crate::home::MenuTarget::Item(
                crate::explorer::Item::Document(self.debug_document(arg)?),
            ))),
            "filter" => Message::Home(HomeMessage::Filter(arg.replace('_', " "))),
            _ => return None,
        })
    }

    /// Maps a debug command name to a message of the shell.
    pub(crate) fn debug_message(&self, name: &str) -> Option<Message> {
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        let found = running_message(head, arg).or_else(|| self.debug_layout_message(head, arg));
        let found = found.or_else(|| self.debug_settings_message(head, arg));
        let found = found.or_else(|| self.debug_history_message(head, arg));
        let found = found.or_else(|| self.debug_session_message(head, arg));
        if let Some(message) = found.or_else(|| self.debug_import_message(head, arg)) {
            return Some(message);
        }
        Some(match head {
            "losttext" => Message::TypedText(match arg {
                "copy" => crate::typed_text::TypedMessage::Copy,
                "close" => crate::typed_text::TypedMessage::Close,
                _ => return None,
            }),
            "title_menu" => Message::OpenMenu(crate::tabs::ShellMenu::Title, self.title_menu_at()),
            "toolmenu" => self.debug_tool_menu(arg)?,
            "docrename" => Message::Title(TitleMessage::StartDocRename),
            "owndoc" if arg.is_empty() => Message::Title(TitleMessage::MoveToOwnDocument),
            "owndoc" => explorer(ExplorerMessage::OwnDocument(self.debug_inline_part(arg)?)),
            "docparts" => explorer(ExplorerMessage::ToggleParts(self.debug_document(arg)?)),
            "deldoc" => explorer(ExplorerMessage::AskDelete(self.debug_document_item(arg)?)),
            "seldoc" => explorer(ExplorerMessage::Select(self.debug_document_item(arg)?)),
            "delinline" => explorer(ExplorerMessage::AskDelete(crate::explorer::Item::Part(
                self.debug_inline_part(arg)?,
            ))),
            "inlinepart" => explorer(ExplorerMessage::Select(crate::explorer::Item::Part(
                self.debug_inline_part(arg)?,
            ))),
            "inlinepartmenu" => {
                Message::Home(HomeMessage::OpenMenu(crate::home::MenuTarget::Item(
                    crate::explorer::Item::Part(self.debug_inline_part(arg)?),
                )))
            }
            "confirmdel" => explorer(ExplorerMessage::ConfirmDelete),
            "confirmdelproject" => Message::Home(HomeMessage::DeleteProject),
            "showassembly" => Message::Title(TitleMessage::ShowAssembly),
            "backtohost" => Message::BackToHost,
            "opendoc" => explorer(ExplorerMessage::Activate(self.debug_document_item(arg)?)),
            "tab" => Message::Tab(TabMessage::Jump(arg.parse().ok()?)),
            "closetab" => Message::Tab(TabMessage::Close(
                arg.parse::<usize>().ok()?.checked_sub(1)?,
            )),
            "save" => Message::File(FileMessage::FlushProject),
            "docname" => Message::Title(TitleMessage::DocRenameDraft(arg.replace('_', " "))),
            "doccommit" => Message::Title(TitleMessage::CommitDocRename),
            "home" => Message::Home(HomeMessage::Show),
            "newproject" => Message::Home(HomeMessage::CreateProject(arg.replace('_', " "))),
            "exportproject" => {
                let (index, target) = arg.split_once(':')?;
                Message::ExportProjectTo(self.debug_project(index)?, target.into())
            }
            "dismissbackupnote" => Message::Home(HomeMessage::DismissBackupNote),
            "exportall" => Message::ExportAllTo(arg.into()),
            "browserstorage" => Message::BrowserStorage(match arg {
                "maygo" => crate::browser_storage::Pretend::MayBeDeleted,
                "lost" => crate::browser_storage::Pretend::Lost,
                "back" => crate::browser_storage::Pretend::Back,
                _ => return None,
            }),
            "copyproject" => Message::SaveACopy(self.debug_project(arg)?),
            "newdocmenu" => Message::Home(HomeMessage::OpenMenu(
                crate::home::MenuTarget::NewDocument(debug_folder(arg)?),
            )),
            "newdoc" | "newassembly" | "newemptydrawing" => {
                let folder = debug_folder(arg)?;
                let kind = match head {
                    "newdoc" => crate::workspaces::PART,
                    "newassembly" => crate::workspaces::ASSEMBLY,
                    _ => crate::workspaces::DRAWING,
                };
                Message::Home(HomeMessage::Explorer(ExplorerMessage::NewDocument(
                    folder, kind,
                )))
            }
            "expand" => Message::Home(HomeMessage::Explorer(ExplorerMessage::ToggleFolder(
                project::Path::try_from(format!("/{}", arg.replace('_', " "))).ok()?,
            ))),
            "newfolder" => Message::Home(HomeMessage::Explorer(ExplorerMessage::CreateFolder(
                project::FolderPath::Root,
                arg.replace('_', " "),
            ))),
            "draft" => Message::Home(HomeMessage::DraftInput(arg.replace('_', " "))),
            "submitdraft" => Message::Home(HomeMessage::SubmitDraft),
            "leavedraft" => Message::Home(HomeMessage::LeaveDraft),
            "search" => Message::Home(HomeMessage::Search(SearchMessage::Input(
                arg.replace('_', " "),
            ))),
            "searchdown" => Message::Home(HomeMessage::Search(SearchMessage::Move(1))),
            "searchenter" => Message::Home(HomeMessage::Search(SearchMessage::Submit)),
            "nav" => self.breadcrumb().get(arg.parse::<usize>().ok()?)?.1.clone(),
            "escape" => Message::Escape,
            "undo" => Message::Undo,
            "redo" => Message::Redo,
            "branch" => debug_branch_message(arg)?,
            _ => return self.debug_project_message(head, arg),
        })
    }
}

/// Maps `branch:<new|switch|merge|delete>:<name>` and `branch:rename:<name>=<new name>`, `_`
/// typing a space, to its message.
fn debug_branch_message(arg: &str) -> Option<Message> {
    use crate::branch_switch::BranchMessage;
    let (action, name) = arg.split_once(':')?;
    let name = name.replace('_', " ");
    Some(Message::Branch(match action {
        "new" => BranchMessage::New(name),
        "switch" => BranchMessage::Switch(name),
        "merge" => BranchMessage::Merge(name),
        "rename" => {
            let (from, to) = name.split_once('=')?;
            BranchMessage::Rename(from.to_owned(), to.to_owned())
        }
        "delete" => BranchMessage::Delete(name),
        _ => return None,
    }))
}

/// Maps a debug command on the collection or folder named `arg`, `_` typing a space, to its message.
fn debug_collection_message(head: &str, arg: &str) -> Option<Message> {
    let name = arg.replace('_', " ");
    Some(Message::Home(match head {
        "collectionmenu" => HomeMessage::OpenMenu(crate::home::MenuTarget::Collection(name)),
        "renamecollection" => HomeMessage::StartRenameCollection(name),
        "delcollection" => HomeMessage::AskDeleteCollection(name),
        "confirmdelcollection" => HomeMessage::DeleteCollection,
        "openfolder" => HomeMessage::Explorer(ExplorerMessage::OpenFolder(
            project::Path::try_from(format!("/{name}")).ok()?,
        )),
        "delfolder" => HomeMessage::Explorer(ExplorerMessage::AskDelete(
            crate::explorer::Item::Folder(format!("/{name}").as_str().try_into().ok()?),
        )),
        _ => return None,
    }))
}

impl App {
    /// Maps a debug command on a collection, on the project page or a document row of it, or on the `n`-th
    /// listed project as `<command>:<n>[:<arg>]`, to its message.
    fn debug_project_message(&self, head: &str, arg: &str) -> Option<Message> {
        if head == "newdrawing" {
            return Some(Message::Title(TitleMessage::NewDrawing));
        }
        let shown = || {
            self.debug_row_message(head, arg)
                .or_else(|| self.debug_page_message(head, arg))
        };
        if let Some(message) = debug_collection_message(head, arg).or_else(shown) {
            return Some(message);
        }
        if head == "pagemenu" {
            let page = crate::home::MenuTarget::Page;
            return Some(Message::Home(HomeMessage::OpenMenu(page)));
        }
        if head == "movedoc" {
            let (document, folder) = arg.split_once(':')?;
            return Some(explorer(ExplorerMessage::MoveTo(
                self.debug_document(document)?,
                debug_folder(folder)?,
            )));
        }
        let (n, rest) = arg.split_once(':').unwrap_or((arg, ""));
        let path = self.debug_project(n)?;
        Some(Message::Home(match head {
            "projectmenu" => HomeMessage::OpenMenu(crate::home::MenuTarget::Project(path)),
            "movetocollection" => HomeMessage::MoveToCollection(path, rest.replace('_', " ")),
            "delproject" => HomeMessage::AskDeleteProject(path),
            "renameproject" => HomeMessage::StartRenameProject(path),
            "openproject" => HomeMessage::OpenProject(path),
            _ => return None,
        }))
    }

    /// Maps a debug command on the shown page, of a project or collection for all but `hidepage`, to its message.
    fn debug_page_message(&self, head: &str, arg: &str) -> Option<Message> {
        if head == "hidepage" {
            return Some(Message::PageHidden);
        }
        let project = || self.home_view.project_path().map(ToOwned::to_owned);
        Some(Message::Home(match head {
            "newtag" => HomeMessage::StartTag(project()?),
            "removetag" => HomeMessage::RemoveTag(project()?, arg.replace('_', " ")),
            "tagfilter" => HomeMessage::FilterByTag(arg.replace('_', " ")),
            "editdescription" => HomeMessage::StartDescription(self.described()?),
            "pagefilter" => HomeMessage::Filter(arg.replace('_', " ")),
            _ => return None,
        }))
    }

    /// The project or collection of the shown page.
    fn described(&self) -> Option<crate::home::Described> {
        use crate::home::{Described, HomeView};
        match &self.home_view {
            HomeView::Overview => None,
            HomeView::Collection(name) => Some(Described::Collection(name.clone())),
            HomeView::Project { path, .. } => Some(Described::Project(path.clone())),
        }
    }

    /// The `n`-th document of the shown project by name.
    pub(crate) fn debug_document(&self, n: &str) -> Option<project::DocumentId> {
        let path = self.home_view.project_path()?;
        let mut docs: Vec<(String, project::DocumentId)> = self
            .project_view_of(path)?
            .documents()
            .map(|d| (d.name().into_owned(), d.id))
            .collect();
        docs.sort_by(|a, b| workspace_kit::ui::library::name_order(&a.0, &b.0).then(a.1.cmp(&b.1)));
        Some(docs.get(n.parse::<usize>().ok()?)?.1)
    }

    fn debug_document_item(&self, n: &str) -> Option<crate::explorer::Item> {
        self.debug_document(n).map(crate::explorer::Item::Document)
    }

    /// The `n`-th inline part of the shown project, by assembly name and then part name.
    fn debug_inline_part(&self, n: &str) -> Option<project::DataId> {
        let view = self.project_view_of(self.home_view.project_path()?)?;
        let mut parts: Vec<(String, String, project::DataId)> = view
            .documents()
            .flat_map(|d| {
                let host = d.name().into_owned();
                view.open_data_by_id::<assembly_module::AssemblyModule>(d.primary())
                    .into_iter()
                    .flat_map(|a| a.persistent.parts().iter())
                    .map(move |p| (host.clone(), p.name.clone(), p.data))
            })
            .collect();
        parts.sort();
        Some(parts.get(n.parse::<usize>().ok()?)?.2)
    }
}

const fn explorer(message: ExplorerMessage) -> Message {
    Message::Home(HomeMessage::Explorer(message))
}

fn debug_number(word: &str) -> Result<f64, String> {
    word.parse()
        .map_err(|_| format!("{word:?} is not a number"))
}

/// The folder a debug message names, `_` typing a space, the project root for an empty name.
fn debug_folder(name: &str) -> Option<project::FolderPath> {
    if name.is_empty() {
        Some(project::FolderPath::Root)
    } else {
        Some(project::FolderPath::Path(
            project::Path::try_from(format!("/{}", name.replace('_', " "))).ok()?,
        ))
    }
}

/// The messages for a build or an export that runs.
fn running_message(head: &str, arg: &str) -> Option<Message> {
    Some(match (head, arg) {
        ("build", "stop") => Message::StopBuild,
        ("build", "again") => Message::BuildAgain,
        ("export", "stop") => Message::StopExport,
        ("closing", "keep") => Message::AnswerClosing(false),
        ("closing", "close") => Message::AnswerClosing(true),
        _ => return None,
    })
}
