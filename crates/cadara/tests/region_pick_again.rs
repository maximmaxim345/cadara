//! Clicks in an open Profiles field on a step whose picks are partly lost: a region picked anew
//! takes the place of a lost one, and only a region picked anew does.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, X_AXIS,
};
use modeling_module::operation::sketch_pattern::{PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, Project};
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(1000);
const EXTRUDE: Uuid = Uuid::from_u128(1001);
const PATTERN: Uuid = Uuid::from_u128(1002);
const HOLE: Uuid = Uuid::from_u128(11);
const BITE: Uuid = Uuid::from_u128(13);

/// Six holes along X.
fn holes(count: u32) -> SketchPattern {
    SketchPattern::new(
        vec![HOLE],
        PatternKind::Linear {
            first: PatternRow {
                direction: X_AXIS,
                count,
                spacing: 10.0,
            },
            second: None,
        },
    )
}

/// Six holes in a plate, and a disc whose left part another circle cuts off as a crescent.
fn sketch() -> Sketch {
    let mut sketch = Sketch::default();
    let corners = [(-5.0, -5.0), (70.0, -5.0), (70.0, 55.0), (-5.0, 55.0)];
    let centers = [(10.0, 10.0), (10.0, 40.0), (13.0, 40.0)];
    for (n, (x, y)) in (21..).zip(corners).chain((1..).zip(centers)) {
        let pos = Point2D::new(x, y);
        sketch
            .points
            .push((Uuid::from_u128(n), SketchPoint { pos, fixed: false }));
    }
    for n in 0..4 {
        let line = SketchEntity::Line {
            start: Uuid::from_u128(21 + n),
            end: Uuid::from_u128(21 + (n + 1) % 4),
        };
        sketch.entities.push((Uuid::from_u128(31 + n), line));
    }
    for (n, radius) in [(1, 3.0), (2, 8.0), (3, 8.0)] {
        let center = Uuid::from_u128(n);
        sketch.entities.push((
            Uuid::from_u128(10 + n),
            SketchEntity::Circle { center, radius },
        ));
    }
    sketch.apply_change(SketchChange::SetPattern {
        id: PATTERN,
        pattern: holes(6),
    });
    sketch
}

const CRESCENT: (f64, f64) = (3.5, 40.0);

/// A part extruding the regions of `sketch` at `probes`, picked by a build from before `RegionRef::must_keep_half` when `saved`, in which the holes then become four and the bite moves into the disc.
fn changed_after_picking(probes: &[(f64, f64)], saved: bool) -> WorkspaceHarness {
    let sketch = sketch();
    let profile = build_profile(SKETCH, &sketch);
    let picks = probes
        .iter()
        .map(|&(x, y)| {
            let probe = Point2D::new(x, y);
            let region = profile.region_containing(probe).expect("a region there");
            RegionRef {
                must_keep_half: !saved,
                ..RegionRef::new(region.key.clone(), probe)
            }
        })
        .collect();
    let picks = sketch.region_picks(SKETCH, picks);
    let extrude = Extrude {
        sketch_id: SKETCH,
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::Regions(picks),
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    let create = |id, name: &str, operation| {
        ModelingTransaction::Create(Create {
            id,
            before: None,
            name: name.into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        })
    };
    let edit = |change| ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(change),
    };

    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let _ = view.create_document::<ModelingModule>(&mut cb, "/Part".try_into().unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view.open_data_by_type::<ModelingModule>().next().unwrap();
    for transaction in [
        create(SKETCH, "Sketch", ModelingOperation::Sketch(sketch)),
        create(EXTRUDE, "Extrude", ModelingOperation::Extrude(extrude)),
        edit(SketchChange::SetPattern {
            id: PATTERN,
            pattern: holes(4),
        }),
        edit(SketchChange::SetCircleRadius {
            id: BITE,
            radius: 3.0,
        }),
    ] {
        part.apply_persistent(transaction, &mut cb);
    }
    let data = part.id;
    project.apply_changes(cb, &reg).unwrap();

    let dir = std::env::temp_dir().join(format!("cadara-region-again-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        storage::layout::log_path(&dir),
        project.to_bytes(&reg).unwrap(),
    )
    .unwrap();
    let mut part = WorkspaceHarness::load(&dir, data);
    std::fs::remove_dir_all(&dir).unwrap();
    part.msg("view:top");
    part.msg("fit");
    part
}

fn build(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build()
}

/// Clicks the disc around the bite in the Extrude's dialog and accepts it.
fn pick_the_disc(part: &mut WorkspaceHarness) {
    part.msg("select:1");
    part.click_world([CRESCENT.0, CRESCENT.1, 0.0]);
    part.msg("accept");
}

fn assert_solids(part: &WorkspaceHarness, count: usize) {
    let built = build(part);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.shape.solids().len(), count);
}

#[test]
fn picking_again_beside_followed_copies_replaces_the_lost_region() {
    let mut probes: Vec<(f64, f64)> = (1..=6).map(|n| (10.0 * f64::from(n), 10.0)).collect();
    probes.push(CRESCENT);
    let mut part = changed_after_picking(&probes, false);
    assert_eq!(build(&part).errors.len(), 1);
    pick_the_disc(&mut part);
    assert_solids(&part, 5);
}

#[test]
fn picking_again_replaces_a_copy_that_is_gone() {
    for saved in [false, true] {
        let mut part = changed_after_picking(&[(60.0, 10.0)], saved);
        assert_eq!(build(&part).errors.len(), 1, "saved: {saved}");
        pick_the_disc(&mut part);
        assert_solids(&part, 1);
    }
}
