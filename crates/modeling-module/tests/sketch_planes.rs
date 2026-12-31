use modeling_module::operation::datum::DatumPlane;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Delete, ModelingTransaction, PersistentData};
use modeling_module::session_data::{
    Draft, DraftOrigin, Rollback, SessionChange, SessionData, StepDraft,
};
use modeling_module::step_error::{PlaneError, SketchError, WalkError};
use modeling_module::topo::name::GeometryKey;
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RefSelector, RegionKey, SubshapeKind,
    TopoName, TopoRef,
};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, assert_names_in_messages_follow};

const SKETCH1: u128 = 100;
const EXTRUDE1: u128 = 200;

/// Unit square with the given plane; point ids from `base`, line ids follow.
fn square(plane: SketchPlane, x0: f64, y0: f64, side: f64, base: u128) -> Sketch {
    let corners = [
        (x0, y0),
        (x0 + side, y0),
        (x0 + side, y0 + side),
        (x0, y0 + side),
    ];
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(base + i),
                        end: Uuid::from_u128(base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

fn extrude(sketch_id: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch_id),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

fn bbox_z(pd: &PersistentData) -> (f64, f64) {
    let verts = pd.shape().mesh().unwrap().vertices();
    verts
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v.z()), hi.max(v.z()))
        })
}

#[test]
fn sketch_on_offset_plane_extrudes_from_the_offset() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(
            SketchPlane::World(Plane::XY).with_offset(0.3),
            0.0,
            0.0,
            1.0,
            10,
        )),
    );
    add(&mut pd, EXTRUDE1, extrude(SKETCH1, 0.2));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (lo, hi) = bbox_z(&pd);
    assert!(
        (lo - 0.3).abs() < 1e-6 && (hi - 0.5).abs() < 1e-6,
        "z: {lo}..{hi}"
    );
}

#[test]
fn sketch_on_datum_plane_follows_its_offset() {
    let mut pd = PersistentData::default();
    let datum = 50u128;
    add(
        &mut pd,
        datum,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            offset: 1.0,
            ..Default::default()
        }),
    );
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(
            SketchPlane::Datum(Uuid::from_u128(datum)),
            0.0,
            0.0,
            1.0,
            10,
        )),
    );
    add(&mut pd, EXTRUDE1, extrude(SKETCH1, 0.2));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (lo, _) = bbox_z(&pd);
    assert!((lo - 1.0).abs() < 1e-6, "sketch sits on the datum: z {lo}");
}

/// The end cap name of the base extrude, as the walk assigns it.
fn top_cap_ref() -> TopoRef {
    let mut boundary: Vec<CurveFragmentKey> = (0..4u128)
        .map(|i| CurveFragmentKey {
            entity: Uuid::from_u128(10 + 10 + i),
            start: FragmentStart::Own,
        })
        .collect();
    boundary.sort_unstable();
    TopoRef {
        name: TopoName {
            step: Uuid::from_u128(EXTRUDE1),
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeCap {
                region: RegionKey {
                    sketch: Uuid::from_u128(SKETCH1),
                    boundary,
                    ordinal: 0,
                },
                side: CapSide::End,
            },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: modeling_module::topo::name::Fingerprint {
            centroid: [0.5, 0.5, 0.5],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    }
}

fn face_sketch_model() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(SketchPlane::World(Plane::XY), 0.0, 0.0, 1.0, 10)),
    );
    add(&mut pd, EXTRUDE1, extrude(SKETCH1, 0.5));
    add(
        &mut pd,
        300,
        ModelingOperation::Sketch(square(
            SketchPlane::Face {
                reference: Box::new(top_cap_ref()),
                frame_hint: PlaneFrame::new([0.5, 0.5, 0.5], [1.0, 0.0, 0.0]),
            },
            -0.2,
            -0.2,
            0.4,
            30,
        )),
    );
    add(&mut pd, 400, extrude(300, 0.2));
    pd
}

#[test]
fn face_sketch_follows_the_moved_face() {
    let mut pd = face_sketch_model();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let base_mass = 0.5;
    assert!(pd.shape().volume() > base_mass, "boss added on the face");

    // Growing the base extrude moves the face; the sketch must follow.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE1),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 0.8,
        })),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, hi) = bbox_z(&pd);
    assert!(
        (hi - 1.0).abs() < 1e-6,
        "boss follows the face to z = 0.8 + 0.2: top {hi}"
    );
}

#[test]
fn offset_face_sketch_follows_the_moved_face() {
    let mut pd = face_sketch_model();
    let sketch = Uuid::from_u128(300);
    let plane = SketchPlane::Face {
        reference: Box::new(top_cap_ref()),
        frame_hint: PlaneFrame::new([0.5, 0.5, 0.5], [1.0, 0.0, 0.0]),
    }
    .with_offset(0.3);
    pd.apply(ModelingTransaction::Edit {
        step_id: sketch,
        change: ModelingChange::Sketch(SketchChange::SetPlane(plane.clone())),
    });
    assert!(
        ModelingOperation::Sketch(square(plane, 0.0, 0.0, 1.0, 30))
            .referenced_steps()
            .contains(&Uuid::from_u128(EXTRUDE1)),
        "an offset face plane depends on the face's step"
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE1),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 0.8,
        })),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, hi) = bbox_z(&pd);
    assert!(
        (hi - 1.3).abs() < 1e-6,
        "boss starts 0.3 above the face at z = 0.8: top {hi}"
    );
}

#[test]
fn face_frames_point_out_of_the_solid() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(SketchPlane::World(Plane::XY), 1.0, 1.0, 1.0, 10)),
    );
    add(&mut pd, EXTRUDE1, extrude(SKETCH1, 0.5));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let center = nalgebra::Point3::new(1.5, 1.5, 0.25);
    let hint = PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]);
    let mut faces = 0;
    for face in built.shape.faces() {
        let sub = Shape::from_face(&face);
        let reference = TopoRef {
            name: built
                .names
                .name_of(&sub)
                .expect("every face is named")
                .clone(),
            selector: RefSelector::Single,
            fingerprint: NameRegistry::fingerprint(&sub),
            adjacency: vec![],
        };
        let frame = built
            .face_frame(&reference, &hint)
            .expect("box faces are planar");
        let out = nalgebra::Point3::from(reference.fingerprint.centroid) - center;
        assert!(
            frame.normal.dot(&out) > 0.0,
            "{:?} has normal {:?}",
            reference.name.tag,
            frame.normal
        );
        faces += 1;
    }
    assert_eq!(faces, 6);
}

#[test]
fn dead_face_reference_reports_error() {
    let mut pd = face_sketch_model();
    // Removing the base extrude kills the referenced face entirely.
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(EXTRUDE1),
        name: "Extrude 1".into(),
    }));
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(300)
            && e.error == WalkError::Sketch(SketchError::Plane(PlaneError::MissingFace))),
        "{:?}",
        built.errors
    );
}

#[test]
fn an_extrude_on_a_failed_sketch_names_it() {
    let mut pd = face_sketch_model();
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(EXTRUDE1),
        name: "Extrude 1".into(),
    }));
    let built = pd.build();
    let errors: Vec<String> = built
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(400))
        .map(ToString::to_string)
        .collect();
    assert_eq!(errors, ["Step 300 failed, so Step 400 can't build."]);
    assert_names_in_messages_follow(&pd);
}

#[test]
fn a_revolve_about_a_line_of_a_failed_sketch_names_it() {
    let mut pd = face_sketch_model();
    add(
        &mut pd,
        500,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(300),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(300),
                entity: Uuid::from_u128(40),
            })),
            angle: std::f64::consts::PI,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(EXTRUDE1),
        name: "Extrude 1".into(),
    }));
    let built = pd.build();
    let errors: Vec<String> = built
        .errors
        .iter()
        .filter(|e| e.step == Uuid::from_u128(500))
        .map(ToString::to_string)
        .collect();
    assert_eq!(errors, ["Step 300 failed, so Step 500 can't build."]);
}

#[test]
fn empty_sketch_still_resolves_its_frame() {
    // The viewport needs the frame before the first entity exists,
    // otherwise nothing can ever be drawn into a fresh sketch.
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::YZ),
            points: vec![],
            entities: vec![],
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            automatic: vec![],
            driven: vec![],
            patterns: vec![],
            polygons: vec![],
            fillets: vec![],
            settles: false,
            real_size: false,
            from_circles: vec![],
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, frame) = built
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == Uuid::from_u128(SKETCH1))
        .expect("the empty sketch has a resolved frame");
    assert_eq!(frame.normal, nalgebra::Vector3::x());
}

/// A 4 x 4 square sketched on the bottom of [`common::bottle`] around its center, framed by
/// `frame_hint`, extruded 5 with its mode left to the depth, and the model built from it.
fn boss_on_bottle_bottom(frame_hint: PlaneFrame) -> (PersistentData, TopoRef) {
    let mut pd = common::bottle(1, 2);
    let built = pd.build();
    let bottom = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| NameRegistry::fingerprint(f).centroid[2].abs() < 1e-9)
        .expect("the bottle has a flat bottom");
    let reference = built
        .names
        .reference(&bottom, &built.shape)
        .expect("every face is named");
    let plane = SketchPlane::Face {
        reference: Box::new(reference.clone()),
        frame_hint,
    };
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(plane, -2.0, -2.0, 4.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH1),
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    (pd, reference)
}

#[test]
fn a_sketch_on_a_revolved_bottom_extrudes_out_of_the_part() {
    let before = common::bottle(1, 2).build().shape.volume();
    let hint = PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]);
    let (pd, bottom) = boss_on_bottle_bottom(hint.clone());
    let built = pd.build();
    let frame = built
        .face_frame(&bottom, &hint)
        .expect("the bottom is flat");
    assert!((frame.normal.z + 1.0).abs() < 1e-9, "{:?}", frame.normal);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let added = built.shape.volume() - before;
    assert!((added - 80.0).abs() < 1e-6, "{added}");
}

#[test]
fn a_saved_sketch_on_a_revolved_bottom_builds_as_saved() {
    let before = common::bottle(1, 2).build().shape.volume();
    let hint = PlaneFrame {
        oriented: false,
        ..PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0])
    };
    let (pd, bottom) = boss_on_bottle_bottom(hint.clone());
    let built = pd.build();
    let frame = built
        .face_frame(&bottom, &hint)
        .expect("the bottom is flat");
    assert!((frame.normal.z - 1.0).abs() < 1e-9, "{:?}", frame.normal);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    assert!((built.shape.volume() - before).abs() < 1e-6);
}

#[test]
fn a_sketch_on_a_mirrored_body_copy_extrudes_out_of_the_copy() {
    const PATTERN: u128 = 300;
    const SKETCH2: u128 = 400;
    const EXTRUDE2: u128 = 500;
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(SketchPlane::World(Plane::XY), 1.0, 0.0, 2.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH1),
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let body = pd.build().bodies[0].id.clone();
    add(
        &mut pd,
        PATTERN,
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: true,
            },
            plane: SketchPlane::World(Plane::YZ),
        }),
    );
    let built = pd.build();
    let before = built.shape.volume();
    let top = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let c = NameRegistry::fingerprint(f).centroid;
            (c[0] + 2.0).abs() < 1e-9 && (c[1] - 1.0).abs() < 1e-9 && (c[2] - 2.0).abs() < 1e-9
        })
        .expect("the copy has a top face");
    let reference = built
        .names
        .reference(&top, &built.shape)
        .expect("every face is named");
    let plane = SketchPlane::Face {
        reference: Box::new(reference),
        frame_hint: PlaneFrame::new([0.0; 3], [1.0, 0.0, 0.0]),
    };
    add(
        &mut pd,
        SKETCH2,
        ModelingOperation::Sketch(square(plane, -2.5, 0.5, 1.0, 20)),
    );
    add(
        &mut pd,
        EXTRUDE2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH2),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let added = built.shape.volume() - before;
    assert!((added - 1.0).abs() < 1e-6, "{added}");
}

/// What an edit draft of `step` with `changes` writes.
fn written(pd: &PersistentData, id: u128, changes: &[ModelingChange]) -> Vec<ModelingChange> {
    let step_id = Uuid::from_u128(id);
    let steps = pd.steps();
    let committed = steps.iter().find(|step| step.id == step_id).unwrap();
    let mut session = SessionData::default();
    session.apply(SessionChange::OpenDraft(Draft {
        item: committed.clone(),
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for change in changes {
        let change = change.clone();
        let edit = ModelingTransaction::Edit { step_id, change };
        session.apply(SessionChange::EditDraft(edit));
    }
    let draft = session.draft.expect("the draft is open");
    let (transactions, _) = draft.accept(Some(committed), None, Rollback::End);
    let changes = transactions.into_iter().map(|edit| match edit {
        ModelingTransaction::Edit { change, .. } => change,
        other => panic!("only edits are written, not {other:?}"),
    });
    changes.collect()
}

#[test]
fn a_sketch_writes_its_plane_and_its_offset_apart() {
    const DRAWN: u128 = 700;
    let mut pd = PersistentData::default();
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY).with_offset(5.0),
        ..Sketch::default()
    };
    common::add(&mut pd, DRAWN, ModelingOperation::Sketch(sketch));
    let base = |plane| ModelingChange::Sketch(SketchChange::SetBase(SketchPlane::World(plane)));
    let offset = |distance| ModelingChange::Sketch(SketchChange::SetOffset(distance));

    let edits = [offset(7.0), base(Plane::XZ), offset(9.0)];
    let kept = written(&pd, DRAWN, &edits);
    assert_eq!(kept, [base(Plane::XZ), offset(9.0)]);
    let back = [offset(7.0), base(Plane::XZ), offset(5.0)];
    assert_eq!(written(&pd, DRAWN, &back), [base(Plane::XZ)]);

    let step_id = Uuid::from_u128(DRAWN);
    for change in kept {
        pd.apply(ModelingTransaction::Edit { step_id, change });
    }
    let ModelingOperation::Sketch(sketch) = &pd.steps()[0].operation else {
        panic!("a sketch stays one");
    };
    assert_eq!(sketch.plane, SketchPlane::World(Plane::XZ).with_offset(9.0));
}
