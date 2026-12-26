use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Delete, ModelingTransaction, PersistentData};
use modeling_module::step_error::{ExtentError, ProfileError, WalkError};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, Fingerprint, FragmentStart, GeometryKey, NameTag, RefSelector,
    RegionKey, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::add;

const SKETCH1: u128 = 100;
const EXTRUDE1: u128 = 200;

fn square(x0: f64, y0: f64, side: f64, base: u128) -> Sketch {
    let corners = [
        (x0, y0),
        (x0 + side, y0),
        (x0 + side, y0 + side),
        (x0, y0 + side),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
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

fn extrude_with(sketch_id: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch_id),
        extent,
        picked_mode: Some(mode),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// The end cap of the base extrude, as the walk names it.
fn top_cap_ref(centroid_z: f64) -> TopoRef {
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
        fingerprint: Fingerprint {
            centroid: [0.5, 0.5, centroid_z],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    }
}

#[test]
fn two_sided_extent_spans_both_directions() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        extrude_with(
            SKETCH1,
            ExtrudeExtent::TwoSides {
                start: 0.2,
                end: 0.5,
            },
            ExtrudeMode::Add,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (lo, hi) = pd
        .shape()
        .mesh()
        .unwrap()
        .vertices()
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v.z()), hi.max(v.z()))
        });
    assert!(
        (lo + 0.2).abs() < 1e-6 && (hi - 0.5).abs() < 1e-6,
        "z: {lo}..{hi}"
    );
}

#[test]
fn two_sides_spanning_no_length_report_a_zero_extent() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        extrude_with(
            SKETCH1,
            ExtrudeExtent::TwoSides {
                start: -0.5,
                end: 0.5,
            },
            ExtrudeMode::Add,
        ),
    );
    let built = pd.build();
    assert_eq!(
        built.errors.iter().map(|e| &e.error).collect::<Vec<_>>(),
        [&WalkError::Profile(ProfileError::Extent(ExtentError::Zero))]
    );
}

#[test]
fn symmetric_extent_names_both_caps() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        extrude_with(
            SKETCH1,
            ExtrudeExtent::Symmetric { depth: 1.0 },
            ExtrudeMode::Add,
        ),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    for (side, z) in [(CapSide::Start, -0.5), (CapSide::End, 0.5)] {
        let mut reference = top_cap_ref(z);
        if let NameTag::ExtrudeCap { side: s, .. } = &mut reference.name.tag {
            *s = side;
        }
        let live = built.names.resolve(&reference.name);
        assert_eq!(live.len(), 1, "cap {side:?} resolves");
        assert!((live[0].fingerprint.centroid[2] - z).abs() < 1e-9);
    }
}

fn up_to_face_model() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    add(
        &mut pd,
        EXTRUDE1,
        extrude_with(
            SKETCH1,
            ExtrudeExtent::Blind { depth: 0.5 },
            ExtrudeMode::Add,
        ),
    );
    // A separate square next to the box, extruded up to the box's top face.
    add(
        &mut pd,
        300,
        ModelingOperation::Sketch(square(2.0, 0.0, 1.0, 30)),
    );
    add(
        &mut pd,
        400,
        extrude_with(
            300,
            ExtrudeExtent::UpToFace(Box::new(top_cap_ref(0.5))),
            ExtrudeMode::Add,
        ),
    );
    pd
}

#[test]
fn up_to_face_tracks_the_moved_target() {
    let mut pd = up_to_face_model();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (pd.shape().volume() - 1.0).abs() < 1e-6,
        "0.5 + 0.5 expected"
    );

    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(EXTRUDE1),
        change: ModelingChange::Extrude(
            modeling_module::operation::extrude::ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 0.8,
            }),
        ),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(
        (pd.shape().volume() - 1.6).abs() < 1e-6,
        "both prisms follow to 0.8: {}",
        pd.shape().volume()
    );
}

#[test]
fn up_to_face_reports_error_when_target_dies() {
    let mut pd = up_to_face_model();
    pd.apply(ModelingTransaction::Delete(Delete {
        id: Uuid::from_u128(EXTRUDE1),
        name: "Extrude 1".into(),
    }));
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(400)
            && e.error == WalkError::Profile(ProfileError::Extent(ExtentError::MissingEndFace))),
        "{:?}",
        built.errors
    );
}

#[test]
fn up_to_face_along_the_extrude_says_the_profile_never_meets_it() {
    let mut pd = up_to_face_model();
    let side = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(EXTRUDE1),
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeSide {
                boundary: CurveFragmentKey {
                    entity: Uuid::from_u128(21),
                    start: FragmentStart::Own,
                },
            },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [1.0, 0.5, 0.25],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(400),
        change: ModelingChange::Extrude(
            modeling_module::operation::extrude::ExtrudeChange::SetExtent(ExtrudeExtent::UpToFace(
                Box::new(side),
            )),
        ),
    });
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(400)
            && e.error == WalkError::Profile(ProfileError::Extent(ExtentError::NeverMeetsEndFace))),
        "{:?}",
        built.errors
    );
}

#[test]
fn up_to_next_stops_at_the_body() {
    let mut pd = PersistentData::default();
    // A wall: unit square extruded from z = 1 to z = 1.3 (via offset plane).
    add(
        &mut pd,
        SKETCH1,
        ModelingOperation::Sketch(square(0.0, 0.0, 1.0, 10)),
    );
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH1),
        change: ModelingChange::Sketch(modeling_module::operation::sketch::SketchChange::SetPlane(
            SketchPlane::World(Plane::XY).with_offset(1.0),
        )),
    });
    add(
        &mut pd,
        EXTRUDE1,
        extrude_with(
            SKETCH1,
            ExtrudeExtent::Blind { depth: 0.3 },
            ExtrudeMode::Add,
        ),
    );
    // A smaller square on the base plane, extruded up to the wall.
    add(
        &mut pd,
        300,
        ModelingOperation::Sketch(square(0.25, 0.25, 0.5, 30)),
    );
    add(
        &mut pd,
        400,
        extrude_with(300, ExtrudeExtent::UpToNext, ExtrudeMode::Add),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // 1x1x0.3 wall + 0.5x0.5 column reaching it at z = 1.
    let mass = pd.shape().volume();
    assert!(
        (mass - (0.3 + 0.25)).abs() < 0.01,
        "column stops at the wall: {mass}"
    );
}
