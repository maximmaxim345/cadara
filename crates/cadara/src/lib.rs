#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use iced::{time, Subscription};
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeDirection, ExtrudeMode, RegionSelection},
    fillet::{Fillet, FilletTarget},
    sketch::{Plane, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPoint},
    ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

struct App {
    viewport: viewport::Viewport,
    project: project::Project,
    project_view: Arc<project::ProjectView>,
    reg: project::ModuleRegistry,
    data_uuid: project::DataId,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy)]
enum Message {
    Tick,
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
}

fn square_xy() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let point_ids: Vec<Uuid> = corners.iter().map(|_| Uuid::new_v4()).collect();
    let points = corners
        .iter()
        .zip(&point_ids)
        .enumerate()
        .map(|(i, ((x, y), id))| {
            (
                *id,
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: i == 0,
                },
            )
        })
        .collect();
    let line_ids: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    let entities = (0..4)
        .map(|i| {
            (
                line_ids[i],
                SketchEntity::Line {
                    start: point_ids[i],
                    end: point_ids[(i + 1) % 4],
                },
            )
        })
        .collect();
    let constraints = vec![
        (
            Uuid::new_v4(),
            SketchConstraint::Horizontal { line: line_ids[0] },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Horizontal { line: line_ids[2] },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Vertical { line: line_ids[1] },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Vertical { line: line_ids[3] },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Distance {
                a: point_ids[0],
                b: point_ids[1],
                value: 1.0,
            },
        ),
        (
            Uuid::new_v4(),
            SketchConstraint::Distance {
                a: point_ids[0],
                b: point_ids[3],
                value: 1.0,
            },
        ),
    ];
    Sketch {
        plane: Plane::XY,
        points,
        entities,
        constraints,
    }
}

impl App {
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let project_view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&project_view);

        let mut doc = project_view.create_document(&mut cb, "/doc".try_into().unwrap());
        let mut data = doc.create_data::<ModelingModule>();
        let data_uuid = *data;

        let sketch_id = Uuid::new_v4();
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: sketch_id,
            before: None,
            name: "sketch".into(),
            operation: ModelingOperation::Sketch(square_xy()),
        }));
        let extrude_id = Uuid::new_v4();
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: extrude_id,
            before: None,
            name: "extrude".into(),
            operation: ModelingOperation::Extrude(Extrude {
                sketch_id,
                depth: 0.3,
                direction: ExtrudeDirection::Normal,
                mode: ExtrudeMode::Add,
                regions: RegionSelection::All,
            }),
        }));
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: Uuid::new_v4(),
            before: None,
            name: "fillet".into(),
            operation: ModelingOperation::Fillet(Fillet {
                radius: 0.1,
                target: FilletTarget::WholeBody,
            }),
        }));
        project.apply_changes(cb, &reg).unwrap();

        let project_view = Arc::new(project.create_view(&reg).unwrap());

        let mut viewport = viewport::Viewport::new(project_view.clone());
        let workspace = modeling_workspace::ModelingWorkspace { data_uuid };
        // TODO: this should dynamically select the first fitting plugin
        let plugin = workspace.viewport_plugins()[0].clone();
        viewport.pipeline.add_dynamic_plugin(plugin).unwrap();
        Self {
            viewport,
            project,
            project_view,
            reg,
            data_uuid,
        }
    }

    /// Commits one batch of recorded changes and refreshes the project view.
    fn commit(
        &mut self,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// The session state as seen by the current project view.
    fn session(&self) -> modeling_module::session_data::SessionData {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .session_data
            .clone()
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Tick => {
                // Drain sketch transactions produced by viewport gestures and
                // commit them through the normal change pipeline (one tick of
                // latency, imperceptible).
                let drained = self
                    .viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        std::mem::take(&mut s.pending_changes)
                    })
                    .unwrap_or_default();
                if !drained.is_empty() {
                    self.commit(|data, cb| {
                        for (sketch_id, change) in drained {
                            data.apply_persistent(
                                ModelingTransaction::EditSketch {
                                    step_id: sketch_id,
                                    change,
                                },
                                cb,
                            );
                        }
                    });
                }
                // Ticks also drive redraws: Program::update mutates camera state
                // through a Mutex but does not request a redraw on its own, so
                // without them rotation, panning and resize never reach the screen.
                self.viewport.update(self.project_view.clone());
            }
            Message::EnterSketch(step_id) => {
                self.commit(|data, cb| {
                    data.apply_session(SessionChange::EnterSketch(step_id), cb);
                });
            }
            Message::LeaveSketch => {
                self.commit(|data, cb| {
                    data.apply_session(SessionChange::LeaveSketch, cb);
                });
            }
            Message::SetTool(tool) => {
                self.commit(|data, cb| {
                    data.apply_session(SessionChange::SetTool(tool), cb);
                });
            }
        }
    }

    fn view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, pick_list, row, text};

        let viewport_shader = iced::widget::shader(&self.viewport)
            .width(iced::Length::Fill)
            .height(iced::Length::Fill);

        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let session = self.session();

        let sketch_toolbar = |active: Uuid| -> iced::Element<'_, Message> {
            let tool_button = |label, tool| {
                let mut b = button(text(label));
                if session.active_tool != tool {
                    b = b.on_press(Message::SetTool(tool));
                }
                b
            };
            row![
                tool_button("Select", SketchTool::Select),
                tool_button("Line", SketchTool::Line),
                tool_button("Rect", SketchTool::Rectangle),
                tool_button("Circle", SketchTool::Circle),
                tool_button("Arc", SketchTool::Arc),
                button(text("Finish sketch")).on_press(Message::LeaveSketch),
                text(
                    data.persistent
                        .steps()
                        .iter()
                        .find(|s| s.id == active)
                        .map_or_else(|| "?".into(), |s| s.name.clone())
                ),
            ]
            .spacing(4)
            .into()
        };
        let model_toolbar = || -> iced::Element<'_, Message> {
            let sketches: Vec<SketchChoice> = data
                .persistent
                .steps()
                .iter()
                .filter(|s| {
                    matches!(
                        s.operation,
                        modeling_module::operation::ModelingOperation::Sketch(_)
                    )
                })
                .map(|s| SketchChoice {
                    id: s.id,
                    name: s.name.clone(),
                })
                .collect();
            row![
                text("Edit sketch:"),
                pick_list(sketches, None::<SketchChoice>, |choice| {
                    Message::EnterSketch(choice.id)
                })
            ]
            .spacing(4)
            .into()
        };
        let toolbar: iced::Element<'_, Message> = session
            .active_sketch
            .map_or_else(model_toolbar, sketch_toolbar);

        iced::widget::column!(toolbar, viewport_shader).into()
    }

    #[expect(clippy::unused_self, reason = "iced subscription takes &self")]
    fn subscription(&self) -> Subscription<Message> {
        time::every(time::Duration::from_millis(20)).map(|_| Message::Tick)
    }
}

/// Initializes and runs `CADara`.
///
/// Sets up logging and runs the application. This function must only be called once.
///
/// # Panics
///
/// Panics if `iced::application::run` fails.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn run_cadara() {
    #[cfg(target_arch = "wasm32")]
    {
        console_log::init().expect("Initialize logger");
        std::panic::set_hook(Box::new(console_error_panic_hook::hook));
        wasm_libc::init();
    }

    #[cfg(not(target_arch = "wasm32"))]
    tracing_subscriber::fmt::init();

    iced::application(App::new, App::update, App::view)
        .title("CADara")
        .subscription(App::subscription)
        .run()
        .unwrap();
}

/// One sketch step offered in the toolbar's pick list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SketchChoice {
    id: Uuid,
    name: String,
}

impl std::fmt::Display for SketchChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name)
    }
}
