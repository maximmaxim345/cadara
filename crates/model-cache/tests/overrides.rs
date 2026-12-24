use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::{
    DistanceAxis, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint,
    ORIGIN, X_AXIS,
};
use modeling_module::operation::sketch_pattern::{
    mixed_copy_id, PatternKind, PatternRow, SketchPattern,
};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// The extrude of the unit cube `Fixture::part` builds.
const EXTRUDE: u128 = 2;

/// A leg part whose cube is `depth` (1 mm) high, placed by `instances` in a table.
fn table(instances: &[u128]) -> (Fixture, project::DataId, project::DataId, Parameter) {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(EXTRUDE),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let table = f.assembly();
    for id in instances {
        f.place(table, *id, leg, 0.0);
    }
    (f, leg, table, depth)
}

fn set_depth(
    f: &mut Fixture,
    table: project::DataId,
    instance: u128,
    depth: &Parameter,
    text: &str,
) {
    let overrides = ParameterOverrides::from([(depth.id, Expression::new(text, Units::default()))]);
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(instance),
            change: InstanceChange::SetOverrides(overrides),
        },
    );
}

/// The part each instance of `table` places, in instance order.
fn sources(cache: &ModelCache, f: &Fixture, table: project::DataId) -> Vec<Arc<BuiltModel>> {
    let built = cache.built(&f.view(), table).unwrap();
    built
        .occurrences
        .iter()
        .map(|o| Arc::clone(&o.source))
        .collect()
}

fn height(model: &BuiltModel) -> f64 {
    let (min, max) = model.shape.bounding_box().unwrap();
    max[2] - min[2]
}

#[test]
fn each_instance_builds_its_part_with_its_own_overrides() {
    let (mut f, _, table, depth) = table(&[1, 2, 3]);
    set_depth(&mut f, table, 2, &depth, "3 mm");
    set_depth(&mut f, table, 3, &depth, "depth * 5");
    let heights: Vec<f64> = sources(&ModelCache::new(modules::kinds()), &f, table)
        .iter()
        .map(|s| height(s))
        .collect();
    assert!(
        heights
            .iter()
            .zip([1.0, 3.0, 5.0])
            .all(|(h, want)| (h - want).abs() < 1e-6),
        "{heights:?}"
    );
}

#[test]
fn instances_with_the_same_effective_overrides_share_one_build() {
    let (mut f, leg, table, depth) = table(&[1, 2, 3, 4]);
    set_depth(&mut f, table, 1, &depth, "3 mm");
    set_depth(&mut f, table, 2, &depth, "3 mm");
    set_depth(&mut f, table, 3, &depth, "1 mm");
    let cache = ModelCache::new(modules::kinds());
    let placed = sources(&cache, &f, table);
    let plain = cache.built(&f.view(), leg).unwrap();
    assert!(Arc::ptr_eq(&placed[0], &placed[1]));
    assert!(Arc::ptr_eq(&placed[2], &plain) && Arc::ptr_eq(&placed[3], &plain));
}

#[test]
fn an_override_follows_its_parameter_through_a_rename() {
    let (mut f, leg, table, depth) = table(&[1]);
    set_depth(&mut f, table, 1, &depth, "3 mm");
    f.modeling(
        leg,
        ModelingTransaction::RenameParameter {
            from: "depth".into(),
            to: "height".into(),
        },
    );
    assert!(
        (height(&sources(&ModelCache::new(modules::kinds()), &f, table)[0]) - 3.0).abs() < 1e-6
    );
}

#[test]
fn the_assembly_build_names_the_step_only_an_override_fails() {
    let (mut f, _, table, depth) = table(&[1, 2]);
    set_depth(&mut f, table, 2, &depth, "0 mm");
    let Some(built) = ModelCache::new(modules::kinds())
        .shown(&f.view(), table)
        .and_then(|shown| shown.output::<assembly_module::build::BuiltAssembly>())
    else {
        panic!("an assembly shows as one");
    };
    assert_eq!(
        built.override_failures,
        vec![(Uuid::from_u128(2), Uuid::from_u128(EXTRUDE))]
    );
}

/// A sketch of a line from the origin, `length` long as the parameter says, and a row of it 50
/// along another line, which ends on the copy (`docs/specs/sketch-patterns.md` section 1).
fn row_along_its_own_copy() -> (Sketch, Uuid) {
    let id = |n: u128| Uuid::from_u128(n << 100);
    let point = |n, x, y| SketchChange::AddPoint {
        id: id(n),
        point: SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    };
    let line = |n, start, end| SketchChange::AddEntity {
        id: id(n),
        entity: SketchEntity::Line { start, end },
    };
    let row = |direction| SketchChange::SetPattern {
        id: id(21),
        pattern: SketchPattern::new(
            vec![id(11)],
            PatternKind::Linear {
                first: PatternRow {
                    direction,
                    count: 2,
                    spacing: 50.0,
                },
                second: None,
            },
        ),
    };
    let hold = |n, constraint| SketchChange::AddConstraint {
        id: id(n),
        constraint,
    };
    let copied = mixed_copy_id(id(21), id(2), 1);
    let changes = [
        SketchChange::SettleCopies,
        point(1, 0.0, 0.0),
        point(2, 20.0, 0.0),
        line(11, id(1), id(2)),
        point(5, -20.0, 0.0),
        row(X_AXIS),
        line(14, id(5), copied),
        row(id(14)),
        hold(
            40,
            SketchConstraint::Coincident {
                a: ORIGIN,
                b: id(1),
            },
        ),
        hold(41, SketchConstraint::Horizontal { line: id(11) }),
        hold(
            42,
            SketchConstraint::Distance {
                a: id(1),
                b: id(2),
                value: 20.0,
                axis: DistanceAxis::Aligned,
            },
        ),
    ];
    let mut sketch = Sketch::default();
    for change in changes {
        sketch.apply_change(change);
    }
    (sketch, copied)
}

#[test]
fn an_override_moves_the_copies_a_pattern_is_measured_from() {
    let sketch_step = 3;
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let length = Parameter::new("length", "20 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(length.clone()));
    let (sketch, copied) = row_along_its_own_copy();
    f.step(leg, sketch_step, ModelingOperation::Sketch(sketch));
    f.modeling(
        leg,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(sketch_step),
            input: Input::Dimension(Uuid::from_u128(42 << 100)),
            expression: Some(Expression::new("length", Units::default())),
            settled: None,
        },
    );
    let table = f.assembly();
    for id in [1, 2, 3] {
        f.place(table, id, leg, 0.0);
    }
    set_depth(&mut f, table, 2, &length, "25 mm");
    set_depth(&mut f, table, 3, &length, "40 mm");
    let ends: Vec<f64> = sources(&ModelCache::new(modules::kinds()), &f, table)
        .iter()
        .map(|model| {
            let drawn = model.sketches.iter().map(|(_, sketch)| sketch);
            let end = drawn.filter_map(|sketch| sketch.point_position(copied));
            end.map(|end| end.x).next().expect("the copy is built")
        })
        .collect();
    let off = |(end, want): (&f64, f64)| (end - want).abs();
    assert!(
        ends.iter()
            .zip([70.0, 75.0, 90.0])
            .map(off)
            .all(|d| d < 1e-6),
        "{ends:?}"
    );
}
