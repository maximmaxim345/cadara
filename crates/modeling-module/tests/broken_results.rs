//! A Fillet or Chamfer whose solid fails the kernel's checks builds and warns.

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget, RadiusSet};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::topo::name::TopoRef;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const FEATURE: u128 = 10;
const LATER: u128 = 11;
const XY: SketchPlane = SketchPlane::World(Plane::XY);
/// The middle of a long edge of the T's stem.
const STEM: [f64; 3] = [2.0, 12.5, 12.0];
/// The middle of a long edge of the T's bar.
const BAR: [f64; 3] = [0.0, 0.0, 12.0];
/// The middle of the edge at the end of the T's stem.
const END: [f64; 3] = [0.0, 20.0, 12.0];

const FILLET_WARNING: &str = "The fillet left faces that don't fit together, so later steps and exports can go wrong. Try a smaller radius, or fewer edges at once.";
const CROSSING_WARNING: &str = "The fillet cuts through a face behind its edges, so the body crosses itself. Try a smaller radius.";
const CHAMFER_WARNING: &str = "The chamfer left faces that don't fit together, so later steps and exports can go wrong. Try a smaller distance, or fewer edges at once.";

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

/// A T 20 wide and 12 deep, its stem 4 wide and 15 long.
fn tee() -> PersistentData {
    scaled_tee(1.0)
}

/// [`tee`] with every length times `scale`.
fn scaled_tee(scale: f64) -> PersistentData {
    let corners = [
        (-10.0, 0.0),
        (10.0, 0.0),
        (10.0, 5.0),
        (2.0, 5.0),
        (2.0, 20.0),
        (-2.0, 20.0),
        (-2.0, 5.0),
        (-10.0, 5.0),
    ];
    let point = |(x, y)| SketchPoint {
        pos: Point2D::new(x * scale, y * scale),
        fixed: false,
    };
    let sketch = Sketch {
        plane: XY,
        points: (100..).map(id).zip(corners.map(point)).collect(),
        entities: (0..8)
            .map(|i| {
                let line = SketchEntity::Line {
                    start: id(100 + i),
                    end: id(100 + (i + 1) % 8),
                };
                (id(200 + i), line)
            })
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind {
            depth: 12.0 * scale,
        },
        picked_mode: Some(ExtrudeMode::Add),
        ..Extrude::default()
    };
    add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    pd
}

fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.centroid().is_some_and(|c| {
                (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 1e-3
            })
        })
        .expect("an edge sits there");
    built
        .names
        .reference(&Shape::from_edge(&edge), &built.shape)
        .expect("the edge is named")
}

fn fillet(edge: TopoRef, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet {
        radius,
        target: FilletTarget::Edges(vec![edge]),
        end: None,
        more_sets: Vec::new(),
    })
}

fn chamfer(edge: TopoRef, distance: f64) -> ModelingOperation {
    ModelingOperation::Chamfer(Chamfer {
        distance,
        target: ChamferTarget::Edges(vec![edge]),
        uneven: None,
    })
}

/// The step and message of each warning, with every step built.
fn warnings(built: &BuiltModel) -> Vec<(Uuid, &str)> {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let told = built.warnings.iter();
    told.map(|w| (w.step, w.message.as_str())).collect()
}

/// The T with the feature `make` builds of `size` on its stem.
fn on_the_stem(make: fn(TopoRef, f64) -> ModelingOperation, size: f64) -> PersistentData {
    let mut pd = tee();
    let edge = edge_at(&pd, STEM);
    add(&mut pd, FEATURE, make(edge, size));
    pd
}

#[test]
fn a_fillet_as_wide_as_the_stem_stays_built_and_warns() {
    let built = on_the_stem(fillet, 4.0).build();
    assert_eq!(warnings(&built), [(id(FEATURE), FILLET_WARNING)]);
    assert!(built.shape.volume() < tee().build().shape.volume() - 1.0);
}

/// Only rounding at the corner of two fillets is worth another try. A little larger or smaller, the one along the stem passes
/// the kernel's checks but still cuts through the wall behind it, where the other one ends.
#[test]
fn a_fillet_as_wide_as_the_stem_stays_broken_beside_another() {
    for (scale, end_radius) in [(1.0, 4.0), (1.0, 1.0), (10.0, 1.0)] {
        let mut pd = scaled_tee(scale);
        let edge = |at: [f64; 3]| vec![edge_at(&pd, at.map(|v| v * scale))];
        let rounded = Fillet {
            radius: 4.0 * scale,
            target: FilletTarget::Edges(edge(STEM)),
            end: None,
            more_sets: vec![RadiusSet {
                id: id(50),
                radius: end_radius * scale,
                edges: edge(END),
                end: None,
            }],
        };
        add(&mut pd, FEATURE, ModelingOperation::Fillet(rounded));
        let built = pd.build();
        assert_eq!(
            warnings(&built),
            [(id(FEATURE), CROSSING_WARNING)],
            "{scale} {end_radius}"
        );
        assert!(!built.shape.is_valid(), "the fillets have their own radius");
    }
}

#[test]
fn a_chamfer_as_wide_as_the_stem_stays_built_and_warns() {
    let built = on_the_stem(chamfer, 4.0).build();
    assert_eq!(warnings(&built), [(id(FEATURE), CHAMFER_WARNING)]);
    assert!(built.shape.volume() < tee().build().shape.volume() - 1.0);
}

#[test]
fn a_fillet_that_leaves_a_gap_warns() {
    let built = on_the_stem(fillet, 6.0).build();
    assert_eq!(warnings(&built), [(id(FEATURE), FILLET_WARNING)]);
}

#[test]
fn a_size_that_fits_the_stem_does_not_warn() {
    assert_eq!(warnings(&on_the_stem(fillet, 3.9).build()), []);
    assert_eq!(warnings(&on_the_stem(chamfer, 3.9).build()), []);
}

#[test]
fn a_fillet_on_a_loft_does_not_warn() {
    let mut pd = PersistentData::default();
    for (step, height, half) in [(1, 0.0, 10.0), (2, 20.0, 5.0)] {
        let square = rect_sketch(
            XY.with_offset(height),
            step * 100,
            (-half, -half),
            (half, half),
        );
        add(&mut pd, step, ModelingOperation::Sketch(square));
    }
    let loft = Loft {
        sections: vec![id(1), id(2)],
        ..Loft::default()
    };
    add(&mut pd, 3, ModelingOperation::Loft(loft));
    let edge = edge_at(&pd, [7.5, 7.5, 10.0]);
    add(&mut pd, FEATURE, fillet(edge, 2.0));
    assert_eq!(warnings(&pd.build()), []);
}

#[test]
fn a_later_fillet_is_not_blamed_for_a_solid_broken_before_it() {
    let mut pd = on_the_stem(fillet, 4.0);
    let edge = edge_at(&pd, BAR);
    add(&mut pd, LATER, fillet(edge, 0.5));
    assert_eq!(warnings(&pd.build()), [(id(FEATURE), FILLET_WARNING)]);
}

/// The T `steps` build up to `draft`, the last of them, which is open and dragged by a handle with its preview on or off.
fn dragging(steps: &PersistentData, preview: bool) -> BuiltModel {
    let (draft, before) = steps.steps().split_last().expect("the T has steps");
    let mut pd = PersistentData::default();
    for step in before {
        add(&mut pd, step.id.as_u128(), step.operation.clone());
    }
    pd.build_session(&SessionData {
        draft: Some(Draft {
            item: draft.clone(),
            origin: DraftOrigin::New(None),
            preview,
            history: vec![],
            redo: vec![],
        }),
        handle_drag: true,
        ..SessionData::default()
    })
}

/// The next walk takes the steps before the dragged one from the cache, so they build as without the drag.
#[test]
fn a_fillet_before_the_dragged_step_still_warns() {
    let mut pd = on_the_stem(fillet, 4.0);
    let edge = edge_at(&pd, BAR);
    add(&mut pd, LATER, fillet(edge, 0.5));
    assert_eq!(
        warnings(&dragging(&pd, true)),
        [(id(FEATURE), FILLET_WARNING)]
    );
}

#[test]
fn a_dragged_fillet_without_its_preview_waits_for_the_release_too() {
    let pd = on_the_stem(fillet, 4.0);
    assert_eq!(warnings(&dragging(&pd, false)), []);
}

#[test]
fn a_handle_drag_warns_on_its_release() {
    let step = on_the_stem(fillet, 4.0).steps()[2].clone();
    let dragging = |handle_drag| {
        let session = SessionData {
            draft: Some(Draft {
                item: step.clone(),
                origin: DraftOrigin::New(None),
                preview: true,
                history: vec![],
                redo: vec![],
            }),
            handle_drag,
            ..SessionData::default()
        };
        tee().build_session(&session)
    };
    assert_eq!(warnings(&dragging(true)), []);
    assert_eq!(warnings(&dragging(false)), [(id(FEATURE), FILLET_WARNING)]);
}
