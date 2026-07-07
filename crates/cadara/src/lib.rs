#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

use iced::{time, Subscription};
use modeling_module::operation::sketch_solve::solve_sketch;
use modeling_module::operation::Operation;
use modeling_module::operation::{
    extrude::{Extrude, ExtrudeDirection, ExtrudeMode, RegionSelection},
    fillet::{Fillet, FilletTarget},
    sketch::{Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint},
    ModelingOperation,
};
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use sketch_solver::{ConstraintState, SolveStatus};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Workspace;

pub mod ui;

struct App {
    viewport: viewport::Viewport,
    project: project::Project,
    project_view: Arc<project::ProjectView>,
    reg: project::ModuleRegistry,
    data_uuid: project::DataId,
    /// Dimension value field contents.
    dimension_input: String,
    /// Dimensional constraint currently being edited.
    selected_dimension: Option<Uuid>,
    /// Step selected in the feature tree.
    selected_step: Option<Uuid>,
    /// Rename field contents for the selected step.
    rename_draft: String,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    EnterSketch(Uuid),
    LeaveSketch,
    SetTool(SketchTool),
    /// Adds a constraint built from the current sketch selection, then
    /// re-solves and commits the moved points.
    AddConstraint(SketchConstraint),
    SelectDimension(Uuid),
    DimensionInput(String),
    CommitDimension,
    SelectStep(Uuid),
    MoveStepUp,
    MoveStepDown,
    DeleteStep,
    RenameDraft(String),
    CommitRename,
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
            dimension_input: String::new(),
            selected_dimension: None,
            selected_step: None,
            rename_draft: String::new(),
        }
    }

    /// Commits one persistent transaction and refreshes the project view.
    fn commit_tx(&mut self, tx: ModelingTransaction) {
        self.commit(|data, cb| {
            data.apply_persistent(tx, cb);
        });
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
            Message::AddConstraint(constraint) => {
                self.commit_sketch_change_with_resolve(SketchChange::AddConstraint {
                    id: Uuid::new_v4(),
                    constraint,
                });
            }
            Message::SelectDimension(id) => {
                self.selected_dimension = Some(id);
                self.dimension_input = self
                    .active_sketch()
                    .and_then(|(_, sketch)| dimension_value(&sketch, id))
                    .map(|v| format!("{v}"))
                    .unwrap_or_default();
            }
            Message::DimensionInput(text) => self.dimension_input = text,
            Message::SelectStep(_)
            | Message::MoveStepUp
            | Message::MoveStepDown
            | Message::DeleteStep => self.update_tree(&message),
            Message::RenameDraft(text) => self.rename_draft = text,
            Message::CommitRename => {
                if let Some(id) = self.selected_step {
                    if !self.rename_draft.is_empty() {
                        self.commit_tx(ModelingTransaction::Rename(
                            modeling_module::persistent_data::Rename {
                                id,
                                new_name: self.rename_draft.clone(),
                            },
                        ));
                    }
                }
            }
            Message::CommitDimension => {
                let (Some(id), Ok(value)) =
                    (self.selected_dimension, self.dimension_input.parse::<f64>())
                else {
                    return;
                };
                self.commit_sketch_change_with_resolve(SketchChange::SetConstraintValue {
                    id,
                    value,
                });
            }
        }
    }

    /// Applies a sketch change plus the `MovePoint`s that keep the geometry
    /// satisfying its constraints, in one undo step.
    fn commit_sketch_change_with_resolve(&mut self, change: SketchChange) {
        if let Some((step_id, mut sketch)) = self.active_sketch() {
            sketch.apply_change(change.clone());
            let moves = converged_moves(&sketch);
            self.commit(|data, cb| {
                data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                for change in moves {
                    data.apply_persistent(ModelingTransaction::EditSketch { step_id, change }, cb);
                }
            });
        }
    }

    /// Feature-tree message handling: select, reorder, delete.
    fn update_tree(&mut self, message: &Message) {
        match message {
            Message::SelectStep(id) => {
                self.selected_step = Some(*id);
                self.rename_draft = self
                    .steps()
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
            }
            Message::MoveStepUp | Message::MoveStepDown => {
                let steps = self.steps();
                let Some(index) = steps.iter().position(|s| Some(s.id) == self.selected_step)
                else {
                    return;
                };
                let target = if matches!(message, Message::MoveStepUp) {
                    ui::tree::reorder_up_target(&steps, index)
                } else {
                    ui::tree::reorder_down_target(&steps, index)
                };
                if let Some(before) = target {
                    self.commit_tx(ModelingTransaction::Reorder(
                        modeling_module::persistent_data::Reorder {
                            id: steps[index].id,
                            before,
                        },
                    ));
                }
            }
            Message::DeleteStep => {
                if let Some(id) = self.selected_step.take() {
                    self.commit_tx(ModelingTransaction::Delete(
                        modeling_module::persistent_data::Delete { id },
                    ));
                }
            }
            _ => {}
        }
    }

    /// Steps of the model, cloned from the project view.
    fn steps(&self) -> Vec<modeling_module::persistent_data::Step> {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap()
            .persistent
            .steps()
            .to_vec()
    }

    /// The sketch currently being edited, cloned from the project view.
    fn active_sketch(&self) -> Option<(Uuid, Sketch)> {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.data_uuid)
            .unwrap();
        let step_id = data.session_data.active_sketch?;
        data.persistent
            .steps()
            .iter()
            .find(|s| s.id == step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, sk.clone()))
                }
                _ => None,
            })
    }

    fn view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, row, text};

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
            // The feature tree is the entry point for editing steps.
            row![text("CADara")].spacing(4).into()
        };
        let toolbar: iced::Element<'_, Message> = session
            .active_sketch
            .map_or_else(model_toolbar, sketch_toolbar);

        // Constraint buttons, solver status, and dimension editing while a
        // sketch is open.
        let sketch_panel: Option<iced::Element<'_, Message>> = self
            .active_sketch()
            .map(|(_, sketch)| self.sketch_panel(&sketch));

        let main_column: iced::Element<'_, Message> = match sketch_panel {
            Some(panel) => iced::widget::column!(toolbar, panel, viewport_shader).into(),
            None => iced::widget::column!(toolbar, viewport_shader).into(),
        };
        iced::widget::row![self.tree_panel(), main_column].into()
    }

    /// Left panel: scrollable step list with rename/reorder/delete controls.
    fn tree_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, scrollable, text, text_input};

        let mut list = column![].spacing(2);
        for step in self.steps() {
            let kind = match step.operation {
                modeling_module::operation::ModelingOperation::Sketch(_) => "Sketch",
                modeling_module::operation::ModelingOperation::Extrude(_) => "Extrude",
                modeling_module::operation::ModelingOperation::Fillet(_) => "Fillet",
            };
            let selected = Some(step.id) == self.selected_step;
            let marker = if selected { "> " } else { "" };
            list = list.push(
                button(text(format!("{marker}{} [{kind}]", step.name)).size(13))
                    .on_press(Message::SelectStep(step.id))
                    .width(iced::Length::Fill),
            );
            if selected {
                let mut controls = row![
                    button(text("up").size(12)).on_press(Message::MoveStepUp),
                    button(text("down").size(12)).on_press(Message::MoveStepDown),
                    button(text("x").size(12)).on_press(Message::DeleteStep),
                ]
                .spacing(2);
                if matches!(
                    step.operation,
                    modeling_module::operation::ModelingOperation::Sketch(_)
                ) {
                    controls = controls.push(
                        button(text("Edit sketch").size(12))
                            .on_press(Message::EnterSketch(step.id)),
                    );
                }
                list = list.push(controls);
                list = list.push(
                    text_input("name", &self.rename_draft)
                        .on_input(Message::RenameDraft)
                        .on_submit(Message::CommitRename)
                        .size(13),
                );
            }
        }
        container(scrollable(list))
            .width(240)
            .height(iced::Length::Fill)
            .padding(4)
            .into()
    }

    /// Constraint buttons, solver status, and dimension editing.
    fn sketch_panel(&self, sketch: &Sketch) -> iced::Element<'_, Message> {
        use iced::widget::{button, row, text};

        let selection = self
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.sketch_selection)
            .unwrap_or_default();
        let constraint_row = constraint_buttons(sketch, &selection);

        let solved = solve_sketch(sketch, None);
        let status = match (solved.status, solved.state) {
            (SolveStatus::Inconsistent, _) => "Conflicting constraints".to_string(),
            (_, Some(ConstraintState::UnderConstrained { dof })) => {
                format!("Under-constrained ({dof} degrees of freedom)")
            }
            (_, Some(ConstraintState::FullyConstrained)) => "Fully constrained".into(),
            (_, Some(ConstraintState::Redundant)) => "Redundant constraints".into(),
            (_, None) => String::new(),
        };

        let mut dimensions = row![].spacing(4);
        for (id, constraint) in &sketch.constraints {
            let label = match constraint {
                SketchConstraint::Distance { value, .. } => format!("Distance {value:.3}"),
                SketchConstraint::Radius { value, .. } => format!("Radius {value:.3}"),
                SketchConstraint::Angle { radians, .. } => {
                    format!("Angle {:.1}", radians.to_degrees())
                }
                _ => continue,
            };
            dimensions = dimensions
                .push(button(text(label).size(12)).on_press(Message::SelectDimension(*id)));
        }
        if self.selected_dimension.is_some() {
            dimensions = dimensions.push(
                iced::widget::text_input("value", &self.dimension_input)
                    .on_input(Message::DimensionInput)
                    .on_submit(Message::CommitDimension)
                    .width(100),
            );
        }

        iced::widget::column![constraint_row, text(status).size(12), dimensions]
            .spacing(2)
            .into()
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

/// Solves the sketch and returns `MovePoint`s for the converged positions.
fn converged_moves(sketch: &Sketch) -> Vec<SketchChange> {
    let solved = solve_sketch(sketch, None);
    if solved.status != SolveStatus::Converged {
        return Vec::new();
    }
    solved
        .positions
        .into_iter()
        .filter(|(id, pos)| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, p)| (p.pos.x - pos.x).hypot(p.pos.y - pos.y) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id, pos })
        .collect()
}

/// Current value of a dimensional constraint.
fn dimension_value(sketch: &Sketch, id: Uuid) -> Option<f64> {
    sketch
        .constraints
        .iter()
        .find(|(i, _)| *i == id)
        .and_then(|(_, c)| match c {
            SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                Some(*value)
            }
            SketchConstraint::Angle { radians, .. } => Some(*radians),
            _ => None,
        })
}

/// Constraint buttons enabled by the current selection shape.
#[allow(clippy::too_many_lines)]
fn constraint_buttons<'a>(sketch: &Sketch, selection: &[SketchPick]) -> iced::Element<'a, Message> {
    use iced::widget::{button, row, text};

    let points: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Point(id) => Some(*id),
            SketchPick::Entity(_) => None,
        })
        .collect();
    let entity_kind = |id: &Uuid| {
        sketch
            .entities
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, e)| e.clone())
    };
    let lines: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(entity_kind(id), Some(SketchEntity::Line { .. })) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let rounds: Vec<Uuid> = selection
        .iter()
        .filter_map(|p| match p {
            SketchPick::Entity(id)
                if matches!(
                    entity_kind(id),
                    Some(SketchEntity::Circle { .. } | SketchEntity::Arc { .. })
                ) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    let point_pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };

    let mut items: Vec<iced::Element<'a, Message>> = Vec::new();
    let mut add = |label: &'static str, constraint: Option<SketchConstraint>| {
        let mut b = button(text(label).size(12));
        if let Some(constraint) = constraint {
            b = b.on_press(Message::AddConstraint(constraint));
        }
        items.push(b.into());
    };

    add(
        "Coincident",
        (points.len() == 2).then(|| SketchConstraint::Coincident {
            a: points[0],
            b: points[1],
        }),
    );
    add(
        "Horizontal",
        (lines.len() == 1).then(|| SketchConstraint::Horizontal { line: lines[0] }),
    );
    add(
        "Vertical",
        (lines.len() == 1).then(|| SketchConstraint::Vertical { line: lines[0] }),
    );
    add(
        "Parallel",
        (lines.len() == 2).then(|| SketchConstraint::Parallel {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Perpendicular",
        (lines.len() == 2).then(|| SketchConstraint::Perpendicular {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Equal",
        (lines.len() == 2).then(|| SketchConstraint::EqualLength {
            a: lines[0],
            b: lines[1],
        }),
    );
    add(
        "Tangent",
        ((lines.len() == 1 && rounds.len() == 1) || rounds.len() == 2).then(|| {
            if rounds.len() == 2 {
                SketchConstraint::Tangent {
                    a: rounds[0],
                    b: rounds[1],
                }
            } else {
                SketchConstraint::Tangent {
                    a: lines[0],
                    b: rounds[0],
                }
            }
        }),
    );
    add(
        "Distance",
        (points.len() == 2)
            .then(|| {
                let (a, b) = (point_pos(&points[0])?, point_pos(&points[1])?);
                Some(SketchConstraint::Distance {
                    a: points[0],
                    b: points[1],
                    value: (a.x - b.x).hypot(a.y - b.y),
                })
            })
            .flatten(),
    );
    add(
        "Radius",
        (rounds.len() == 1)
            .then(|| {
                let radius = match entity_kind(&rounds[0])? {
                    SketchEntity::Circle { radius, .. } => radius,
                    SketchEntity::Arc { center, start, .. } => {
                        let (c, s) = (point_pos(&center)?, point_pos(&start)?);
                        (c.x - s.x).hypot(c.y - s.y)
                    }
                    SketchEntity::Line { .. } => return None,
                };
                Some(SketchConstraint::Radius {
                    entity: rounds[0],
                    value: radius,
                })
            })
            .flatten(),
    );
    row(items).spacing(4).into()
}
