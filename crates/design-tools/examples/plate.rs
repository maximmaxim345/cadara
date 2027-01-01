//! Build and resize a plate in memory with `cargo run -p design-tools --example plate`.

use design_tools::{
    commands::{
        part_edit::{Edit as PartEdit, Mode},
        sketch_edit::{Anchor, Edit as SketchEdit, Length, Plane, Target},
    },
    part_edit, sketch_edit, PlanError,
};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use module::DataSection;
use uuid::Uuid;

const HEIGHT_MM: f64 = 30.0;
const THICKNESS_MM: f64 = 5.0;

// Each planner needs a build of the part as it stands after the preceding edit.
fn apply(part: &mut PersistentData, writes: Vec<ModelingTransaction>) -> BuiltModel {
    for write in writes {
        part.apply(write);
    }
    let model = part.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    model
}

fn check_plate(model: &BuiltModel, width_mm: f64) {
    let volume = model.shape.volume();
    let expected = width_mm * HEIGHT_MM * THICKNESS_MM;
    assert!(
        (volume - expected).abs() < 1e-5,
        "Expected {expected} mm³, got {volume} mm³"
    );
    println!("Plate {width_mm} × {HEIGHT_MM} × {THICKNESS_MM} mm, volume {volume:.2} mm³");
}

fn main() -> Result<(), PlanError> {
    let mut part = PersistentData::default();
    let parameter = PartEdit::AddParameter {
        name: "width".into(),
        expression: "40 mm".into(),
    };
    let (writes, width, _) = part_edit::plan(&part, &part.build(), &parameter, Uuid::new_v4())?;
    let model = apply(&mut part, writes);

    let profile = SketchEdit::Create {
        name: "Profile".into(),
        plane: Some(Plane::Xy),
        datum: None,
        offset_mm: 0.0,
    };
    let (writes, sketch, _) = sketch_edit::plan(&part, &model, &profile, Uuid::new_v4())?;
    let model = apply(&mut part, writes);

    let rectangle = SketchEdit::Rectangle {
        sketch: Target::Id(sketch),
        anchor: Anchor::Center,
        xy_mm: [0.0, 0.0],
        width_mm: Length::Expression("width".into()),
        height_mm: Length::Millimeters(HEIGHT_MM),
    };
    let (writes, _, _) = sketch_edit::plan(&part, &model, &rectangle, Uuid::new_v4())?;
    let model = apply(&mut part, writes);

    let plate = PartEdit::Extrude {
        name: "Plate".into(),
        sketch: Target::Id(sketch),
        regions: None,
        mode: Mode::NewBody,
        depth_mm: Some(THICKNESS_MM),
        symmetric: false,
        taper_deg: 0.0,
        end: None,
    };
    let (writes, _, _) = part_edit::plan(&part, &model, &plate, Uuid::new_v4())?;
    let model = apply(&mut part, writes);
    check_plate(&model, 40.0);

    let resize = PartEdit::EditParameter {
        parameter: Target::Id(width),
        expression: "60 mm".into(),
    };
    let (writes, _, _) = part_edit::plan(&part, &model, &resize, Uuid::new_v4())?;
    let model = apply(&mut part, writes);
    check_plate(&model, 60.0);
    Ok(())
}
