//! The face between two circles is one pick. The inner disk is a different one.
use super::{
    batch, cache, part_edit, DataId, DocumentId, Edit, Error, Fixture, GeometryKey, Inspection,
    Item, Kind, ModelingModule, ModelingOperation, Operation, PlanError, Project, Selection,
    SelectionKind, Source, Uuid,
};
use crate::bare::bare;
use modeling_module::operation::{
    extrude::RegionSelection,
    sketch::{Point2D, Sketch, SketchEntity, SketchPoint},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::f64::consts::PI;

const SKETCH: Uuid = Uuid::from_u128(10);

fn ring(f: &mut Fixture, step: Uuid, data: DataId) {
    f.step(data, step.as_u128(), ModelingOperation::Sketch(circles()));
}

fn circles() -> Sketch {
    let center = Uuid::new_v4();
    Sketch {
        points: vec![(
            center,
            SketchPoint {
                pos: Point2D::new(0., 12.),
                fixed: false,
            },
        )],
        entities: [4., 3.]
            .map(|radius| (Uuid::new_v4(), SketchEntity::Circle { center, radius }))
            .into(),
        ..Sketch::default()
    }
}

fn annulus(f: &Fixture, doc: DocumentId, data: DataId) -> (Selection, GeometryKey) {
    let view = f.view();
    let inspect = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let kind = Kind::Region(SKETCH);
    let regions = inspect.page(kind, 0).unwrap().0;
    assert_eq!(regions.len(), 2);
    let key = regions
        .into_iter()
        .find(|key| matches!(inspect.resolve(key, kind), Ok(Item::Region(r)) if r.holes.len() == 1))
        .unwrap();
    (
        Selection {
            snapshot: Uuid::new_v4(),
            document: doc.uuid(),
            id: Uuid::new_v4(),
            path: vec![],
            kind: SelectionKind::Region,
        },
        key,
    )
}

fn collar(revolve: bool) -> Value {
    if revolve {
        json!({"action":"revolve","name":"Bend","mode":"new_body",
            "sketch":SKETCH,"axis":"x","angle_deg":360})
    } else {
        json!({"action":"extrude","name":"Collar","mode":"new_body",
            "sketch":SKETCH,"depth_mm":10})
    }
}

#[test]
fn the_selected_ring_stays_hollow_after_reopen_and_omitting_regions_still_fills_it() {
    for (selected, revolve) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<ModelingModule>();
        ring(&mut f, SKETCH, data);
        let (pick, key) = annulus(&f, doc, data);
        let keys = BTreeMap::from([(pick.id, key)]);
        let mut edit = collar(revolve);
        if selected {
            edit["regions"] = json!([pick]);
        }
        let edit: Edit = serde_json::from_value(edit).unwrap();
        let view = f.view();
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent;
        let seed = Uuid::new_v4();
        let simple = part_edit::plan(part, &part.build(), &edit, seed);
        let (writes, _, _) = if selected {
            assert_eq!(simple.unwrap_err(), PlanError::Invalid);
            part_edit::plan_selected(&view, &cache(), data, &edit, seed, &keys).unwrap()
        } else {
            simple.unwrap()
        };
        let op = Operation::PartEdit {
            document: doc.uuid(),
            inline_part: None,
            output: None,
            edit,
        };
        let (report, _) = batch::plan_checked(
            f.project(),
            f.registry(),
            &cache(),
            &[op],
            true,
            &keys,
            |_, _, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(report["diagnostics"], json!([]));
        assert_eq!(writes.len(), 1);
        f.part_change(data, writes.into_iter().next().unwrap());
        let bytes = f.project().to_bytes(f.registry()).unwrap();
        let restored = Project::from_bytes(&bytes, f.registry()).unwrap();
        let view = restored.create_view(f.registry()).unwrap();
        let part = view
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent;
        let mut feature = part.steps().last().unwrap().operation.clone();
        match feature.regions_mut().unwrap() {
            RegionSelection::All => assert!(!selected),
            RegionSelection::Regions(refs) => {
                assert!(selected);
                assert_eq!(refs.len(), 1);
                part_edit::check_region_picks((part, &[]), SKETCH, refs).unwrap();
                refs[0].probe.x += 0.1;
                assert!(part_edit::check_region_picks((part, &[]), SKETCH, refs).is_err());
            }
        }
        let model = part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let area = if selected { 7. * PI } else { 16. * PI };
        let travel = if revolve { 24. * PI } else { 10. };
        assert!(
            (model.shape.volume() - area * travel).abs() < 1e-5,
            "selected {selected}, revolve {revolve}, volume {}",
            model.shape.volume()
        );
    }
}

#[test]
fn an_identical_outline_elsewhere_or_a_second_handle_cannot_redirect_a_pick() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    ring(&mut f, SKETCH, data);
    let other = Uuid::new_v4();
    ring(&mut f, other, data);
    let (pick, key) = annulus(&f, doc, data);
    let second = Selection {
        id: Uuid::new_v4(),
        ..pick.clone()
    };
    let keys = BTreeMap::from([(pick.id, key.clone()), (second.id, key)]);
    let plan = |sketch, regions| Operation::PartEdit {
        document: doc.uuid(),
        inline_part: None,
        output: None,
        edit: {
            let mut input = collar(false);
            input["sketch"] = json!(sketch);
            input["regions"] = regions;
            serde_json::from_value(input).unwrap()
        },
    };
    let attempt = |ops: &[Operation]| {
        batch::plan_checked(
            f.project(),
            f.registry(),
            &cache(),
            ops,
            true,
            &keys,
            |_, _, _, _| Ok(()),
        )
    };
    for bad in [
        plan(other, json!([pick])),
        plan(SKETCH, json!([pick, second])),
    ] {
        assert_eq!(attempt(&[bad]).unwrap_err(), Error::Stale.at(0));
    }
    let one = || plan(SKETCH, json!([pick]));
    assert!(attempt(&[one()]).is_ok());
    assert_eq!(
        bare(attempt(&[one(), one()]).unwrap_err()),
        Error::Stale.at(1)
    );
    assert_eq!(
        f.view()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .steps()
            .len(),
        2
    );
}

#[test]
fn returning_to_the_previous_shape_does_not_refresh_a_pick() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    ring(&mut f, SKETCH, data);
    let (other, second) = f.document::<ModelingModule>();
    ring(&mut f, SKETCH, second);
    let (pick, key) = annulus(&f, doc, data);
    let keys = BTreeMap::from([(pick.id, key)]);
    let op = |document: DocumentId, edit| Operation::PartEdit {
        document: document.uuid(),
        inline_part: None,
        output: None,
        edit: serde_json::from_value(edit).unwrap(),
    };
    let rename = |id, name| op(id, json!({"action":"rename", "step":SKETCH, "name":name}));
    let add = || {
        let mut edit = collar(false);
        edit["regions"] = json!([pick]);
        op(doc, edit)
    };
    let attempt = |ops: &[Operation]| {
        batch::plan_checked(
            f.project(),
            f.registry(),
            &cache(),
            ops,
            true,
            &keys,
            |_, _, _, _| Ok(()),
        )
    };
    // Two Parts may have identical step IDs. Only edits of this Part expire its picks.
    assert!(attempt(&[rename(other, "Temporary"), add()]).is_ok());
    let back = [rename(doc, "Temporary"), rename(doc, "Step 10"), add()];
    assert_eq!(bare(attempt(&back).unwrap_err()), Error::Stale.at(2));
}

#[test]
fn the_profile_budget_is_checked_even_for_a_sketch_with_only_two_regions() {
    // The points add solver inputs without changing either selectable region.
    for total in [256, 257] {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<ModelingModule>();
        let mut shape = circles();
        for x in 3..total {
            shape.points.push((
                Uuid::new_v4(),
                SketchPoint {
                    pos: Point2D::new(f64::from(x), 0.),
                    fixed: false,
                },
            ));
        }
        f.step(data, SKETCH.as_u128(), ModelingOperation::Sketch(shape));
        let (pick, key) = annulus(&f, doc, data);
        let mut create = collar(false);
        create["regions"] = json!([pick]);
        let result = part_edit::plan_selected(
            &f.view(),
            &cache(),
            data,
            &serde_json::from_value(create).unwrap(),
            Uuid::new_v4(),
            &BTreeMap::from([(pick.id, key)]),
        );
        if total == 256 {
            result.unwrap();
        } else {
            assert!(matches!(result.unwrap_err(), PlanError::Limit(l) if l.most == 256));
        }
    }
}
