use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::loft::Loft;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::topo::name::{CapSide, NameTag, RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;

const BOTTOM: u128 = 100;
const TOP: u128 = 200;
const LOFT: u128 = 300;

/// Square of the given half side centered on the plane origin.
fn square_sketch(plane: SketchPlane, id_base: u128, half: f64) -> Sketch {
    let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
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
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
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
        from_circles: vec![],
    }
}

fn lofted_frustum() -> PersistentData {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOTTOM,
        ModelingOperation::Sketch(square_sketch(SketchPlane::World(Plane::XY), 10, 0.5)),
    );
    add(
        &mut pd,
        TOP,
        ModelingOperation::Sketch(square_sketch(
            SketchPlane::World(Plane::XY).with_offset(1.0),
            40,
            0.25,
        )),
    );
    add(
        &mut pd,
        LOFT,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(BOTTOM), Uuid::from_u128(TOP)],
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain::default(),
        }),
    );
    pd
}

/// Frustum between a unit square and a half square, one unit apart.
fn frustum_volume(a1: f64, a2: f64) -> f64 {
    (a1 + a2 + (a1 * a2).sqrt()) / 3.0
}

#[test]
fn loft_between_squares_builds_frustum() {
    let pd = lofted_frustum();
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = frustum_volume(1.0, 0.25);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    let step_names: Vec<NameTag> = built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .filter(|n| n.step == Uuid::from_u128(LOFT))
        .map(|n| n.tag)
        .collect();
    let caps: Vec<&NameTag> = step_names
        .iter()
        .filter(|t| matches!(t, NameTag::ExtrudeCap { .. }))
        .collect();
    let sides: Vec<&NameTag> = step_names
        .iter()
        .filter(|t| matches!(t, NameTag::LoftSide { section: 0, .. }))
        .collect();
    assert_eq!(caps.len(), 2, "{step_names:?}");
    assert!(
        caps.iter().any(|t| matches!(
            t,
            NameTag::ExtrudeCap {
                side: CapSide::Start,
                ..
            }
        )),
        "{caps:?}"
    );
    assert_eq!(sides.len(), 4, "{step_names:?}");
}

#[test]
fn loft_side_ref_survives_section_edit() {
    let mut pd = lofted_frustum();
    let first = pd.build();
    let side_ref = first
        .shape
        .faces()
        .find_map(|f| {
            let sub = Shape::from_face(&f);
            let name = first.names.name_of(&sub)?;
            matches!(name.tag, NameTag::LoftSide { .. }).then(|| TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: NameRegistry::fingerprint(&sub),
                adjacency: vec![],
            })
        })
        .expect("the frustum has a named loft side face");
    // Grow the top square from 0.5 to 0.6 wide.
    let moves = [
        (40, (-0.3, -0.3)),
        (41, (0.3, -0.3)),
        (42, (0.3, 0.3)),
        (43, (-0.3, 0.3)),
    ];
    for (id, (x, y)) in moves {
        pd.apply(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(TOP),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: Uuid::from_u128(id),
                pos: Point2D::new(x, y),
            }),
        });
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let expected = frustum_volume(1.0, 0.36);
    assert!(
        (built.shape.volume() - expected).abs() < 1e-6,
        "mass: {} vs {expected}",
        built.shape.volume()
    );
    assert_eq!(
        built.names.resolve(&side_ref.name).len(),
        1,
        "the picked side face still resolves after the section edit"
    );
}

#[test]
fn loft_with_missing_sketch_reports_error() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOTTOM,
        ModelingOperation::Sketch(square_sketch(SketchPlane::World(Plane::XY), 10, 0.5)),
    );
    add(
        &mut pd,
        LOFT,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(BOTTOM), Uuid::from_u128(999)],
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain::default(),
        }),
    );
    let built = pd.build();
    assert!(
        built.errors.iter().any(|e| e.step == Uuid::from_u128(LOFT)),
        "{:?}",
        built.errors
    );
}

#[test]
fn a_loft_over_a_sketch_that_lost_its_shape_says_which_way_to_mend_it() {
    let mut pd = lofted_frustum();
    let edit = |change| ModelingTransaction::Edit {
        step_id: Uuid::from_u128(BOTTOM),
        change: ModelingChange::Sketch(change),
    };
    let message = |pd: &PersistentData| {
        let errors = pd.build().errors;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].step, Uuid::from_u128(LOFT));
        errors[0].error.to_string()
    };
    let mut open = pd.clone();
    open.apply(edit(SketchChange::DeleteEntity {
        id: Uuid::from_u128(20),
    }));
    assert_eq!(
        message(&open),
        "A sketch of this loft has no closed region. Draw a closed shape in it."
    );

    let line = SketchEntity::Line {
        start: Uuid::from_u128(10),
        end: Uuid::from_u128(12),
    };
    pd.apply(edit(SketchChange::AddEntity {
        id: Uuid::from_u128(30),
        entity: line,
    }));
    assert_eq!(
        message(&pd),
        "Each section must be one region of its own sketch. Pick one region per sketch."
    );
}

#[test]
fn loft_with_single_section_builds_nothing_quietly() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        BOTTOM,
        ModelingOperation::Sketch(square_sketch(SketchPlane::World(Plane::XY), 10, 0.5)),
    );
    add(
        &mut pd,
        LOFT,
        ModelingOperation::Loft(Loft {
            sections: vec![Uuid::from_u128(BOTTOM)],
            mode: ExtrudeMode::Add,
            owns_faces: false,
            centerline: CurveChain::default(),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.volume().abs() < 1e-9);
}
