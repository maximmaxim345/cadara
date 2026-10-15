//! Debug driver command handling.

use crate::debug_driver;
use crate::explorer::ExplorerMessage;
use crate::home::HomeMessage;
use crate::part::constraint_tool::ConstraintMessage;
use crate::part::design_panel::StepMessage;
use crate::part::inserts::InsertMessage;
use crate::part::joints::JointMessage;
use crate::part::numbers::NumberMessage;
use crate::part::parameters::ParamMessage;
use crate::part::params::DraftMessage;
use crate::part::parts_panel::PanelMessage;
use crate::part::section::SectionMessage;
use crate::part::sketch::SketchMessage;
use crate::project_io::FileMessage;
use crate::search::SearchMessage;
use crate::tabs::TabMessage;
use crate::title::TitleMessage;
use crate::{App, ExtentKind, Message, StepKind};
use modeling_module::operation::{
    extrude::ExtrudeMode,
    joint::{JointKind, Snap},
    pattern::WorldAxis,
    sketch::{Plane, SketchConstraint, SketchPlane},
    ModelingOperation,
};
use modeling_module::session_data::SketchTool;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::constrain;
use modeling_workspace::viewport::navigation::view_cube;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::value_handle::HandleShape;
use uuid::Uuid;

impl App {
    /// Executes pending debug automation, returning its follow-up tasks.
    pub(crate) fn run_debug_commands(&mut self) -> iced::Task<Message> {
        let Some(mut driver) = self.debug.take() else {
            return iced::Task::none();
        };
        if driver.pending.is_empty() {
            driver.pending = driver.poll().into();
        }
        let mut tasks = Vec::new();
        // Widget tree lines replay on the next UI event, so later lines wait for that replay.
        while let Some(line) = driver.pending.front() {
            let replays = line.starts_with("ui") || line.starts_with("key");
            if !replays && !driver.ui.queue.lock().unwrap().is_empty() {
                break;
            }
            let line = driver.pending.pop_front().expect("front checked above");
            tasks.push(self.run_debug_line(&mut driver, &line));
        }
        self.debug = Some(driver);
        iced::Task::batch(tasks)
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
            app.doc
                .viewport
                .inject_event(iced::Event::Mouse(event), cursor);
        };
        match parts.next() {
            Some("move") => {
                let (Some(x), Some(y)) = (
                    parts.next().and_then(|v| v.parse().ok()),
                    parts.next().and_then(|v| v.parse().ok()),
                ) else {
                    return iced::Task::none();
                };
                driver.cursor = iced::Point::new(x, y);
                inject(
                    self,
                    Mouse::CursorMoved {
                        position: driver.cursor,
                    },
                    driver.cursor,
                );
            }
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
            Some("press") => inject(self, Mouse::ButtonPressed(Button::Left), driver.cursor),
            Some("release") => inject(self, Mouse::ButtonReleased(Button::Left), driver.cursor),
            Some("rpress") => inject(self, Mouse::ButtonPressed(Button::Right), driver.cursor),
            Some("rrelease") => inject(self, Mouse::ButtonReleased(Button::Right), driver.cursor),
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
            Some("shot") => {
                if let Some(path) = parts.next() {
                    let path = path.to_string();
                    return iced::window::latest()
                        .and_then(iced::window::screenshot)
                        .map(move |shot| Message::DebugWriteShot(shot, path.clone()));
                }
            }
            Some("resize") => {
                let mut size = parts.filter_map(|v| v.parse().ok());
                if let (Some(width), Some(height)) = (size.next(), size.next()) {
                    return iced::window::latest().and_then(move |id| {
                        iced::window::resize(id, iced::Size::new(width, height))
                    });
                }
            }
            Some("meshdump") => self.debug_meshdump(),
            Some("dump") => {
                self.debug_dump_attachments();
                self.debug_dump();
                self.dump_draft();
                log::error!("debug dump patterns: {}", self.pattern_dump());
                self.dump_images();
            }
            Some("msg") => {
                let name = parts.next().unwrap_or_default();
                if let Some(definition) = name.strip_prefix("addparam:") {
                    self.debug_add_parameter(definition);
                } else if let Some(file) = name.strip_prefix("attach:") {
                    self.debug_attach(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("importstep:") {
                    self.debug_import_step(std::path::Path::new(file));
                } else if let Some(file) = name.strip_prefix("importproject:") {
                    match std::fs::read(file) {
                        Ok(bytes) => self.import_project_bytes(std::path::Path::new(file), &bytes),
                        Err(e) => log::error!("debug importproject: {e}"),
                    }
                } else if let Some(path) = name.strip_prefix("image:") {
                    self.add_reference_image_file(std::path::Path::new(path));
                } else if let Some(region) = name.strip_prefix("cube:") {
                    self.debug_click_cube(driver, region);
                } else if name == "quit" {
                    return iced::window::latest()
                        .and_then(|id| iced::Task::done(Message::CloseRequested(id)));
                } else if let Some(message) = self.debug_message(name) {
                    return self.handle(message);
                }
            }
            _ => {}
        }
        iced::Task::none()
    }

    /// Adds a parameter from `name=expression` through the panel's own row editing.
    fn debug_add_parameter(&mut self, definition: &str) {
        let (name, expression) = definition.split_once('=').unwrap_or((definition, ""));
        for message in [
            ParamMessage::Add,
            ParamMessage::NameInput(name.into()),
            ParamMessage::ExpressionInput(expression.replace('_', " ")),
            ParamMessage::Commit,
        ] {
            let _ = self.update_parameters(message);
        }
    }

    /// Imports the STEP `file` into the project and folder the Projects tab shows.
    fn debug_import_step(&mut self, file: &std::path::Path) {
        let crate::home::HomeView::Project { path, folder } = self.home_view.clone() else {
            log::error!("debug importstep: no project is shown");
            return;
        };
        let folder = folder.map_or(project::FolderPath::Root, project::FolderPath::Path);
        match std::fs::read(file) {
            Ok(bytes) => self.import_step(&path, &folder, file, bytes),
            Err(e) => log::error!("debug importstep: {e}"),
        }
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
        let Some(state) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
        else {
            return;
        };
        let rect = view_cube::cube_rect(self.doc.viewport.bounds(), state.top_inset);
        let Some(point) =
            view_cube::region_point(&state.camera, rect, view_cube::CubeRegion(region))
        else {
            log::error!("debug cube: {name} faces away from the camera");
            return;
        };
        driver.cursor = point;
        for event in [
            Mouse::CursorMoved { position: point },
            Mouse::ButtonPressed(Button::Left),
            Mouse::ButtonReleased(Button::Left),
        ] {
            self.doc
                .viewport
                .inject_event(iced::Event::Mouse(event), point);
        }
    }

    /// Logs the pickable mesh of the current document: faces, edges, and
    /// their names, for debugging picking issues.
    pub(crate) fn debug_meshdump(&self) {
        let built = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
            .build_with(&modeling_workspace::inserts::ViewInputs::of_view(
                &self.project_view,
                self.doc.document_id,
            ));
        let mesh = modeling_workspace::viewport::scene_nodes::rich_mesh(&built);
        log::error!(
            "meshdump: faces={} edges={} unnamed_edges={} unnamed={}",
            mesh.faces.len(),
            mesh.edges.len(),
            mesh.unnamed_edges.len(),
            mesh.unnamed
        );
        for edge in &mesh.edges {
            let first = edge.polyline.first();
            let last = edge.polyline.last();
            log::error!(
                "meshdump edge: {:?} pts={} {first:?}..{last:?}",
                edge.name.tag,
                edge.polyline.len()
            );
        }
        for polyline in &mesh.unnamed_edges {
            log::error!(
                "meshdump unnamed edge: pts={} {:?}..{:?}",
                polyline.len(),
                polyline.first(),
                polyline.last()
            );
        }
    }

    /// Logs the value handle and where a drag should press it.
    fn dump_value_handle(&self, s: &ModelingViewportState) {
        let Some(handle) = s.value_handle else {
            return;
        };
        let bounds = self.doc.viewport.bounds();
        let grab = handle
            .outline(handle.value, &s.camera, bounds)
            .and_then(|line| match handle.shape {
                HandleShape::Arrow { .. } => Some(line[0].midpoint(line[1])),
                HandleShape::Arc { .. } => line.last().copied(),
            })
            .and_then(|p| {
                s.camera
                    .world_to_screen(p.to_array().map(f64::from), bounds)
            });
        log::error!(
            "debug dump value handle: {:?}={} grab={grab:?} hover={} drag={:?}",
            handle.number,
            handle.value,
            s.value_handle_hover,
            s.value_drag.as_ref().map(|d| d.value),
        );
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

    /// Sketch pattern messages, `None` for names the pattern dialog does not take.
    fn debug_pattern_message(&self, head: &str, arg: &str) -> Option<Message> {
        use crate::part::sketch_patterns::{PatternField, PatternMessage};
        use crate::PatternKind;
        use modeling_module::operation::sketch_pattern::{AngleSpread, PatternValue};
        let open = self.doc.part.sketch_pattern.is_some();
        let nth_pattern = || {
            let (_, sketch) = self.active_sketch()?;
            Some(sketch.patterns.get(arg.parse::<usize>().ok()?)?.0)
        };
        let message = |m| Some(Message::SketchPattern(m));
        match head {
            "spattern" => message(PatternMessage::Open(match arg {
                "mirror" => PatternKind::Mirror,
                "linear" => PatternKind::Linear,
                "circular" => PatternKind::Circular,
                _ => return None,
            })),
            "spfield" => message(PatternMessage::Activate(match arg {
                "curves" => PatternField::Curves,
                "direction" => PatternField::Direction,
                "direction2" => PatternField::SecondDirection,
                "center" => PatternField::Center,
                "line" => PatternField::MirrorLine,
                _ => return None,
            })),
            "spsecond" => message(PatternMessage::SecondDirection(arg != "off")),
            "spspread" => message(PatternMessage::Spread(match arg {
                "step" => AngleSpread::Step,
                _ => AngleSpread::Total,
            })),
            "selpat" => {
                nth_pattern().map(|id| Message::Constraint(ConstraintMessage::SelectConstraint(id)))
            }
            "editpat" => nth_pattern().and_then(|id| message(PatternMessage::Edit(id))),
            "flip" if open => message(PatternMessage::Flip),
            "value" if open => {
                let (name, text) = arg.split_once('=').unwrap_or(("count", arg));
                let value = [
                    PatternValue::Count,
                    PatternValue::Spacing,
                    PatternValue::SecondCount,
                    PatternValue::SecondSpacing,
                    PatternValue::Angle,
                ]
                .into_iter()
                .find(|v| v.label().eq_ignore_ascii_case(&name.replace('_', " ")))?;
                Some(Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SketchPattern(value),
                    text.into(),
                )))
            }
            _ => None,
        }
    }

    /// Logs each reference image's corners and the calibration in progress.
    fn dump_images(&self) {
        let Some(s) = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
        else {
            return;
        };
        for (step, image) in s.model.iter().flat_map(|m| &m.0.images) {
            log::error!(
                "debug dump image: {step} corners={:?} opacity={}",
                image.corners.map(|c| [c.x, c.y, c.z]),
                image.opacity,
            );
        }
        if let Some(calibration) = &s.calibration {
            log::error!(
                "debug dump calibration: points={:?} measured={:?} typed={:?}",
                calibration.points,
                calibration.measured(),
                self.doc
                    .part
                    .calibration
                    .as_ref()
                    .and_then(|c| c.distance.as_ref()),
            );
        }
    }

    /// Logs the open draft's name and undo and redo depth, and the sketch tool.
    fn dump_draft(&self) {
        let session = self.session();
        log::error!(
            "debug dump draft: {:?} tool={:?} sketch={:?}",
            session
                .draft
                .as_ref()
                .map(|d| (d.step.name.clone(), d.history.len(), d.redo.len())),
            session.active_tool,
            session.active_sketch,
        );
    }

    /// Logs pick and selection state, including hover and selected names.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_dump(&self) {
        let state = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>();
        log::error!(
            "debug dump: active_field={:?} state={:?}",
            self.doc.part.active_field,
            state.as_ref().map(|s| (
                s.pick_mode,
                s.selected.len(),
                s.hovered.is_some(),
                s.sketch_selection.clone(),
                s.picked_regions.len(),
                s.tool_state.pending.len(),
            ))
        );
        if let Some(s) = &state {
            let dof = self.active_sketch().map(|(_, sketch)| {
                let solved = modeling_module::operation::sketch_solve::solve_sketch(&sketch, None);
                (solved.status, solved.state)
            });
            let constraints = self
                .active_sketch()
                .map(|(_, sketch)| sketch.constraints.len());
            log::error!(
                "debug dump sketch: armed={:?} picks={:?} selection={:?} hover={:?} at={:?} dof={dof:?} constraints={constraints:?}",
                self.armed_constraint(),
                s.constraint_picks,
                s.sketch_selection,
                s.sketch_hover,
                s.sketch_cursor,
            );
            if let Some((_, sketch)) = self.active_sketch() {
                for (i, (id, constraint)) in sketch.constraints.iter().enumerate() {
                    log::error!(
                        "debug dump constraint: {i} {} {}",
                        crate::part::constraint_tool::constraint_label(constraint),
                        if sketch.is_driven(*id) {
                            "driven"
                        } else {
                            "driving"
                        },
                    );
                }
            }
        }
        if let Some(s) = state {
            log::error!("debug dump hovered: {:?}", s.hovered);
            for pick in &s.selected {
                log::error!("debug dump selected: {:?} {:?}", pick.kind, pick.name);
            }
            if let Some(step) = s.selected_part {
                log::error!("debug dump selected: Part {step}");
            }
            if let Some((snap, near)) = s.hovered_snap {
                log::error!("debug dump snap under cursor: {snap:?} filled={near}");
            }
            for snap in &s.picked_snaps {
                log::error!("debug dump picked snap: {:?}", snap.point);
            }
            log::error!(
                "debug dump view cube: rect={:?} hover={:?} camera yaw={} pitch={} projection={:?}",
                view_cube::cube_rect(self.doc.viewport.bounds(), s.top_inset),
                s.view_cube_hover,
                s.camera.yaw,
                s.camera.pitch,
                s.camera.projection,
            );
            log::error!(
                "debug dump manipulator: {:?} hover={:?} drag={:?}",
                s.manipulator,
                s.manipulator_hover,
                s.manipulator_drag.as_ref().map(|d| (d.handle, d.value)),
            );
            self.dump_value_handle(&s);
        }
        if let Some(ModelingOperation::Joint(joint)) = self.draft().map(|d| &d.step.operation) {
            let field = |snap: &Option<Box<Snap>>| snap.as_ref().map(|s| self.snap_summary(s));
            log::error!(
                "debug dump joint: {:?} moving={:?} fixed={:?} offset={:?} angle={} flip={}",
                joint.kind,
                field(&joint.moving),
                field(&joint.fixed),
                joint.offset,
                joint.angle_deg,
                joint.flip,
            );
        }
        let built = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
            .build_session_with(
                self.session(),
                &modeling_workspace::inserts::ViewInputs::of_view(
                    &self.project_view,
                    self.doc.document_id,
                ),
            );
        for step in self.steps() {
            if let ModelingOperation::Insert(insert) = &step.operation {
                let bounds = built
                    .occurrences
                    .iter()
                    .find(|o| o.step == step.id)
                    .and_then(modeling_module::occurrence::Occurrence::placed)
                    .and_then(|(shape, _)| shape.bounding_box());
                log::error!(
                    "debug dump insert: {} grounded={} placement={:?} bounds={bounds:?}",
                    self.step_title(&step),
                    insert.grounded,
                    insert.placement,
                );
            }
        }
    }

    /// Maps a debug command name to an application message.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn debug_message(&self, name: &str) -> Option<Message> {
        let (head, arg) = name.split_once(':').unwrap_or((name, ""));
        if let Some(message) = self.debug_pattern_message(head, arg) {
            return Some(message);
        }
        let nth_step = |n: &str| {
            let steps = self.steps();
            n.parse::<usize>()
                .ok()
                .and_then(|i| steps.get(i).map(|s| s.id))
        };
        let nth_document = |n: &str| {
            let mut docs: Vec<(String, project::DocumentId)> = self
                .project_view
                .documents()
                .map(|d| (d.name().into_owned(), d.id))
                .collect();
            docs.sort();
            n.parse::<usize>()
                .ok()
                .and_then(|i| docs.get(i).map(|d| d.1))
        };
        Some(match head {
            "add" => Message::Draft(DraftMessage::AddStep(match arg {
                "sketch" => StepKind::Sketch,
                "extrude" => StepKind::Extrude,
                "fillet" => StepKind::Fillet,
                "chamfer" => StepKind::Chamfer,
                "hole" => StepKind::Hole,
                "datum" => StepKind::Datum,
                "shell" => StepKind::Shell,
                "revolve" => StepKind::Revolve,
                "sweep" => StepKind::Sweep,
                "loft" => StepKind::Loft,
                "pattern" => StepKind::Pattern,
                "insert" => StepKind::Insert,
                "joint" => StepKind::Joint,
                "move" => StepKind::Move,
                _ => return None,
            })),
            "joint" => Message::Draft(DraftMessage::AddStep(StepKind::Joint)),
            "measure" => Message::ToggleMeasure,
            "export" => Message::Export(match arg.split_once(':') {
                None => crate::part::export::ExportMessage::Open(None),
                Some((format, path)) => crate::part::export::ExportMessage::SaveTo(
                    crate::part::export::Format::from_extension(format)?,
                    path.into(),
                ),
            }),
            "jtype" => Message::Joint(JointMessage::SetJointKind(match arg {
                "rigid" => JointKind::Rigid,
                "revolute" => JointKind::Revolute,
                "slider" => JointKind::Slider,
                _ => return None,
            })),
            "raxis" => Message::Draft(DraftMessage::SetRevolveAxis(match arg {
                "x" => WorldAxis::X,
                "y" => WorldAxis::Y,
                "z" => WorldAxis::Z,
                _ => return None,
            })),
            "flip" if self.section_shown() => Message::Section(SectionMessage::ToggleFlip),
            "flip"
                if self.draft().is_some_and(|d| {
                    matches!(d.step.operation, ModelingOperation::ReferenceImage(_))
                }) =>
            {
                Message::ReferenceImage(crate::part::reference_images::ImageMessage::ToggleFlip)
            }
            "flip" => Message::Joint(JointMessage::ToggleJointFlip),
            "section" => Message::Section(match arg {
                "" => SectionMessage::Toggle,
                "pick" => SectionMessage::PickPlane,
                "off" => SectionMessage::Remove,
                "xy" => SectionMessage::OnPlane(Plane::XY),
                "yz" => SectionMessage::OnPlane(Plane::YZ),
                "xz" => SectionMessage::OnPlane(Plane::XZ),
                _ => return None,
            }),
            "looksright" => Message::AcceptRepair,
            "ground" => Message::Insert(InsertMessage::ToggleInsertGrounded),
            "move" if arg.is_empty() => Message::Insert(InsertMessage::MoveInsert),
            "move" => {
                let inserts: Vec<Uuid> = self
                    .steps()
                    .iter()
                    .filter(|s| matches!(s.operation, ModelingOperation::Insert(_)))
                    .map(|s| s.id)
                    .collect();
                Message::Step(StepMessage::EditStep(
                    *inserts.get(arg.parse::<usize>().ok()?)?,
                ))
            }
            "plane" => match arg {
                "face" => return self.picked_face_plane(),
                _ => Message::Draft(DraftMessage::SetSketchPlane(SketchPlane::World(
                    match arg {
                        "xy" => Plane::XY,
                        "yz" => Plane::YZ,
                        "xz" => Plane::XZ,
                        _ => return None,
                    },
                ))),
            },
            "tool" => Message::Sketch(SketchMessage::SetTool(match arg {
                "select" => SketchTool::Select,
                "line" => SketchTool::Line,
                "rect" => SketchTool::Rectangle,
                "circle" => SketchTool::Circle,
                "arc" => SketchTool::Arc,
                "trim" => SketchTool::Trim,
                "project" => SketchTool::Project,
                "extend" => SketchTool::Extend,
                _ => return None,
            })),
            "select" => Message::Step(StepMessage::EditStep(nth_step(arg)?)),
            "row" => Message::Step(StepMessage::SelectRow(nth_step(arg)?)),
            "eye" => Message::Panel(PanelMessage::ToggleStepVisibility(nth_step(arg)?)),
            "rename" => Message::Step(StepMessage::StartRename(
                crate::part::design_panel::RenameTarget::Step(nth_step(arg)?),
            )),
            "renametext" => Message::Step(StepMessage::RenameInput(arg.replace('_', " "))),
            "renamecommit" => Message::Step(StepMessage::CommitRename),
            "menu" => {
                let n: u16 = arg.parse().ok()?;
                Message::OpenMenu(
                    crate::part::design_panel::MenuTarget::Step(nth_step(arg)?),
                    iced::Point::new(
                        120.0,
                        32.0f32.mul_add(f32::from(n), crate::PANEL_TOP + 110.0),
                    ),
                )
            }
            "parammenu" => Message::OpenMenu(
                crate::part::design_panel::MenuTarget::Parameter(arg.into()),
                iced::Point::new(120.0, 600.0),
            ),
            "editparam" => Message::Params(ParamMessage::Edit(arg.into())),
            "paramname" => Message::Params(ParamMessage::NameInput(arg.into())),
            "paramexpr" => Message::Params(ParamMessage::ExpressionInput(arg.replace('_', " "))),
            "paramcommit" => Message::Params(ParamMessage::Commit),
            "delparam" => Message::Params(ParamMessage::AskDelete(arg.into())),
            "confirmdelparam" => Message::Params(ParamMessage::ConfirmDelete),
            "showuses" => Message::Params(ParamMessage::ShowUses(arg.into())),
            "tabkey" => Message::Number(NumberMessage::TabKey),
            "units" => {
                let units = self.units();
                let length = modeling_module::expression::LengthUnit::ALL
                    .into_iter()
                    .find(|l| l.suffix() == arg);
                let angle = modeling_module::expression::AngleUnit::ALL
                    .into_iter()
                    .find(|a| {
                        matches!(
                            (a, arg),
                            (modeling_module::expression::AngleUnit::Degree, "deg")
                                | (modeling_module::expression::AngleUnit::Radian, "rad")
                        )
                    });
                Message::Number(NumberMessage::SetUnits(
                    modeling_module::expression::Units {
                        length: length.unwrap_or(units.length),
                        angle: angle.unwrap_or(units.angle),
                    },
                ))
            }
            "title_menu" => Message::OpenMenu(
                crate::part::design_panel::MenuTarget::Title,
                iced::Point::new(
                    crate::part::design_panel::COLUMN_MARGIN,
                    crate::PANEL_TOP + self.title_height + 4.0,
                ),
            ),
            "docrename" => Message::Title(TitleMessage::StartDocRename),
            "part" | "partrename" | "parthide" | "partmenu" => {
                let parts = self
                    .doc
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| s.parts)
                    .unwrap_or_default();
                let part = parts.get(arg.parse::<usize>().ok()?)?.0.clone();
                match head {
                    "part" => Message::Panel(PanelMessage::SelectPart(part)),
                    "partrename" => Message::Step(StepMessage::StartRename(
                        crate::part::design_panel::RenameTarget::Part(part),
                    )),
                    "partmenu" => Message::OpenMenu(
                        crate::part::design_panel::MenuTarget::Part(part),
                        iced::Point::new(120.0, 500.0),
                    ),
                    _ => Message::Panel(PanelMessage::TogglePartVisibility(part)),
                }
            }
            "treekey" => Message::Step(StepMessage::TreeKey(match arg {
                "up" => crate::part::design_panel::TreeKey::Up,
                "down" => crate::part::design_panel::TreeKey::Down,
                "enter" => crate::part::design_panel::TreeKey::Edit,
                "f2" => crate::part::design_panel::TreeKey::Rename,
                "delete" => crate::part::design_panel::TreeKey::Delete,
                "h" => crate::part::design_panel::TreeKey::ToggleVisibility,
                _ => return None,
            })),
            "opendoc" => {
                let path = self.home_view.project_path()?.to_path_buf();
                let mut docs: Vec<(String, project::DocumentId)> = self
                    .project_view_of(&path)?
                    .documents()
                    .map(|d| (d.name().into_owned(), d.id))
                    .collect();
                docs.sort();
                let id = docs.get(arg.parse::<usize>().ok()?)?.1;
                Message::Home(HomeMessage::Explorer(ExplorerMessage::Activate(
                    crate::explorer::Item::Document(id),
                )))
            }
            "insert" => {
                Message::InsertPicker(crate::part::inserts::PickerMessage::Open(nth_document(arg)))
            }
            "insertsrc" => Message::Insert(InsertMessage::PickInsertSource(
                nth_document(arg)?,
                modeling_module::operation::insert::InsertTarget::Whole,
            )),
            "insertbody" => {
                let (doc, body) = arg.split_once(':')?;
                let doc = nth_document(doc)?;
                let body = self
                    .named_bodies(doc)
                    .get(body.parse::<usize>().ok()?)?
                    .0
                    .clone();
                Message::Insert(InsertMessage::PickInsertSource(
                    doc,
                    modeling_module::operation::insert::InsertTarget::Body(body),
                ))
            }
            "tab" => Message::Tab(TabMessage::Jump(arg.parse().ok()?)),
            "closetab" => Message::Tab(TabMessage::Close(
                arg.parse::<usize>().ok()?.checked_sub(1)?,
            )),
            "edit" => Message::Sketch(SketchMessage::EnterSketch(nth_step(arg)?)),
            "calibrate" => {
                Message::ReferenceImage(crate::part::reference_images::ImageMessage::Calibrate)
            }
            "value" if arg.starts_with("distance=") && self.doc.part.calibration.is_some() => {
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::Calibration,
                    arg["distance=".len()..].into(),
                ))
            }
            "value"
                if arg.starts_with("offset=")
                    && self.draft().is_some_and(|d| {
                        matches!(d.step.operation, ModelingOperation::Sketch(_))
                    }) =>
            {
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SketchOffset,
                    arg["offset=".len()..].into(),
                ))
            }
            "offsetcommit" => Message::Sketch(SketchMessage::CommitSketchOffset),
            "value" if self.section_shown() => {
                let (_, text) = arg.split_once('=').unwrap_or(("", arg));
                Message::Number(NumberMessage::NumberText(
                    crate::part::numbers::Field::SectionOffset,
                    text.into(),
                ))
            }
            "value" => {
                let (name, text) = arg.split_once('=').unwrap_or(("", arg));
                self.draft()
                    .and_then(|d| {
                        crate::part::numbers::Number::of(&d.step.operation)
                            .iter()
                            .find(|n| {
                                name.is_empty()
                                    || n.label().eq_ignore_ascii_case(&name.replace('_', " "))
                            })
                            .copied()
                    })
                    .map_or_else(
                        || Message::Draft(DraftMessage::ValueInput(text.into())),
                        |number| {
                            Message::Number(NumberMessage::NumberText(
                                crate::part::numbers::Field::Step(number),
                                text.into(),
                            ))
                        },
                    )
            }
            "field" | "clear" => {
                use crate::part::selection::PickField;
                let field = match arg {
                    "profiles" => PickField::Profiles,
                    "endface" => PickField::EndFace,
                    "edges" => PickField::Edges,
                    "faces" => PickField::OpenFaces,
                    "axis" => PickField::Axis,
                    "centers" => PickField::Centers,
                    "base" => PickField::BasePlane,
                    "features" => PickField::Features,
                    "mirror" => PickField::MirrorPlane,
                    "plane" => PickField::ImagePlane,
                    "paxis" => PickField::PatternAxis,
                    "pdir" => PickField::PatternDirection,
                    "path" => PickField::Path,
                    "sections" => PickField::Sections,
                    "moving" => PickField::MovingSnap,
                    "fixed" => PickField::FixedSnap,
                    "body" => PickField::MoveBody,
                    _ => return None,
                };
                if head == "field" {
                    Message::Draft(DraftMessage::ActivateField(field))
                } else {
                    Message::Draft(DraftMessage::ClearField(field))
                }
            }
            "extent" => Message::Draft(DraftMessage::SetExtrudeExtent(match arg {
                "blind" => ExtentKind::Blind,
                "symmetric" => ExtentKind::Symmetric,
                "through" => ExtentKind::ThroughAll,
                "toface" => ExtentKind::UpToFace,
                _ => return None,
            })),
            "emode" => Message::Draft(DraftMessage::SetExtrudeMode(match arg {
                "add" => ExtrudeMode::Add,
                "subtract" => ExtrudeMode::Subtract,
                "newbody" => ExtrudeMode::NewBody,
                _ => return None,
            })),
            "constraint" => Message::Constraint(ConstraintMessage::ConstraintButton(
                crate::part::constraint_tool::KINDS
                    .into_iter()
                    .find(|kind| constrain::name(*kind).eq_ignore_ascii_case(arg))?,
            )),
            "dim" => {
                let (_, sketch) = self.active_sketch()?;
                let dims: Vec<Uuid> = sketch
                    .constraints
                    .iter()
                    .filter(|(_, c)| {
                        matches!(
                            c,
                            SketchConstraint::Distance { .. }
                                | SketchConstraint::PointLineDistance { .. }
                                | SketchConstraint::Radius { .. }
                                | SketchConstraint::Angle { .. }
                        )
                    })
                    .map(|(i, _)| *i)
                    .collect();
                Message::Constraint(ConstraintMessage::SelectDimension(
                    *dims.get(arg.parse::<usize>().ok()?)?,
                ))
            }
            "selcon" => {
                let (_, sketch) = self.active_sketch()?;
                Message::Constraint(ConstraintMessage::SelectConstraint(
                    sketch.constraints.get(arg.parse::<usize>().ok()?)?.0,
                ))
            }
            "delcon" => Message::Constraint(ConstraintMessage::DeleteConstraint),
            "hovercon" => {
                let (_, sketch) = self.active_sketch()?;
                Message::Sketch(SketchMessage::HoverGlyph(Some(
                    sketch.constraints.get(arg.parse::<usize>().ok()?)?.0,
                )))
            }
            "dimval" => Message::Number(NumberMessage::NumberText(
                crate::part::numbers::Field::Dimension,
                arg.into(),
            )),
            "save" => Message::File(FileMessage::FlushProject),
            "docname" => Message::Title(TitleMessage::DocRenameDraft(arg.into())),
            "doccommit" => Message::Title(TitleMessage::CommitDocRename),
            "home" => Message::Home(HomeMessage::Show),
            "newproject" => Message::Home(HomeMessage::CreateProject(arg.into())),
            "exportproject" => {
                let (index, target) = arg.split_once(':')?;
                let path = self
                    .home_listing
                    .projects
                    .get(index.parse::<usize>().ok()?)?;
                Message::ExportProjectTo(path.path.clone(), target.into())
            }
            "renameproject" => Message::Home(HomeMessage::StartRenameProject(
                self.home_listing
                    .projects
                    .get(arg.parse::<usize>().ok()?)?
                    .path
                    .clone(),
            )),
            "openproject" => Message::Home(HomeMessage::OpenProject(
                self.home_listing
                    .projects
                    .get(arg.parse::<usize>().ok()?)?
                    .path
                    .clone(),
            )),
            "newdoc" if arg.is_empty() => Message::Home(HomeMessage::Explorer(
                ExplorerMessage::NewDocument(project::FolderPath::Root),
            )),
            "newdoc" => Message::Home(HomeMessage::Explorer(ExplorerMessage::NewDocument(
                project::FolderPath::Path(project::Path::try_from(format!("/{arg}")).ok()?),
            ))),
            "expand" => Message::Home(HomeMessage::Explorer(ExplorerMessage::ToggleFolder(
                project::Path::try_from(format!("/{arg}")).ok()?,
            ))),
            "newfolder" => Message::Home(HomeMessage::Explorer(ExplorerMessage::CreateFolder(
                project::FolderPath::Root,
                arg.into(),
            ))),
            "draft" => Message::Home(HomeMessage::DraftInput(arg.replace('_', " "))),
            "submitdraft" => Message::Home(HomeMessage::SubmitDraft),
            "search" => Message::Home(HomeMessage::Search(SearchMessage::Input(
                arg.replace('_', " "),
            ))),
            "searchdown" => Message::Home(HomeMessage::Search(SearchMessage::Move(1))),
            "searchenter" => Message::Home(HomeMessage::Search(SearchMessage::Submit)),
            "nav" => self.breadcrumb().get(arg.parse::<usize>().ok()?)?.1.clone(),
            "dimcommit" => Message::Sketch(SketchMessage::CommitRuler),
            "escape" => Message::Escape,
            "accept" | "finish" => Message::Step(StepMessage::AcceptStep),
            "cancel" => Message::Step(StepMessage::CancelStep),
            "undo" => Message::Undo,
            "fit" => Message::FitView,
            "projection" => Message::ToggleProjection,
            "lookat" => Message::LookAt,
            "slice" => Message::Sketch(SketchMessage::SketchSlice(arg != "off")),
            "view" => Message::SetView(match arg {
                "front" => StandardView::Front,
                "back" => StandardView::Back,
                "top" => StandardView::Top,
                "bottom" => StandardView::Bottom,
                "left" => StandardView::Left,
                "right" => StandardView::Right,
                "iso" => StandardView::Iso,
                _ => return None,
            }),
            "redo" => Message::Redo,
            "delete" => Message::Step(StepMessage::DeleteStep),
            _ => return None,
        })
    }
}
