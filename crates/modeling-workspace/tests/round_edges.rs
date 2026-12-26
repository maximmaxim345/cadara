//! Clicks on and beside round edges while a hole's Centers field picks: which take the center of
//! the edge and which the point under the cursor.

mod common;
use common::shown;

use iced::mouse::{Button, Event};
use iced::Vector;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_workspace::viewport::camera::{Camera, StandardView};
use modeling_workspace::viewport::scene_nodes::UpdateStateNode;
use modeling_workspace::viewport::sketch_overlay::SketchDrawData;
use modeling_workspace::viewport::state::{
    DrawnPoints, Inbox, ModelingViewportState, PickMode, PointPick, ViewState,
};
use module::DataSection;
use uuid::Uuid;

const BOUNDS: iced::Rectangle = iced::Rectangle {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 800.0,
};

/// One closed outline: its corners in order, an arc around `Some(center)` or a line to the next.
type Outline = Vec<([f64; 2], Option<[f64; 2]>)>;

fn rect([x0, y0]: [f64; 2], [x1, y1]: [f64; 2]) -> Outline {
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .map(|corner| (corner, None))
        .to_vec()
}

fn circle([x, y]: [f64; 2], radius: f64) -> Outline {
    vec![([x + radius, y], Some([x, y]))]
}

/// A model of `outlines` extruded one after the other from the XY plane, cutting from `Subtract`.
#[derive(Default)]
struct Part {
    steps: Vec<ModelingTransaction>,
}

impl Part {
    fn with(mut self, outline: &Outline, height: f64, mode: ExtrudeMode) -> Self {
        let base = 1000 * (self.steps.len() as u128 + 1);
        let id = |n: usize| Uuid::from_u128(base + n as u128);
        let mut points = vec![];
        let mut entities = vec![];
        let spot = |[x, y]: [f64; 2]| SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        };
        let count = outline.len();
        for (i, (corner, around)) in outline.iter().enumerate() {
            if let Some(center) = around {
                points.push((id(200 + i), spot(*center)));
            }
            let entity = match around {
                Some([x, y]) if count == 1 => SketchEntity::Circle {
                    center: id(200),
                    radius: (corner[0] - x).hypot(corner[1] - y),
                },
                Some(_) => SketchEntity::Arc {
                    center: id(200 + i),
                    start: id(100 + i),
                    end: id(100 + (i + 1) % count),
                },
                None => SketchEntity::Line {
                    start: id(100 + i),
                    end: id(100 + (i + 1) % count),
                },
            };
            if count > 1 {
                points.push((id(100 + i), spot(*corner)));
            }
            entities.push((id(300 + i), entity));
        }
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: points.into_iter().collect(),
            entities,
            ..Sketch::default()
        };
        let extrude = Extrude {
            sketch_id: id(0),
            extent: ExtrudeExtent::Blind { depth: height },
            picked_mode: Some(mode),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        };
        for (n, operation) in [
            ModelingOperation::Sketch(sketch),
            ModelingOperation::Extrude(extrude),
        ]
        .into_iter()
        .enumerate()
        {
            self.steps.push(ModelingTransaction::Create(Create {
                id: id(n),
                before: None,
                name: format!("Step {n}"),
                operation,
                part_number: None,
                folder: None,
                joins_touching: true,
            }));
        }
        self
    }

    fn add(self, outline: &Outline, height: f64) -> Self {
        self.with(outline, height, ExtrudeMode::Add)
    }

    fn cut(self, outline: &Outline, height: f64) -> Self {
        self.with(outline, height, ExtrudeMode::Subtract)
    }
}

/// An 80 x 60 x 8 mm plate around the origin.
fn plate() -> Part {
    Part::default().add(&rect([-40.0, -30.0], [40.0, 30.0]), 8.0)
}

/// The plate with a boss of radius 10 at (10, 5) up to z 20.
fn boss() -> Part {
    plate().add(&circle([10.0, 5.0], 10.0), 20.0)
}

/// Straight down on the plate, about 8 pixels per mm.
fn from_above() -> Camera {
    let mut camera = Camera::default();
    camera.set_aspect(BOUNDS.width, BOUNDS.height);
    camera.set_view(StandardView::Top);
    camera.set_orthographic(true);
    camera.fit(
        glam::Vec3::new(-40.0, -30.0, 0.0),
        glam::Vec3::new(40.0, 30.0, 20.0),
        iced::Rectangle::with_size(iced::Size::UNIT),
    );
    camera
}

/// From the front and above, so the boss hides neither its foot nor its top edge there.
fn from_the_front() -> Camera {
    let mut camera = from_above();
    camera.pitch = -0.7;
    camera.fit(
        glam::Vec3::new(-40.0, -30.0, 0.0),
        glam::Vec3::new(40.0, 30.0, 20.0),
        iced::Rectangle::with_size(iced::Size::UNIT),
    );
    camera
}

fn state(camera: Camera, finger: bool) -> ModelingViewportState {
    ModelingViewportState {
        view: ViewState {
            camera,
            ..Default::default()
        }
        .into(),
        inbox: Inbox {
            pick_mode: PickMode::Points,
            touch_density: finger,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    }
}

/// The pick of a click `beside` the drawn point `at`, with the name the hover lit there.
fn click(part: &Part, camera: Camera, at: [f64; 3], beside: Vector, finger: bool) -> Taken {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let mut project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let mut doc = view
        .create_document::<modeling_module::ModelingModule>(&mut cb, "/doc".try_into().unwrap());
    let mut data = doc.primary_data::<modeling_module::ModelingModule>();
    let data_uuid = *data;
    let mut pd = PersistentData::default();
    for step in &part.steps {
        data.apply_persistent(step.clone());
        pd.apply(step.clone());
    }
    project.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(project.create_view(&reg).unwrap());
    let (tracked, _recorder) = project::TrackedProjectView::new(view);
    let project_state = viewport::ProjectState::new(tracked);
    let mesh = common::drawn(pd.build());
    let node = UpdateStateNode { data_uuid };
    let position = camera
        .world_to_screen(at, BOUNDS)
        .expect("the point is in view")
        + beside;
    let mut state = state(camera, finger);
    let mut lit = None;
    for event in [
        Event::CursorMoved { position },
        Event::ButtonPressed(Button::Left),
        Event::ButtonReleased(Button::Left),
    ] {
        state = node.run(
            &viewport::ViewportEvent::new(
                iced::Event::Mouse(event),
                BOUNDS,
                iced::advanced::mouse::Cursor::Available(position),
            ),
            &state,
            &project_state,
            &shown(&mesh),
            &mesh,
            &None,
            &DrawnPoints::default(),
            &SketchDrawData::default(),
        );
        if matches!(event, Event::CursorMoved { .. }) {
            lit.clone_from(&state.view.hovered);
        }
    }
    match state.view.picked_points.as_slice() {
        [] => Taken::Nothing,
        [PointPick::Face { face, at, round }] => {
            let picked = round.as_ref().unwrap_or(face);
            assert_eq!(lit.as_ref(), Some(&picked.name), "the hover lit the pick");
            if round.is_some() {
                Taken::Center(*at)
            } else {
                Taken::Free(*at)
            }
        }
        other => panic!("{other:?}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Taken {
    /// The center of a round edge.
    Center([f64; 3]),
    /// A point of the face under the cursor.
    Free([f64; 3]),
    Nothing,
}

#[track_caller]
fn assert_center(taken: Taken, expected: [f64; 3]) {
    let Taken::Center(at) = taken else {
        panic!("{taken:?}, not the center {expected:?}")
    };
    assert!(
        (0..3).all(|i| (at[i] - expected[i]).abs() < 1e-3),
        "{at:?}, not {expected:?}"
    );
}

/// `taken` is a point of a face at height `z`.
#[track_caller]
fn assert_free(taken: Taken, z: f64) {
    let Taken::Free(at) = taken else {
        panic!("{taken:?}, not a free point")
    };
    assert!((at[2] - z).abs() < 0.01, "{at:?} lies at z {z}");
}

const RIGHT: Vector = Vector::new(1.0, 0.0);
const DOWN: Vector = Vector::new(0.0, 1.0);

/// The front of the foot of the boss on the plate.
const FOOT: [f64; 3] = [10.0, -5.0, 8.0];
/// The right of the top edge of the boss.
const TOP: [f64; 3] = [20.0, 5.0, 20.0];

#[test]
fn a_click_beside_the_foot_of_a_boss_places_a_free_point_on_the_plate() {
    let click = |beside, finger| click(&boss(), from_the_front(), FOOT, DOWN * beside, finger);
    for beside in [0.5, 3.0, 8.0] {
        assert_free(click(beside, false), 8.0);
    }
    assert_free(click(15.0, true), 8.0);
}

#[test]
fn a_click_beside_the_top_edge_of_a_boss_takes_its_center() {
    let center = [10.0, 5.0, 20.0];
    for (camera, beside) in [
        // On the top face and on the round side below it.
        (from_the_front(), DOWN * -8.0),
        (from_the_front(), DOWN * 8.0),
        (from_the_front(), DOWN * 0.0),
    ] {
        let front = [10.0, -5.0, 20.0];
        assert_center(click(&boss(), camera, front, beside, false), center);
    }
    let above = |beside, finger| click(&boss(), from_above(), TOP, RIGHT * beside, finger);
    assert_center(above(-8.0, false), center);
    assert_center(above(-15.0, true), center);
    assert_center(above(2.0, false), center);
    assert_center(above(4.0, true), center);
}

#[test]
fn a_click_on_the_side_of_a_boss_places_a_free_point_there() {
    // Past the zone of the top edge, also right at the foot, whose center lies under the boss.
    let top = [10.0, -5.0, 20.0];
    for (at, beside, finger) in [
        (top, 16.0, false),
        (top, 30.0, true),
        (FOOT, -4.0, false),
        (FOOT, -12.0, true),
    ] {
        let taken = click(&boss(), from_the_front(), at, DOWN * beside, finger);
        let Taken::Free([x, y, z]) = taken else {
            panic!("{taken:?}, not a free point")
        };
        // The drawn facets lie a little inside the cylinder.
        assert!((x - 10.0).hypot(y - 5.0) > 9.9, "{x}, {y}");
        assert!(z > 8.0 && z < 20.0, "{z}");
    }
}

#[test]
fn a_click_on_the_plate_past_the_top_edge_of_a_boss_stays_on_the_plate() {
    let above = |beside, finger| click(&boss(), from_above(), TOP, RIGHT * beside, finger);
    assert_free(above(8.0, false), 8.0);
    assert_free(above(15.0, true), 8.0);
}

#[test]
fn a_click_beside_the_rim_of_a_hole_takes_its_center() {
    let drilled = plate().cut(&circle([10.0, 5.0], 10.0), 8.0);
    let rim = [20.0, 5.0, 8.0];
    let center = [10.0, 5.0, 8.0];
    for (beside, finger) in [(-8.0, false), (0.0, false), (8.0, false), (15.0, true)] {
        let taken = click(&drilled, from_above(), rim, RIGHT * beside, finger);
        assert_center(taken, center);
    }
}

#[test]
fn a_click_beside_the_end_of_a_slot_takes_its_center() {
    let slot = vec![
        ([-10.0, 10.0], Some([-10.0, 0.0])),
        ([-10.0, -10.0], None),
        ([10.0, -10.0], Some([10.0, 0.0])),
        ([10.0, 10.0], None),
    ];
    let slotted = plate().cut(&slot, 8.0);
    let taken = click(&slotted, from_above(), [20.0, 0.0, 8.0], RIGHT * 8.0, false);
    assert_center(taken, [10.0, 0.0, 8.0]);
    // The straight sides have no center.
    let side = click(&slotted, from_above(), [0.0, -10.0, 8.0], DOWN * 8.0, false);
    assert_free(side, 8.0);
}

#[test]
fn a_click_beside_the_outline_of_a_ring_takes_its_center() {
    let ring = boss().cut(&circle([10.0, 5.0], 4.0), 20.0);
    let taken = click(&ring, from_above(), TOP, RIGHT * -8.0, false);
    assert_center(taken, [10.0, 5.0, 20.0]);
}

#[test]
fn a_click_beside_an_arc_with_its_center_off_the_part_places_a_free_point() {
    // The right side bulges by 2.27 mm around a center 200 mm away.
    let far = 40.0 - (200.0_f64.powi(2) - 30.0_f64.powi(2)).sqrt();
    let bulging = vec![
        ([-40.0, -30.0], None),
        ([40.0, -30.0], Some([far, 0.0])),
        ([40.0, 30.0], None),
        ([-40.0, 30.0], None),
    ];
    let part = Part::default().add(&bulging, 8.0);
    let side = [far + 200.0, 0.0, 8.0];
    for (beside, finger) in [(-8.0, false), (-1.0, false), (-15.0, true)] {
        let taken = click(&part, from_above(), side, RIGHT * beside, finger);
        assert_free(taken, 8.0);
    }
    // A notch as round as a hole leaves its center off the part too.
    let notched = plate().cut(&circle([44.0, 0.0], 10.0), 8.0);
    let taken = click(
        &notched,
        from_above(),
        [34.0, 0.0, 8.0],
        RIGHT * -8.0,
        false,
    );
    assert_free(taken, 8.0);
}

#[test]
fn a_narrow_round_face_still_takes_a_free_point() {
    // About 24 pixels across, so the whole face lies in the zone of its edge.
    let pin = plate().add(&circle([10.0, 5.0], 1.4), 20.0);
    let edge = [11.4, 5.0, 20.0];
    let middle = click(&pin, from_above(), edge, RIGHT * -9.0, false);
    assert_free(middle, 20.0);
    let beside = click(&pin, from_above(), edge, RIGHT * -2.0, false);
    assert_center(beside, [10.0, 5.0, 20.0]);
    let finger = click(&pin, from_above(), edge, RIGHT * -9.0, true);
    assert_free(finger, 20.0);
}

#[test]
fn a_click_off_the_model_beside_its_round_edge_takes_the_center() {
    let disc = Part::default().add(&circle([0.0, 0.0], 30.0), 8.0);
    let beside = |px| click(&disc, from_above(), [30.0, 0.0, 8.0], RIGHT * px, false);
    assert_center(beside(8.0), [0.0, 0.0, 8.0]);
    assert_eq!(beside(20.0), Taken::Nothing);
}
