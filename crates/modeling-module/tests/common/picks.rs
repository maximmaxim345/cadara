//! An Extrude of one picked region of a sketch, and edits of that sketch.

use super::rect_sketch;
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection,
};
use modeling_module::operation::sketch::{
    compute_regions, Plane, Point2D, ResolvedFrame, Sketch, SketchChange, SketchEntity,
    SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::profile::RegionRef;
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use module::DataSection;
use uuid::Uuid;

pub const SKETCH_STEP: u128 = 100;
pub const EXTRUDE_STEP: u128 = 200;
pub const DEPTH: f64 = 0.5;

pub fn pt(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    }
}

pub fn add_step(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: "x".into(),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

/// Region reference for the region of `sketch` containing `probe`.
pub fn region_ref_at(sketch: &Sketch, probe: Point2D) -> RegionRef {
    let regions = compute_regions(
        Uuid::from_u128(SKETCH_STEP),
        sketch,
        &ResolvedFrame::world(Plane::XY),
        &NoProject,
    )
    .unwrap();
    let profile = modeling_module::profile::build_profile(Uuid::from_u128(SKETCH_STEP), sketch);
    let region = profile
        .region_containing(probe)
        .expect("a region contains the probe");
    let hit = regions
        .iter()
        .find(|r| r.key == region.key)
        .expect("computed regions cover the profile");
    RegionRef::new(hit.key.clone(), probe)
}

pub fn model_with_selected_region(sketch: Sketch, probe: Point2D) -> PersistentData {
    let reference = region_ref_at(&sketch, probe);
    let mut pd = PersistentData::default();
    add_step(&mut pd, SKETCH_STEP, ModelingOperation::Sketch(sketch));
    add_step(
        &mut pd,
        EXTRUDE_STEP,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH_STEP),
            extent: ExtrudeExtent::Blind { depth: DEPTH },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::Regions(vec![reference]),
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    pd
}

/// An outer 10 x 10 rectangle around an inner 4 x 4 one, with the inner one extruded.
pub fn inner_block() -> PersistentData {
    let mut sketch = rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (10.0, 10.0));
    let inner = rect_sketch(SketchPlane::World(Plane::XY), 101, (3.0, 3.0), (7.0, 7.0));
    sketch.points.extend(inner.points);
    sketch.entities.extend(inner.entities);
    model_with_selected_region(sketch, Point2D::new(4.5, 4.0))
}

pub fn draw_line(pd: &mut PersistentData, id: u128, from: (f64, f64), to: (f64, f64)) {
    for (point, at) in [(id, from), (id + 1, to)] {
        edit_sketch(
            pd,
            SketchChange::AddPoint {
                id: Uuid::from_u128(point),
                point: pt(at.0, at.1),
            },
        );
    }
    edit_sketch(
        pd,
        SketchChange::AddEntity {
            id: Uuid::from_u128(id + 2),
            entity: SketchEntity::Line {
                start: Uuid::from_u128(id),
                end: Uuid::from_u128(id + 1),
            },
        },
    );
}

pub fn found_again(built: &BuiltModel) -> bool {
    built
        .warnings
        .iter()
        .any(|w| w.step == Uuid::from_u128(EXTRUDE_STEP) && w.message.contains("region changed"))
}

pub fn lost(built: &BuiltModel) -> bool {
    built.errors.iter().any(|e| {
        e.step == Uuid::from_u128(EXTRUDE_STEP)
            && e.error == WalkError::Profile(ProfileError::MissingRegion(ProfileFeature::Extrude))
    })
}

/// `pd` with its Extrude's pick as a project saved before `RegionRef::must_keep_half` holds it.
pub fn saved_before(pd: &PersistentData) -> PersistentData {
    let mut pd = pd.clone();
    let step = Uuid::from_u128(EXTRUDE_STEP);
    let picks = pd.steps().iter().find_map(|s| match &s.operation {
        ModelingOperation::Extrude(e) if s.id == step => Some(e.regions.clone()),
        _ => None,
    });
    let Some(RegionSelection::Regions(mut list)) = picks else {
        panic!("the Extrude picks regions");
    };
    for pick in &mut list {
        pick.must_keep_half = false;
    }
    pd.apply(ModelingTransaction::Edit {
        step_id: step,
        change: ModelingChange::Extrude(ExtrudeChange::SetRegions(RegionSelection::Regions(list))),
    });
    pd
}

pub fn edit_sketch(pd: &mut PersistentData, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(SKETCH_STEP),
        change: ModelingChange::Sketch(change),
    });
}
