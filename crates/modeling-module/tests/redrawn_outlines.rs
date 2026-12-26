//! An Extrude whose whole sketch is deleted and drawn again takes the region drawn in its place.
#![allow(
    clippy::disallowed_methods,
    reason = "tests measure with the platform's math"
)]

mod common;

use common::add;
use common::datums::{circle, id};
use common::drum::{
    disc, drawn, drum, edit, extrude, fillet, line, pick, polygon, rim, says, sketch, CENTER,
    CIRCLE, DRUM, FILLET, HIGH, R, SKETCH,
};
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::revolve::Revolve;
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, PlaneFrame, Sketch, SketchChange, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::profile::{build_profile, RegionRef};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{ChangeBuilder, ModuleRegistry, Project, UserId};
use std::f64::consts::{PI, TAU};

const SECOND: u128 = 3;
const BOSS: u128 = 4;
const SHELL: u128 = 6;
const HEXAGON: u128 = 2000;
const CHANGED: &str =
    "A picked region changed, so the shape may be wrong. Check it, or pick the regions again.";
const GONE: &str = "A picked region is no longer in its sketch. Pick the regions again.";

/// The area of a hexagon with its corners `radius` away from its middle.
fn hexagon(radius: f64) -> f64 {
    1.5 * 3f64.sqrt() * radius * radius
}

#[track_caller]
fn assert_near(is: f64, want: f64) {
    assert!((is - want).abs() < 1e-6 * want, "{is} is not {want}");
}

/// The pick of the drum's outline as it is stored.
fn stored(pd: &PersistentData) -> RegionRef {
    let step = pd.steps().iter().find(|s| s.id == id(DRUM));
    match &step.expect("the drum stands").operation {
        ModelingOperation::Extrude(e) => match &e.regions {
            RegionSelection::Regions(picks) => picks[0].clone(),
            RegionSelection::All => panic!("it picks one region"),
        },
        other => panic!("an extrusion, not {other:?}"),
    }
}

fn delete(pd: &mut PersistentData, curve: u128) {
    edit(pd, SketchChange::DeleteEntity { id: id(curve) });
}

/// The transaction of Looks right on the changed region.
#[track_caller]
fn looks_right(built: &BuiltModel) -> ModelingTransaction {
    let warning = built.warnings.iter().find(|w| w.step == id(DRUM));
    let accept = warning.and_then(|w| w.accept.first().cloned());
    accept.expect("Looks right is offered")
}

/// A drum with a round boss sketched on its top, its rim rounded, then hollowed from below.
fn part() -> PersistentData {
    let mut pd = drum(R, 0.0);
    let top = pick(&pd.build(), true, [0.0, 0.0, HIGH], disc(R));
    let plane = SketchPlane::Face {
        reference: Box::new(top),
        frame_hint: PlaneFrame::new([0.0, 0.0, HIGH], [0.0, 0.0, 1.0]),
    };
    let second = circle(plane, (0.0, 0.0), 32.0, 200);
    let boss = extrude(SECOND, &second, 60.0, 0.0);
    add(&mut pd, SECOND, ModelingOperation::Sketch(second));
    add(&mut pd, BOSS, boss);
    let edge = rim(&pd.build(), HIGH, R);
    fillet(&mut pd, edge, 12.0);
    let bottom = pick(&pd.build(), true, [0.0; 3], disc(R));
    let shell = Shell {
        thickness: -2.0,
        faces: vec![bottom],
    };
    add(&mut pd, SHELL, ModelingOperation::Shell(shell));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    pd
}

#[test]
fn later_steps_follow_a_circle_redrawn_as_a_hexagon_but_picks_of_its_edges() {
    let mut pd = part();
    delete(&mut pd, CIRCLE);
    polygon(&mut pd, HEXAGON, 6, R, (0.0, 0.0));
    let built = pd.build();
    assert_eq!(says(&built, DRUM), [CHANGED]);
    let failed: Vec<_> = built.errors.iter().map(|e| e.step).collect();
    assert_eq!(failed, [id(FILLET)], "{:?}", built.errors);
    // Walls and a top of 2 mm, with the boss of 32 mm hollowed as well and the wall round where
    // the boss meets the top.
    let around = TAU * 4f64.mul_add(32.0 - 1.0, -(PI * 32.0 - 8.0 / 3.0));
    let hollow = hexagon(R - 4.0 / 3f64.sqrt()) * (HIGH - 2.0) + disc(30.0) * 60.0 + around;
    let filled = hexagon(R) * HIGH + disc(32.0) * 60.0;
    assert_near(built.shape.volume(), filled - hollow);

    let warning = built.warnings.iter().find(|w| w.step == id(DRUM));
    let again = warning.and_then(|w| w.pick_again.as_ref());
    assert!(again.is_some(), "Pick again is offered beside Looks right");

    pd.apply(looks_right(&built));
    let after = pd.build();
    assert!(after.warnings.is_empty(), "{:?}", after.warnings);
    assert_eq!(after.errors.len(), 1);
    assert_near(after.shape.volume(), built.shape.volume());
}

#[test]
fn an_accepted_outline_is_found_by_its_own_curves_from_then_on() {
    let mut pd = drum(R, 0.0);
    let key = stored(&pd).key;
    delete(&mut pd, CIRCLE);
    polygon(&mut pd, HEXAGON, 6, R, (0.0, 0.0));
    let built = pd.build();
    assert_near(built.shape.volume(), hexagon(R) * HIGH);
    pd.apply(looks_right(&built));
    assert_eq!(says(&pd.build(), DRUM), [""; 0]);
    assert_eq!(stored(&pd).key, key, "the names of the faces stay");

    // A line across it, which takes both halves as for any pick.
    let mut split = pd.clone();
    line(&mut split, 3000, [(-200.0, 0.0), (200.0, 0.0)]);
    let halves = split.build();
    assert_eq!(says(&halves, DRUM), [CHANGED]);
    assert_near(halves.shape.volume(), hexagon(R) * HIGH);

    // Drawn a third time, it follows again.
    for side in 0..6 {
        delete(&mut pd, HEXAGON + 10 * side + 2);
    }
    assert_eq!(says(&pd.build(), DRUM), [GONE]);
    polygon(&mut pd, 4000, 4, 50.0, (0.0, 0.0));
    let square = pd.build();
    assert_eq!(says(&square, DRUM), [CHANGED]);
    assert_near(square.shape.volume(), 2.0 * 50.0 * 50.0 * HIGH);
}

#[test]
fn a_revolve_follows_a_redrawn_outline_as_well() {
    let ring = circle(SketchPlane::World(Plane::XZ), (50.0, 0.0), 10.0, CENTER);
    let profile = build_profile(id(SKETCH), &ring);
    let region = &profile.regions[0];
    let revolve = Revolve {
        sketch_id: id(SKETCH),
        axis: Some(Axis::picked(AxisRef::World(WorldAxis::Z))),
        angle: TAU,
        regions: RegionSelection::Regions(vec![profile.pick(region, region.probe)]),
        ..Revolve::default()
    };
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(ring));
    add(&mut pd, DRUM, ModelingOperation::Revolve(revolve));
    delete(&mut pd, CIRCLE);
    polygon(&mut pd, HEXAGON, 6, 10.0, (50.0, 0.0));
    let built = pd.build();
    assert_eq!(says(&built, DRUM), [CHANGED]);
    assert_near(built.shape.volume(), hexagon(10.0) * TAU * 50.0);
    pd.apply(looks_right(&built));
    assert_eq!(says(&pd.build(), DRUM), [""; 0]);
}

/// The old circle comes back beside the accepted outline, which keeps the pick.
#[test]
fn an_accepted_outline_wins_over_the_old_one_coming_back() {
    let construction = |construction| {
        let id = id(CIRCLE);
        SketchChange::SetConstruction { id, construction }
    };
    // The circle cuts a disc out of the first hexagon, crosses the second and lies around the third.
    for size in [130.0, 110.0, 60.0] {
        let mut pd = drum(R, 0.0);
        edit(&mut pd, construction(true));
        polygon(&mut pd, HEXAGON, 6, size, (0.0, 0.0));
        pd.apply(looks_right(&pd.build()));
        assert_eq!(says(&pd.build(), DRUM), [""; 0]);

        edit(&mut pd, construction(false));
        let both = pd.build();
        assert_near(both.shape.volume(), hexagon(size) * HIGH);
        // Nothing divides a hexagon within the circle, so there is nothing to check.
        let warned = if size > R * 0.9 { &[CHANGED][..] } else { &[] };
        assert_eq!(says(&both, DRUM), warned, "{size}");
        let saved = serde_json::to_string(&pd).expect("it serializes");
        let read: PersistentData = serde_json::from_str(&saved).expect("it reads");
        assert_near(read.build().shape.volume(), hexagon(size) * HIGH);

        // Once the hexagon is really gone, the circle takes its place with the warning.
        for side in 0..6 {
            delete(&mut pd, HEXAGON + 10 * side + 2);
        }
        let back = pd.build();
        assert_eq!(says(&back, DRUM), [CHANGED]);
        assert_near(back.shape.volume(), disc(R) * HIGH);

        edit(&mut pd, construction(true));
        assert_eq!(says(&pd.build(), DRUM), [GONE]);
    }
}

/// One person draws the sketch again and another one accepts it, then the first one takes both of
/// their edits back, the newer one first.
#[test]
fn an_undo_by_somebody_else_never_moves_the_accepted_outline_silently() {
    let mut reg = ModuleRegistry::new();
    reg.register_edits_objects::<ModelingModule>();
    reg.register_field_writes::<ModelingModule>();
    let within = |change| ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(change),
    };
    let start = drum(R, 0.0);
    let empty = sketch(&start);
    let mut hexagon_drawn = drum(R, 0.0);
    polygon(&mut hexagon_drawn, HEXAGON, 6, 60.0, (0.0, 0.0));
    let drawn = sketch(&hexagon_drawn);
    let points = drawn.points.iter().skip(empty.points.len()).cloned();
    let lines = drawn.entities.iter().skip(empty.entities.len()).cloned();
    let draw: Vec<_> = points
        .map(|(id, point)| within(SketchChange::AddPoint { id, point }))
        .chain(lines.map(|(id, entity)| within(SketchChange::AddEntity { id, entity })))
        .collect();
    let remove = vec![within(SketchChange::DeleteEntity { id: id(CIRCLE) })];

    for (edits, between) in [
        ([&remove, &draw], (&[GONE][..], 0.0)),
        ([&draw, &remove], (&[], hexagon(60.0) * HIGH)),
    ] {
        let mut project = Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let planned = view.create_document::<ModelingModule>(&mut cb, "/a".try_into().unwrap());
        let part = planned.primary;
        project.apply_changes(cb, &reg).unwrap();
        let write = |project: &mut Project, all: &[ModelingTransaction]| {
            let view = project.create_view(&reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
            for args in all {
                data.apply_persistent(args.clone(), &mut cb);
            }
            project.apply_changes_in(cb, part, &reg).unwrap();
        };
        let built = |project: &Project| {
            let view = project.create_view(&reg).unwrap();
            let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
            data.persistent.build()
        };
        let made = start.steps().iter().map(|step| {
            ModelingTransaction::Create(Create {
                id: step.id,
                before: None,
                name: step.name.clone(),
                operation: step.operation.clone(),
                part_number: None,
                joins_touching: true,
                folder: None,
            })
        });
        write(&mut project, &made.collect::<Vec<_>>());

        let mut drawing = project.fork_replica(UserId::new());
        for edit in edits {
            write(&mut drawing, edit);
        }
        let mut accepting = drawing.fork_replica(UserId::new());
        let accept = looks_right(&built(&accepting));
        write(&mut accepting, &[accept]);
        assert_eq!(says(&built(&accepting), DRUM), [""; 0]);
        drawing.receive(&accepting.missing_in(&drawing), &reg);
        assert_near(built(&drawing).shape.volume(), hexagon(60.0) * HIGH);

        drawing.undo_in(part);
        let one = built(&drawing);
        assert_eq!(says(&one, DRUM), between.0);
        assert!((one.shape.volume() - between.1).abs() < 1e-3);
        drawing.undo_in(part);
        let two = built(&drawing);
        assert_eq!(says(&two, DRUM), [CHANGED]);
        assert_near(two.shape.volume(), disc(R) * HIGH);

        accepting.receive(&drawing.missing_in(&accepting), &reg);
        accepting.undo_in(part);
        let none = built(&accepting);
        assert_eq!(says(&none, DRUM), [""; 0]);
        assert_near(none.shape.volume(), disc(R) * HIGH);
    }
}

/// Nothing saved tells a hole drawn after the pick from an outline drawn in its place, so only the
/// warning says that the step took it.
#[test]
fn a_hole_left_of_a_deleted_outline_is_taken_with_the_warning() {
    let mut pd = drum(R, 0.0);
    let hole = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), 10.0, 300);
    for (id, point) in hole.points {
        edit(&mut pd, SketchChange::AddPoint { id, point });
    }
    for (id, entity) in hole.entities {
        edit(&mut pd, SketchChange::AddEntity { id, entity });
    }
    delete(&mut pd, CIRCLE);
    let built = pd.build();
    assert_eq!(says(&built, DRUM), [CHANGED]);
    assert_near(built.shape.volume(), disc(10.0) * HIGH);
}

#[test]
fn a_circle_drawn_again_around_its_center_keeps_its_fillet_with_a_warning() {
    for (radius, found) in [(R, "position"), (60.0, "neighbors")] {
        let mut pd = drum(R, 0.0);
        let edge = rim(&pd.build(), HIGH, R);
        fillet(&mut pd, edge, 5.0);
        delete(&mut pd, CIRCLE);
        let again = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), radius, 300);
        for (id, point) in again.points {
            edit(&mut pd, SketchChange::AddPoint { id, point });
        }
        for (id, entity) in again.entities {
            edit(&mut pd, SketchChange::AddEntity { id, entity });
        }
        let built = pd.build();
        assert_eq!(says(&built, DRUM), [CHANGED]);
        let warning = format!("A pick was repaired from its {found}, check it.");
        assert_eq!(says(&built, FILLET), [warning]);
    }
}

/// Every way to redraw the sketch that doesn't say which region is meant, or none.
#[test]
fn an_unclear_outline_is_lost() {
    type Redraw = fn(&mut PersistentData);
    let cases: [(&str, Redraw); 5] = [
        ("nothing", |_| {}),
        ("a square in a hexagon", |pd| {
            polygon(pd, HEXAGON, 6, R, (0.0, 0.0));
            polygon(pd, 4000, 4, 40.0, (0.0, 0.0));
        }),
        ("two hexagons beside each other", |pd| {
            polygon(pd, HEXAGON, 6, 60.0, (0.0, 0.0));
            polygon(pd, 4000, 6, 60.0, (200.0, 0.0));
        }),
        ("a hexagon somewhere else", |pd| {
            polygon(pd, HEXAGON, 6, R, (150.0, 0.0));
        }),
        ("an open outline", |pd| {
            polygon(pd, HEXAGON, 6, R, (0.0, 0.0));
            delete(pd, HEXAGON + 2);
        }),
    ];
    for (what, redraw) in cases {
        let mut pd = drum(R, 0.0);
        delete(&mut pd, CIRCLE);
        redraw(&mut pd);
        assert_eq!(says(&pd.build(), DRUM), [GONE], "{what}");
    }
}

#[test]
fn a_pick_saved_before_stays_lost() {
    let mut pd = drum(R, 0.0);
    let mut json = serde_json::to_value(&pd).expect("it serializes");
    let flag = "/steps/1/operation/Extrude/regions/Regions/0";
    let held = json.pointer_mut(flag).expect("the pick is saved there");
    let removed = held.as_object_mut().and_then(|r| r.remove("whole_sketch"));
    assert_eq!(removed, Some(true.into()));
    let mut old: PersistentData = serde_json::from_value(json).expect("it reads");
    for (part, says_now) in [(&mut pd, CHANGED), (&mut old, GONE)] {
        delete(part, CIRCLE);
        polygon(part, HEXAGON, 6, R, (0.0, 0.0));
        assert_eq!(says(&part.build(), DRUM), [says_now]);
    }
}

/// The picked circle is deleted while an older outline around it stays, which was never picked.
#[test]
fn a_region_that_was_not_picked_never_takes_over() {
    let mut both = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), 40.0, CENTER);
    let outer = circle(SketchPlane::World(Plane::XY), (0.0, 0.0), R, 300);
    both.points.extend(outer.points);
    both.entities.extend(outer.entities);
    let profile = build_profile(id(SKETCH), &both);
    let holds = |sketch: &Sketch| build_profile(id(SKETCH), sketch).regions.len();
    assert_eq!(holds(&both), 2);
    let whole = |r: &modeling_module::profile::ProfileRegion| profile.pick(r, r.probe).whole_sketch;
    // The ring lies between all the curves there are, the disc in it does not.
    for region in &profile.regions {
        assert_eq!(whole(region), !region.holes.is_empty());
    }
    let inner = profile.regions.iter().position(|r| r.holes.is_empty());
    let mut pd = drawn(both, 0.0);
    let disc = &profile.regions[inner.expect("the disc is a region")];
    let picked = RegionSelection::Regions(vec![profile.pick(disc, disc.probe)]);
    common::drum::change_drum(
        &mut pd,
        modeling_module::operation::extrude::ExtrudeChange::SetRegions(picked),
    );
    assert_eq!(says(&pd.build(), DRUM), [""; 0]);
    delete(&mut pd, CIRCLE);
    assert_eq!(holds(&sketch(&pd)), 1);
    assert_eq!(says(&pd.build(), DRUM), [GONE]);
}

/// A construction curve bounds nothing, so an outline turned into one is gone as well.
#[test]
fn construction_lines_are_no_outline() {
    let mut pd = drum(R, 0.0);
    let id = id(CIRCLE);
    let construction = SketchChange::SetConstruction {
        id,
        construction: true,
    };
    edit(&mut pd, construction);
    assert_eq!(says(&pd.build(), DRUM), [GONE]);
    polygon(&mut pd, HEXAGON, 6, R, (0.0, 0.0));
    let built = pd.build();
    assert_eq!(says(&built, DRUM), [CHANGED]);
    assert_near(built.shape.volume(), hexagon(R) * HIGH);
}

/// Today's rules decide while a curve of the pick still bounds something or lies open.
#[test]
fn an_outline_that_is_partly_left_is_not_drawn_again() {
    let mut square = Sketch {
        plane: SketchPlane::World(Plane::XY),
        ..Sketch::default()
    };
    square.points.clear();
    let mut start = PersistentData::default();
    add(&mut start, SKETCH, ModelingOperation::Sketch(square));
    polygon(&mut start, HEXAGON, 6, R, (0.0, 0.0));
    let outline = sketch(&start);
    let mut pd = drawn(outline, 0.0);
    // Five of six sides are drawn again, the last one hangs open.
    for side in 0..5 {
        delete(&mut pd, HEXAGON + 10 * side + 2);
    }
    polygon(&mut pd, 4000, 4, 50.0, (0.0, 0.0));
    assert_eq!(says(&pd.build(), DRUM), [GONE]);
    delete(&mut pd, HEXAGON + 52);
    assert_eq!(says(&pd.build(), DRUM), [CHANGED]);
}
