//! Build a hollow reducer in memory with `cargo run -p design-tools --example reducer`.
//! A single inlet diameter drives both ends. The outlet is half as wide, and
//! the radial wall stays 2 mm thick as the inlet changes.

use design_tools::{
    commands::{
        part_edit::{Edit as PartEdit, Mode},
        sketch_edit::{Coordinate, Edit as SketchEdit, Length, Plane, Target},
    },
    health, part_edit, sketch_edit, PlanError,
};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use module::DataSection;
use occara::shape::Line;
use std::f64::consts::PI;
use uuid::Uuid;

const LENGTH_MM: f64 = 50.0;
const WALL_MM: f64 = 2.0;

enum Edit {
    Part(PartEdit),
    Sketch(SketchEdit),
}

struct Part {
    data: PersistentData,
    model: BuiltModel,
}

impl Part {
    // A valid command can still break a later step. Keep the last good build
    // and its matching inputs until the entire candidate has built.
    fn apply(&mut self, edit: Edit) -> Result<Uuid, PlanError> {
        let seed = Uuid::new_v4();
        let (writes, id, _) = match edit {
            Edit::Part(edit) => part_edit::plan(&self.data, &self.model, &edit, seed)?,
            Edit::Sketch(edit) => sketch_edit::plan(&self.data, &self.model, &edit, seed)?,
        };
        let mut data = self.data.clone();
        for write in writes {
            data.apply(write);
        }
        let model = data.build();
        if let Some(error) = model.errors.first() {
            return Err(PlanError::Design(error.to_string()));
        }
        *self = Self { data, model };
        Ok(id)
    }

    fn loft(&mut self, name: &str, mode: Mode, inlet: &str, outlet: &str) -> Result<(), PlanError> {
        let mut sections = Vec::new();
        for (end, offset_mm, radius) in [("inlet", 0.0, inlet), ("outlet", LENGTH_MM, outlet)] {
            let sketch = self.apply(Edit::Sketch(SketchEdit::Create {
                name: format!("{name} {end}"),
                plane: Some(Plane::Xy),
                datum: None,
                offset_mm,
            }))?;
            self.apply(Edit::Sketch(SketchEdit::RoundProfile {
                sketch: Target::Id(sketch),
                x_mm: Coordinate::Millimeters(0.0),
                y_mm: Coordinate::Millimeters(0.0),
                radius_mm: Length::Expression(radius.into()),
            }))?;
            sections.push(Target::Id(sketch));
        }
        self.apply(Edit::Part(PartEdit::Loft {
            name: name.into(),
            sections,
            mode,
        }))?;
        Ok(())
    }

    fn check(&self, inlet_mm: f64) -> Result<(), PlanError> {
        let report = health::sketches(&self.data, &self.model)?;
        assert_eq!(report["omitted"], 0);
        let sketches = report["items"].as_array().ok_or(PlanError::Failed)?;
        assert_eq!(sketches.len(), 4);
        for sketch in sketches {
            assert_eq!(sketch["state"], "fully_constrained");
            assert_eq!(sketch["dof"], 0);
            assert_eq!(sketch["dof_without_fixes"], 0);
            assert_eq!(sketch["formula_dimensions"], 1);
        }

        assert_eq!(self.model.body_count(), 1);
        let shape = &self.model.shape;
        assert!(shape.is_valid() && shape.is_closed_solid());
        let axis = Line {
            point: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
        };
        let spans = shape.spans_along(&[axis], 1e-7).ok_or(PlanError::Failed)?;
        assert!(spans[0].is_empty(), "The bore must be open at both ends.");

        let volume = shape.measures().ok_or(PlanError::Failed)?.volume;
        let frustum = |a: f64, b: f64| PI * LENGTH_MM * (a * a + a * b + b * b) / 3.0;
        let outlet_mm = inlet_mm / 2.0;
        let large = inlet_mm / 2.0;
        let small = outlet_mm / 2.0;
        let expected = frustum(large, small) - frustum(large - WALL_MM, small - WALL_MM);
        assert!(
            (volume - expected).abs() < expected * 1e-6,
            "Expected {expected} mm³, got {volume} mm³"
        );
        println!(
            "Reducer {inlet_mm} to {outlet_mm} mm, volume {volume:.3} mm³ (expected {expected:.3} mm³), \
             {} sketches with 0 DOF, {} build errors",
            sketches.len(), self.model.errors.len()
        );
        Ok(())
    }
}

pub(crate) fn main() -> Result<(), PlanError> {
    let data = PersistentData::default();
    let mut part = Part {
        model: data.build(),
        data,
    };
    let inlet = part.apply(Edit::Part(PartEdit::AddParameter {
        name: "inlet".into(),
        expression: "60 mm".into(),
    }))?;
    part.apply(Edit::Part(PartEdit::AddParameter {
        name: "wall".into(),
        expression: format!("{WALL_MM} mm"),
    }))?;
    part.loft("Outside", Mode::NewBody, "inlet / 2", "inlet / 4")?;
    part.loft(
        "Bore",
        Mode::Subtract,
        "inlet / 2 - wall",
        "inlet / 4 - wall",
    )?;

    let resize = |diameter_mm: f64| {
        Edit::Part(PartEdit::EditParameter {
            parameter: Target::Id(inlet),
            expression: format!("{diameter_mm} mm"),
        })
    };
    // Closing the outlet would give the bore a zero radius. Keep the original.
    let original = part.data.clone();
    assert!(matches!(
        part.apply(resize(4.0 * WALL_MM)),
        Err(PlanError::Design(_))
    ));
    assert_eq!(part.data, original);
    part.check(60.0)?;
    part.apply(resize(80.0))?;
    part.check(80.0)
}
