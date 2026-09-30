use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::Sweep;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::FRAC_PI_2;
use uuid::Uuid;

const PROFILE: u128 = 100;
const PATH: u128 = 200;
const SWEEP: u128 = 300;
const PATH_ENTITY: u128 = 50;

fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
    }));
}

/// 0.2 x 0.2 square centered on the origin of the XY plane.
fn profile_sketch() -> Sketch {
    let corners = [(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(10 + i as u128),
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
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
    }
}

/// Open path on the XZ plane holding the single path entity.
fn path_sketch(points: Vec<(u128, (f64, f64))>, entity: SketchEntity) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XZ),
        points: points
            .into_iter()
            .map(|(id, (x, y))| {
                (
                    Uuid::from_u128(id),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: vec![(Uuid::from_u128(PATH_ENTITY), entity)],
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
    }
}

/// Straight path from the origin two units along world Z.
fn line_path() -> Sketch {
    path_sketch(
        vec![(40, (0.0, 0.0)), (41, (0.0, 2.0))],
        SketchEntity::Line {
            start: Uuid::from_u128(40),
            end: Uuid::from_u128(41),
        },
    )
}

fn sweep_step() -> ModelingOperation {
    ModelingOperation::Sweep(Sweep {
        profile_sketch: Uuid::from_u128(PROFILE),
        regions: RegionSelection::All,
        path_sketch: Uuid::from_u128(PATH),
        path_entity: Some(Uuid::from_u128(PATH_ENTITY)),
        mode: ExtrudeMode::Add,
    })
}

fn swept_prism() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(line_path()));
    add(&mut pd, SWEEP, sweep_step());
    pd
}

#[test]
fn sweep_along_line_builds_prism() {
    let pd = swept_prism();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 0.2 * 0.2 * 2.0;
    assert!(
        (built.shape.mass() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.mass()
    );
    // Side faces combine the profile fragment with the path fragment.
    let sides: Vec<NameTag> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(SWEEP))
        .filter_map(|n| match n.tag {
            NameTag::SweepSide { path, .. } if path.entity == Uuid::from_u128(PATH_ENTITY) => {
                Some(n.tag)
            }
            _ => None,
        })
        .collect();
    assert_eq!(sides.len(), 4, "{sides:?}");
}

#[test]
fn sweep_along_arc_matches_pappus_volume() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    // Quarter arc of radius 1 starting at the origin, centered at (1, 0).
    add(
        &mut pd,
        PATH,
        ModelingOperation::Sketch(path_sketch(
            vec![(40, (1.0, 0.0)), (41, (0.0, 0.0)), (42, (1.0, -1.0))],
            SketchEntity::Arc {
                center: Uuid::from_u128(40),
                start: Uuid::from_u128(41),
                end: Uuid::from_u128(42),
            },
        )),
    );
    add(&mut pd, SWEEP, sweep_step());
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // Pappus: profile area times the path length of its centroid.
    let expected = 0.2 * 0.2 * FRAC_PI_2;
    assert!(
        (built.shape.mass() - expected).abs() < 1e-4,
        "mass: {} vs {expected}",
        built.shape.mass()
    );
}

#[test]
fn sweep_side_ref_survives_profile_edit() {
    let mut pd = swept_prism();
    let first = pd.build();
    let side_ref = first
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = first.names.name_of(&sub)?;
            matches!(name.tag, NameTag::SweepSide { .. }).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the prism has a named sweep side face");
    // Widen the profile from 0.2 to 0.3 along x.
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PROFILE),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(11),
            pos: Point2D::new(0.2, -0.1),
        }),
    });
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(PROFILE),
        change: ModelingChange::Sketch(SketchChange::MovePoint {
            id: Uuid::from_u128(12),
            pos: Point2D::new(0.2, 0.1),
        }),
    });
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = 0.3 * 0.2 * 2.0;
    assert!(
        (built.shape.mass() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.mass()
    );
    assert_eq!(
        built.names.resolve(&side_ref.name).len(),
        1,
        "the picked side face still resolves after the profile edit"
    );
}

#[test]
fn sweep_with_missing_path_entity_reports_error() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(&mut pd, PATH, ModelingOperation::Sketch(line_path()));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(PROFILE),
            regions: RegionSelection::All,
            path_sketch: Uuid::from_u128(PATH),
            path_entity: Some(Uuid::from_u128(999)),
            mode: ExtrudeMode::Add,
        }),
    );
    let built = pd.build();
    assert!(
        built
            .errors
            .iter()
            .any(|e| e.step == Uuid::from_u128(SWEEP)),
        "{:?}",
        built.errors
    );
}

#[test]
fn sweep_without_path_builds_nothing_quietly() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(profile_sketch()),
    );
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: Uuid::from_u128(PROFILE),
            regions: RegionSelection::All,
            ..Sweep::default()
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.mass().abs() < 1e-9);
}
