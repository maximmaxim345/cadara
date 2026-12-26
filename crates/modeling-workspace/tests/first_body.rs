mod common;

use glam::Vec3;
use model_mesh::mesh_cache::SharedModel;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh, UpdateStateNode};
use modeling_workspace::viewport::sketch_overlay::SketchDrawData;
use modeling_workspace::viewport::state::{DrawnPoints, ModelingViewportState};
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;
use viewport::{ProjectState, ViewportEvent};

const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 0.0,
    y: 0.0,
    width: 1000.0,
    height: 600.0,
};

/// A project holding one empty part, as the view reads it.
fn empty_part() -> (ProjectState, project::DataId) {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut proj = project::Project::new();
    let view = proj.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let data = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap())
        .primary;
    proj.apply_changes(cb, &reg).unwrap();
    let (tracked, _recorder) =
        project::TrackedProjectView::new(Arc::new(proj.create_view(&reg).unwrap()));
    (ProjectState::new(tracked), data)
}

/// A 10 mm square extruded 2 mm.
fn plate() -> PersistentData {
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                let pos = Point2D::new(x, y);
                (Uuid::from_u128(1 + i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                let (start, end) = (Uuid::from_u128(1 + i), Uuid::from_u128(1 + (i + 1) % 4));
                (Uuid::from_u128(11 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(100),
        extent: ExtrudeExtent::Blind { depth: 2.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (100, ModelingOperation::Sketch(sketch)),
        (101, ModelingOperation::Extrude(extrude)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: format!("Step {id}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

/// Runs one pointer move over the view drawing `mesh`, whose scene spans `bounds`.
fn update(
    state: &ModelingViewportState,
    (project, data): &(ProjectState, project::DataId),
    mesh: &Arc<RichMesh>,
    bounds: Option<(Vec3, Vec3)>,
) -> ModelingViewportState {
    UpdateStateNode { data_uuid: *data }.run(
        &ViewportEvent::new(
            iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: iced::Point::new(10.0, 10.0),
            }),
            BOUNDS,
            iced::advanced::mouse::Cursor::Available(iced::Point::new(10.0, 10.0)),
        ),
        state,
        project,
        &common::shown(mesh),
        mesh,
        &None,
        &DrawnPoints {
            bounds,
            ..DrawnPoints::default()
        },
        &SketchDrawData::default(),
    )
}

/// A view of 1000 x 600 px whose whole area is free.
fn view() -> ModelingViewportState {
    let mut state = ModelingViewportState::default();
    state.view.camera.set_aspect(BOUNDS.width, BOUNDS.height);
    state.inbox.free_frame = Some(iced::Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(1.0, 1.0),
    ));
    state
}

/// Draws an empty stand-in, then the plate once its build lands.
fn land_late(mut state: ModelingViewportState) -> ModelingViewportState {
    let part = empty_part();
    let empty = SharedModel(Arc::new(PersistentData::default().build()), false);
    let stand_in = Arc::new(RichMesh {
        model: Some(empty.clone()),
        ..rich_mesh(&empty.0)
    });
    state = update(&state, &part, &stand_in, None);
    let landed = common::drawn(plate().build());
    update(&state, &part, &landed, Some(PLATE))
}

const PLATE: (Vec3, Vec3) = (Vec3::ZERO, Vec3::new(10.0, 10.0, 2.0));

#[test]
fn a_restored_view_stays_when_the_model_lands_after_an_empty_stand_in() {
    let mut state = view();
    let mut saved = state.clone();
    saved.view.camera.set_view(StandardView::Top);
    let saved = saved.saved_view();
    state.restore_view(&saved, Vec::new());

    let state = land_late(state);

    assert!(
        state.saved_view().same_as(&saved),
        "{:?} != {saved:?}",
        state.saved_view()
    );
}

#[test]
fn a_view_without_a_saved_one_frames_the_model_landing_after_an_empty_stand_in() {
    let mut framed = view();
    framed.view.scene_bounds = Some(PLATE);
    framed.fit_all();

    let state = land_late(view());

    assert!(
        state.saved_view().same_as(&framed.saved_view()),
        "{:?} != {:?}",
        state.saved_view(),
        framed.saved_view()
    );
}

/// Draws the empty model of a part, whose sketches span `bounds`.
fn sketches_alone(
    state: &ModelingViewportState,
    part: &(ProjectState, project::DataId),
    bounds: Option<(Vec3, Vec3)>,
) -> ModelingViewportState {
    let model = common::drawn(PersistentData::default().build());
    update(state, part, &model, bounds)
}

#[test]
fn a_part_of_sketches_alone_opens_framed_and_leaves_nothing_to_save() {
    let mut framed = view();
    framed.view.scene_bounds = Some(PLATE);
    framed.fit_all();

    let part = empty_part();
    let state = sketches_alone(&view(), &part, Some(PLATE));
    assert!(state.saved_view().same_as(&framed.saved_view()));
    assert!(
        state.saved_view().same_as(&state.default_view()),
        "it opens the same the next time"
    );
}

#[test]
fn a_sketch_drawn_later_or_a_saved_view_frames_nothing() {
    let part = empty_part();
    let opened = sketches_alone(&view(), &part, None);
    let before = opened.saved_view();
    let drawn = sketches_alone(&opened, &part, Some(PLATE));
    assert!(drawn.saved_view().same_as(&before), "it was open already");

    let mut state = view();
    let mut saved = state.clone();
    saved.view.camera.set_view(StandardView::Top);
    let saved = saved.saved_view();
    state.restore_view(&saved, Vec::new());
    let state = sketches_alone(&state, &part, Some(PLATE));
    assert!(state.saved_view().same_as(&saved));
}
