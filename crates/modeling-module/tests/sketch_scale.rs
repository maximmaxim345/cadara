use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{
    DistanceAxis, Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPlane, SketchPoint,
};
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sketch_scale::{first_dimension_scale, part_fixes_size};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin};
use modeling_module::topo::name::{
    CurveFragmentKey, Fingerprint, FragmentStart, GeometryKey, NameTag, RefSelector, SubshapeKind,
    TopoName, TopoRef,
};
use std::sync::Arc;
use uuid::Uuid;

mod common;

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// A free 30 by 10 rectangle from (10, 5) with horizontal and vertical sides, and a circle of radius 4 at (20, 10).
fn drawn() -> Sketch {
    let corners = [(10.0, 5.0), (40.0, 5.0), (40.0, 15.0), (10.0, 15.0)];
    let mut sketch = Sketch::default();
    for (i, (x, y)) in corners.iter().enumerate() {
        sketch.points.push((
            id(1 + i as u128),
            SketchPoint {
                pos: Point2D::new(*x, *y),
                fixed: false,
            },
        ));
    }
    for i in 0..4u128 {
        sketch.entities.push((
            id(11 + i),
            SketchEntity::Line {
                start: id(1 + i),
                end: id(1 + (i + 1) % 4),
            },
        ));
    }
    sketch.points.push((
        id(5),
        SketchPoint {
            pos: Point2D::new(20.0, 10.0),
            fixed: false,
        },
    ));
    sketch.entities.push((
        id(15),
        SketchEntity::Circle {
            center: id(5),
            radius: 4.0,
        },
    ));
    sketch.constraints = vec![
        (id(21), SketchConstraint::Horizontal { line: id(11) }),
        (id(22), SketchConstraint::Horizontal { line: id(13) }),
        (id(23), SketchConstraint::Vertical { line: id(12) }),
        (id(24), SketchConstraint::Vertical { line: id(14) }),
    ];
    sketch
}

fn width(value: f64) -> SketchConstraint {
    SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value,
        axis: DistanceAxis::Aligned,
    }
}

#[test]
fn first_length_scales_every_point_and_radius_about_the_origin() {
    let mut sketch = drawn();
    let (factor, changes) =
        first_dimension_scale(&sketch, &width(60.0)).expect("nothing fixes the size");
    assert!((factor - 2.0).abs() < 1e-12);
    for change in changes {
        sketch.apply_change(change);
    }
    let pos = |n| sketch.point_position(id(n)).expect("drawn point");
    assert_eq!(pos(1), Point2D::new(20.0, 10.0));
    assert_eq!(pos(3), Point2D::new(80.0, 30.0));
    assert_eq!(pos(5), Point2D::new(40.0, 20.0));
    assert!(sketch.entities.iter().any(
        |(_, e)| matches!(e, SketchEntity::Circle { radius, .. } if (radius - 8.0).abs() < 1e-12)
    ));
}

#[test]
fn a_driving_length_keeps_the_size() {
    let mut sketch = drawn();
    sketch.constraints.push((id(31), width(30.0)));
    let height = SketchConstraint::Distance {
        a: id(2),
        b: id(3),
        value: 20.0,
        axis: DistanceAxis::Aligned,
    };
    assert_eq!(first_dimension_scale(&sketch, &height), None);
    sketch.driven.push(id(31));
    assert!(first_dimension_scale(&sketch, &height).is_some());
}

#[test]
fn a_fixed_point_keeps_the_size() {
    let mut sketch = drawn();
    sketch.apply_change(SketchChange::SetPointFixed {
        id: id(3),
        fixed: true,
    });
    assert_eq!(first_dimension_scale(&sketch, &width(60.0)), None);
}

#[test]
fn a_fix_keeps_the_size() {
    let mut sketch = drawn();
    let geometry = id(13);
    sketch
        .constraints
        .push((id(31), SketchConstraint::Fix { geometry }));
    assert_eq!(first_dimension_scale(&sketch, &width(60.0)), None);
}

/// A face of a step that never built, which no rule here resolves.
fn face() -> Box<TopoRef> {
    Box::new(TopoRef {
        name: TopoName {
            step: id(90),
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeSide {
                boundary: CurveFragmentKey {
                    entity: id(91),
                    start: FragmentStart::Own,
                },
            },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::Plane {
                normal: [0.0, 0.0, 1.0],
            },
        },
        adjacency: vec![],
    })
}

fn image_on(plane: SketchPlane) -> Step {
    Step {
        id: id(80),
        name: "Image".into(),
        operation: ModelingOperation::ReferenceImage(ReferenceImage {
            image: project::AttachmentId::of(b"image"),
            pixels: [400, 200],
            plane,
            center: [0.0, 0.0],
            rotation_deg: 0.0,
            width: 50.0,
            flipped: false,
            opacity: 50.0,
        }),
        part_number: None,
        expressions: vec![],
        suppressed: false,
        merged: false,
        joins_touching: true,
        piece_marks: vec![],
    }
}

/// Whether a typed width of 60 scales the new sketch `sketch` appended to `steps`.
fn scales(sketch: Sketch, steps: &[Step]) -> bool {
    let width = width(60.0);
    let scaled = first_dimension_scale(&sketch, &width).is_some();
    let draft = Draft {
        item: Step {
            id: id(70),
            name: "Sketch".into(),
            operation: ModelingOperation::Sketch(sketch),
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            joins_touching: true,
            piece_marks: vec![],
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    };
    scaled && !part_fixes_size(&draft, steps)
}

type Setup<'a> = Box<dyn Fn(&mut Sketch, &mut Vec<Step>) + 'a>;

#[test]
fn what_sets_the_size_outside_dimensions_keeps_it() {
    let pattern = |kind| SketchPattern::new(vec![id(15)], kind);
    let mut cube = PersistentData::default();
    common::cube(&mut cube, 0.0, 1);
    let cases: [(&str, Setup<'_>, bool); 8] = [
        ("nothing", Box::new(|_, _| {}), true),
        (
            "an imported drawing",
            Box::new(|s, _| s.apply_change(SketchChange::KeepSize)),
            false,
        ),
        (
            "an offset",
            Box::new(|s, _| {
                s.patterns.push((
                    id(40),
                    pattern(PatternKind::Offset {
                        distance: 2.0,
                        right: vec![],
                    }),
                ));
            }),
            false,
        ),
        (
            "a linear pattern",
            Box::new(|s, _| {
                s.patterns.push((
                    id(40),
                    pattern(PatternKind::Linear {
                        first: PatternRow {
                            direction: id(11),
                            count: 3,
                            spacing: 5.0,
                        },
                        second: None,
                    }),
                ));
            }),
            false,
        ),
        (
            "a projection",
            Box::new(|s, _| {
                s.entities.push((
                    id(41),
                    SketchEntity::Projected {
                        reference: Arc::from(face()),
                    },
                ));
            }),
            false,
        ),
        (
            "a face as its plane",
            Box::new(|s, _| {
                s.plane = SketchPlane::Face {
                    reference: face(),
                    frame_hint: PlaneFrame::new([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
                };
            }),
            false,
        ),
        (
            "a body built before",
            Box::new(|_, steps| steps.extend_from_slice(cube.steps())),
            false,
        ),
        (
            "an image on its plane",
            Box::new(|_, steps| steps.push(image_on(SketchPlane::World(Plane::XY)))),
            false,
        ),
    ];
    for (case, add, scaling) in cases {
        let (mut sketch, mut steps) = (drawn(), vec![]);
        add(&mut sketch, &mut steps);
        assert_eq!(scales(sketch, &steps), scaling, "{case}");
    }
    let elsewhere = [image_on(SketchPlane::World(Plane::XZ))];
    assert!(scales(drawn(), &elsewhere), "an image on another plane");
}

#[test]
fn a_sketch_keeps_its_size_until_nothing_is_left_in_it() {
    let mut sketch = drawn();
    sketch.apply_change(SketchChange::KeepSize);
    for curve in 11..=15 {
        sketch.apply_change(SketchChange::DeleteEntity { id: id(curve) });
    }
    let apart = width(60.0);
    assert_eq!(
        first_dimension_scale(&sketch, &apart),
        None,
        "its points still lie where the drawing had them"
    );
    for point in 1..=5 {
        sketch.apply_change(SketchChange::DeletePoint { id: id(point) });
    }
    assert_eq!(sketch, Sketch::default());
    for (id, point) in drawn().points {
        sketch.apply_change(SketchChange::AddPoint { id, point });
    }
    assert!(first_dimension_scale(&sketch, &apart).is_some());
}

#[test]
fn moving_and_copying_curves_keeps_the_size() {
    let mut sketch = drawn();
    sketch.apply_change(SketchChange::KeepSize);
    sketch.apply_change(SketchChange::SetPattern {
        id: id(40),
        pattern: SketchPattern {
            sources: vec![id(15)],
            kind: PatternKind::Mirror { axis: id(12) },
            mixed_ids: false,
        },
    });
    sketch.apply_change(SketchChange::MovePoint {
        id: id(1),
        pos: Point2D::new(12.0, 5.0),
    });
    assert_eq!(first_dimension_scale(&sketch, &width(60.0)), None);
    sketch.apply_change(SketchChange::DeletePattern { id: id(40) });
    assert_eq!(first_dimension_scale(&sketch, &width(60.0)), None);
}

#[test]
fn only_a_sketch_that_keeps_its_size_says_so_in_the_file() {
    let mut sketch = drawn();
    let saved = serde_json::to_value(&sketch).expect("a sketch serializes");
    assert_eq!(saved.get("real_size"), None);
    assert_eq!(
        serde_json::from_value::<Sketch>(saved).expect("an older sketch reads"),
        sketch
    );
    sketch.apply_change(SketchChange::KeepSize);
    let saved = serde_json::to_value(&sketch).expect("a sketch serializes");
    assert_eq!(saved["real_size"], true);
    assert_eq!(
        serde_json::from_value::<Sketch>(saved).expect("it reads back"),
        sketch
    );
}
