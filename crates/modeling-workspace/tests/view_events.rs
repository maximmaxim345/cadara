//! The modeling view driven through a real `viewport::Viewport`, as iced feeds the shader widget.

use iced::widget::shader::Program;
use iced::{mouse, Point, Rectangle};
use model_cache::ModelCache;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use modeling_workspace::viewport::{ModelingViewportPlugin, SharedCache};
use project::{ChangeBuilder, Project};
use std::sync::Arc;
use uuid::Uuid;

const VIEW: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1200.0,
    height: 800.0,
};

/// A 60 by 60 plate, 10 thick, with a 3 by 3 grid of holes.
fn plate() -> (Project, project::DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).expect("an empty project replays");
    let mut cb = ChangeBuilder::from(&view);
    let mut doc = view.create_document::<ModelingModule>(&mut cb, "/plate".try_into().unwrap());
    let id = doc.primary;
    let mut data = doc.primary_data::<ModelingModule>();
    let mut sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    let mut next = 0u128;
    let mut point = |sketch: &mut Sketch, x: f64, y: f64| {
        next += 1;
        let id = Uuid::from_u128(0x5000_0000 + next);
        sketch.points.push((
            id,
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
        id
    };
    let corners =
        [(0.0, 0.0), (60.0, 0.0), (60.0, 60.0), (0.0, 60.0)].map(|(x, y)| point(&mut sketch, x, y));
    let mut entities = Vec::new();
    for i in 0..4 {
        entities.push(SketchEntity::Line {
            start: corners[i],
            end: corners[(i + 1) % 4],
        });
    }
    for i in 0..3 {
        for j in 0..3 {
            let center = point(
                &mut sketch,
                f64::from(i).mul_add(20.0, 10.0),
                f64::from(j).mul_add(20.0, 10.0),
            );
            entities.push(SketchEntity::Circle {
                center,
                radius: 3.0,
            });
        }
    }
    for (i, entity) in entities.into_iter().enumerate() {
        sketch
            .entities
            .push((Uuid::from_u128(0x6000_0000 + i as u128), entity));
    }
    let steps = [
        (1, "Sketch 1", ModelingOperation::Sketch(sketch)),
        (
            2,
            "Extrude 1",
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(1),
                extent: ExtrudeExtent::Blind { depth: 10.0 },
                picked_mode: Some(ExtrudeMode::Add),
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
            }),
        ),
    ];
    for (id, name, operation) in steps {
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: name.to_string(),
            operation,
            part_number: None,
        }));
    }
    project.apply_changes(cb, &reg).expect("the plate applies");
    (project, id)
}

/// A viewport of the plate as a tab shows it, framed.
fn framed_plate() -> viewport::Viewport {
    let (project, data) = plate();
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let mut viewport = viewport::Viewport::new(view);
    viewport
        .pipeline
        .add_dynamic_plugin(
            viewport::DynamicViewportPlugin::new(
                ModelingViewportPlugin {
                    data_uuid: data,
                    cache: SharedCache(Arc::new(ModelCache::new())),
                    embedding: workspace::Embedding::default(),
                }
                .into(),
            )
            .expect("the modeling plugin is a viewport plugin"),
        )
        .expect("a fresh pipeline takes one plugin");
    redraw(&viewport);
    viewport
        .state
        .with_plugin_state_mut(ModelingViewportState::fit_all);
    redraw(&viewport);
    viewport
}

/// Feeds `event` with the pointer at `at`, returning whether the view published a change.
fn feed(viewport: &viewport::Viewport, event: iced::Event, at: Point) -> bool {
    viewport
        .program(())
        .update(&mut (), &event, VIEW, mouse::Cursor::Available(at))
        .and_then(|action| action.into_inner().0)
        .is_some()
}

fn redraw(viewport: &viewport::Viewport) -> bool {
    feed(
        viewport,
        iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )),
        Point::new(-10.0, -10.0),
    )
}

fn moved(viewport: &viewport::Viewport, at: Point) -> bool {
    feed(
        viewport,
        iced::Event::Mouse(mouse::Event::CursorMoved { position: at }),
        at,
    )
}

fn state(viewport: &viewport::Viewport) -> Arc<ModelingViewportState> {
    viewport.state.plugin_state().expect("the view has drawn")
}

/// The screen point of the plate's top face between holes.
fn on_top(viewport: &viewport::Viewport) -> Point {
    state(viewport)
        .view
        .camera
        .world_to_screen([30.0, 20.0, 10.0], VIEW)
        .expect("the top face is in view")
}

#[test]
fn only_events_that_change_the_view_publish() {
    let viewport = framed_plate();
    assert!(
        !redraw(&viewport),
        "a frame with nothing moving changes nothing"
    );
    let top = on_top(&viewport);
    assert!(moved(&viewport, top), "moving onto the plate hovers it");
    assert!(state(&viewport).view.hovered.is_some());
    assert!(
        !moved(&viewport, top),
        "the pointer resting changes nothing"
    );
    assert!(!redraw(&viewport));
}

#[test]
fn a_click_publishes_its_pick_to_readers() {
    let viewport = framed_plate();
    let top = on_top(&viewport);
    moved(&viewport, top);
    let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let release = iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    feed(&viewport, press, top);
    assert!(feed(&viewport, release, top));
    assert_eq!(state(&viewport).view.selected.len(), 1);
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.selected.clear());
    assert!(
        state(&viewport).view.selected.is_empty(),
        "reads see the application's write"
    );
}

#[test]
fn pointer_events_keep_the_drawn_model() {
    let viewport = framed_plate();
    let model = state(&viewport)
        .view
        .model
        .clone()
        .expect("the plate built");
    let top = on_top(&viewport);
    moved(&viewport, top);
    moved(&viewport, Point::new(top.x + 40.0, top.y + 25.0));
    redraw(&viewport);
    let after = state(&viewport)
        .view
        .model
        .clone()
        .expect("the plate stays built");
    assert!(
        Arc::ptr_eq(&model.0, &after.0),
        "the model node is not run again for pointer events"
    );
}
