//! What an assistant may wind from the regions of a sketch.
#[path = "common/budget.rs"]
mod budget;

use budget::check_budget;
use design_tools::commands::{part_edit::Edit, sketch_edit::Edit as SketchEdit};
use design_tools::{
    part_edit::{self, needs_placement_check},
    sketch_edit, PlanError,
};
use modeling_module::{
    number::Number,
    operation::{
        coil::{Coil, CoilChange},
        sketch::{Point2D, SketchChange, SketchEntity, SketchPoint},
        sketch_spline::SplinePoint,
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, Create, ModelingTransaction as Tx, PersistentData, Rename},
};
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

fn draw(part: &mut PersistentData, input: Value) -> Uuid {
    let edit: SketchEdit = serde_json::from_value(input).unwrap();
    let planned = sketch_edit::plan(part, &part.build(), &edit, Uuid::new_v4());
    let (writes, id, _) = planned.unwrap();
    writes.into_iter().for_each(|tx| part.apply(tx));
    id
}

fn add_region(part: &mut PersistentData, sketch: Uuid, index: u32) {
    let center = Uuid::new_v4();
    let pos = Point2D::new(f64::from(index).mul_add(3., 20.), 0.);
    let point = SketchPoint { pos, fixed: false };
    let circle = SketchEntity::Circle { center, radius: 1. };
    for change in [
        SketchChange::AddPoint { id: center, point },
        SketchChange::AddEntity {
            id: Uuid::new_v4(),
            entity: circle,
        },
    ] {
        part.apply(Tx::Edit {
            step_id: sketch,
            change: ModelingChange::Sketch(change),
        });
    }
}

/// A sketch with `regions` circles beside the Z axis.
fn sketch(regions: u32) -> (PersistentData, Uuid) {
    let mut part = PersistentData::default();
    let sketch = draw(
        &mut part,
        json!({"action":"create","name":"Section","plane":"xz"}),
    );
    (0..regions).for_each(|index| add_region(&mut part, sketch, index));
    (part, sketch)
}

fn plan(part: &PersistentData, command: Value) -> Result<Vec<Tx>, PlanError> {
    plan_on(part, &part.build(), command)
}

fn plan_on(
    part: &PersistentData,
    model: &BuiltModel,
    command: Value,
) -> Result<Vec<Tx>, PlanError> {
    let edit: Edit = serde_json::from_value(command).unwrap();
    let planned = part_edit::plan(part, model, &edit, Uuid::new_v4());
    planned.map(|(writes, ..)| writes)
}

fn coil(sketch: Uuid, turns: f64) -> Value {
    json!({"action":"coil","name":"Coil","mode":"new_body","axis":{"kind":"origin","axis":"z"},
        "section":{"kind":"sketch","sketch":sketch},"revolutions":turns,
        "rise":{"kind":"pitch","pitch_mm":2}})
}

/// `part` with the coil the dialog may make, whatever its size.
fn wound(part: &PersistentData, sketch: Uuid, turns: f64) -> (PersistentData, Uuid) {
    let small = plan(part, coil(sketch, 0.5)).expect("a short coil is accepted");
    let [Tx::Create(create)] = small.as_slice() else {
        panic!("a coil is one step");
    };
    let mut create: Create = create.clone();
    Number::Revolutions.set(&mut create.operation, turns);
    let id = create.id;
    let mut part = part.clone();
    part.apply(Tx::Create(create));
    (part, id)
}

fn long(regions: u32, sides: u32, turns: f64) -> PlanError {
    PlanError::Design(format!(
        "This coil takes too long to build. Regions: {regions}, sides: {sides}, turns: {turns}. With one region, sides times turns can be at most 400. With 2 to 16 regions, regions times sides times turns can be at most 120. Each outline counts as at least 4 sides, a circle too."
    ))
}

/// Adds a closed outline of `sides` lines beside the Z axis.
fn add_polygon(part: &mut PersistentData, sketch: Uuid, sides: u32) {
    let corners: Vec<Uuid> = (0..sides).map(|_| Uuid::new_v4()).collect();
    let mut change = |change| {
        part.apply(Tx::Edit {
            step_id: sketch,
            change: ModelingChange::Sketch(change),
        });
    };
    for (index, id) in (0..sides).zip(&corners) {
        let angle = f64::from(index) / f64::from(sides) * std::f64::consts::TAU;
        let pos = Point2D::new(20. + angle.cos(), angle.sin());
        let point = SketchPoint { pos, fixed: false };
        change(SketchChange::AddPoint { id: *id, point });
    }
    for (start, end) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        change(SketchChange::AddEntity {
            id: Uuid::new_v4(),
            entity: SketchEntity::Line {
                start: *start,
                end: *end,
            },
        });
    }
}

#[test]
fn a_new_coil_of_a_sketch_has_a_limit() {
    // One circle fits with all the turns a coil takes.
    let (part, section) = sketch(1);
    assert!(plan(&part, coil(section, 100.)).is_ok());
    let (part, section) = sketch(2);
    assert!(plan(&part, coil(section, 7.5)).is_ok());
    assert_eq!(plan(&part, coil(section, 8.)), Err(long(2, 8, 8.)));
    let (part, section) = sketch(17);
    assert_eq!(plan(&part, coil(section, 0.1)), Err(long(17, 68, 0.1)));
    // A wire of one section has no outline to count.
    let mut wire = coil(section, 100.);
    wire["section"] = json!({"kind":"circle","diameter_mm":1,"coil_diameter_mm":20});
    assert!(plan(&part, wire).is_ok());
}

#[test]
fn the_sides_of_the_outline_count() {
    let (mut part, section) = sketch(0);
    add_polygon(&mut part, section, 40);
    assert!(plan(&part, coil(section, 10.)).is_ok());
    assert_eq!(plan(&part, coil(section, 11.)), Err(long(1, 40, 11.)));

    let (mut part, section) = sketch(0);
    let points = (0..50u32).map(|index| {
        let id = Uuid::new_v4();
        let angle = f64::from(index) / 50. * std::f64::consts::TAU;
        let pos = Point2D::new(20. + angle.cos(), angle.sin());
        let point = SketchPoint { pos, fixed: false };
        part.apply(Tx::Edit {
            step_id: section,
            change: ModelingChange::Sketch(SketchChange::AddPoint { id, point }),
        });
        SplinePoint::new(id)
    });
    let through = points.collect();
    part.apply(Tx::Edit {
        step_id: section,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: Uuid::new_v4(),
            entity: SketchEntity::Spline {
                through,
                closed: true,
            },
        }),
    });
    assert_eq!(plan(&part, coil(section, 9.)), Err(long(1, 50, 9.)));
}

// The coils here are never built, which would take minutes.
#[test]
fn a_later_change_keeps_the_limit_of_a_coil() {
    let (part, section) = sketch(2);
    let model = part.build();
    let (part, id) = wound(&part, section, 7.);
    let turns = |turns: f64| {
        let edit =
            json!({"action":"number","step":id,"field":"revolutions","unit":"turns","value":turns});
        plan_on(&part, &model, edit)
    };
    assert_eq!(turns(9.), Err(long(2, 8, 9.)));
    assert!(turns(6.).is_ok());
    let edit: SketchEdit = serde_json::from_value(
        json!({"action":"rectangle","sketch":section,"anchor":"corner","xy_mm":[40,0],
            "width_mm":2,"height_mm":1}),
    )
    .unwrap();
    let grown = sketch_edit::plan(&part, &model, &edit, Uuid::new_v4());
    assert_eq!(grown.map(|_| ()), Err(long(3, 12, 7.)));

    // A coil a user made larger stays, and may only get smaller.
    let (large, section) = sketch(5);
    let (large, id) = wound(&large, section, 40.);
    let mut renamed = large.clone();
    renamed.apply(Tx::Rename(Rename {
        id,
        new_name: "Spring".to_owned(),
    }));
    assert_eq!(check_budget(&large, &renamed), Ok(()));
    let with = |turns: f64| {
        let mut part = large.clone();
        part.apply(Tx::Edit {
            step_id: id,
            change: ModelingChange::Coil(CoilChange::SetRevolutions(turns)),
        });
        part
    };
    assert_eq!(check_budget(&large, &with(30.)), Ok(()));
    assert_eq!(check_budget(&large, &with(41.)), Err(long(5, 20, 41.)));
}

#[test]
fn a_coil_whose_regions_show_only_in_the_model_is_refused() {
    let (mut part, section) = sketch(1);
    let block = json!({"action":"extrude","name":"Block","mode":"new_body","sketch":section,
        "depth_mm":5});
    for tx in plan(&part, block).unwrap() {
        part.apply(tx);
    }
    let other = draw(
        &mut part,
        json!({"action":"create","name":"Other","plane":"xz"}),
    );
    add_region(&mut part, other, 8);
    let edge = part.build().projectable(other).into_iter().next();
    let edge = edge.expect("the block has edges on the plane");
    part.apply(Tx::Edit {
        step_id: other,
        change: ModelingChange::Sketch(SketchChange::AddEntity {
            id: edge.id,
            entity: edge.entity,
        }),
    });
    let Err(PlanError::Design(reason)) = plan(&part, coil(other, 1.)) else {
        panic!("its regions can't be counted");
    };
    assert!(reason.contains("can't be checked"), "{reason}");
}

/// The host looks at the budget only of Parts and edits with such a step.
#[test]
fn a_coil_of_a_sketch_asks_for_the_check() {
    let (part, section) = sketch(1);
    let (part, _) = wound(&part, section, 1.);
    assert!(needs_placement_check(&part.steps()[1].operation));
    let wire = ModelingOperation::Coil(Coil::default());
    assert!(!needs_placement_check(&wire));
}
