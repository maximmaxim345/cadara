//! History accepts patterns and polygons of a sketch by what their writes say. It must take them
//! back after a reopen, and refuse writes no command makes.
use super::{common::Fixture, sketch_modify::drawn, *};
use modeling_module::{
    operation::{
        sketch::{Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, X_AXIS},
        sketch_pattern::{PatternKind, SketchPattern},
        sketch_polygon::{polygon_part, PolygonFit, PolygonPart, SketchPolygon},
        ModelingChange, ModelingOperation,
    },
    persistent_data::ModelingTransaction as Tx,
};
use project::{ChangeBuilder, DataId, DocumentId, LogPayload, ProjectSource};

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

const OTHER: Uuid = Uuid::from_u128(1);
const SKETCH: Uuid = Uuid::from_u128(2);

const LINE: Uuid = Uuid::from_u128(20);
const RAIL: Uuid = Uuid::from_u128(21);
const CIRCLE: Uuid = Uuid::from_u128(22);
const LINKED: Uuid = Uuid::from_u128(23);
const LONE: Uuid = Uuid::from_u128(18);
const PATTERN: Uuid = Uuid::from_u128(30);
const MIRROR: Uuid = Uuid::from_u128(31);
const OFFSET: Uuid = Uuid::from_u128(32);
/// A line that starts on the copy of an end of [`BASE`], which [`OFFSET`] copies.
const ON_OFFSET: Uuid = Uuid::from_u128(27);
const BASE: Uuid = Uuid::from_u128(26);
const POLYGON: Uuid = Uuid::from_u128(40);
/// Only in the other sketch.
const FOREIGN: Uuid = Uuid::from_u128(60);
const FOREIGN_POLYGON: Uuid = Uuid::from_u128(61);

/// A line, a rail, a circle in a row of three and a polygon. A mirrored line starts at the first
/// corner of the polygon, and another line at the copy of that corner. An offset line has another
/// one on its copy.
fn sketch() -> Sketch {
    let point = |x: i32, y: i32| json!({"action":"point","xy_mm":[x,y],"fixed":false});
    let line = |a: u128, b: u128| json!({"action":"line","start":id(a),"end":id(b)});
    let corner = polygon_part(POLYGON, PolygonPart::Corner(0));
    let copied = SketchPattern::new(vec![], PatternKind::Mirror { axis: RAIL });
    let far = copied.copy_id(MIRROR, corner, 1);
    let moved = copied.copy_id(OFFSET, id(19), 1);
    drawn(&[
        (10, point(0, 0)),
        (11, point(20, 0)),
        (12, point(60, -40)),
        (13, point(60, 40)),
        (14, point(0, 20)),
        (15, point(20, 60)),
        (16, point(90, 60)),
        (18, point(-40, 0)),
        (20, line(10, 11)),
        (21, line(12, 13)),
        (22, json!({"action":"circle","center":id(14),"radius_mm":2})),
        (
            40,
            json!({"action":"regular_polygon","x_mm":0,"y_mm":60,"radius_mm":6,"sides":5,
                "fit":"inscribed"}),
        ),
        (23, json!({"action":"line","start":corner,"end":id(15)})),
        (
            30,
            json!({"action":"pattern","curves":[CIRCLE],
                "layout":{"kind":"linear","line":LINE,"count":3,"spacing_mm":8}}),
        ),
        (
            31,
            json!({"action":"pattern","curves":[LINKED],"layout":{"kind":"mirror","line":RAIL}}),
        ),
        (24, json!({"action":"line","start":far,"end":id(16)})),
        (17, point(-90, -60)),
        (19, point(-60, -60)),
        (25, point(-50, -90)),
        (26, line(17, 19)),
        (
            32,
            json!({"action":"pattern","curves":[BASE],"layout":{"kind":"offset","distance_mm":5}}),
        ),
        (27, json!({"action":"line","start":moved,"end":id(25)})),
    ])
}

fn other() -> Sketch {
    drawn(&[
        (50, json!({"action":"point","xy_mm":[0,0],"fixed":false})),
        (51, json!({"action":"point","xy_mm":[9,0],"fixed":false})),
        (60, json!({"action":"line","start":id(50),"end":id(51)})),
        (
            61,
            json!({"action":"regular_polygon","x_mm":0,"y_mm":60,"radius_mm":6,"sides":7,
                "fit":"inscribed"}),
        ),
    ])
}

struct Drawn {
    f: Fixture,
    doc: DocumentId,
    data: DataId,
}

impl Drawn {
    fn new() -> Self {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<ModelingModule>();
        f.step(data, 1, ModelingOperation::Sketch(other()));
        f.step(data, 2, ModelingOperation::Sketch(sketch()));
        Self { f, doc, data }
    }

    fn window(&self) -> Window {
        Window::new(self.f.project().fork_replica(UserId::new()))
    }

    fn stored(&self, w: &Window) -> modeling_module::persistent_data::PersistentData {
        let view = w.view();
        let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        part.persistent.clone()
    }

    fn ops(&self, edits: &[Value]) -> Value {
        let op = |edit: &Value| {
            let mut edit = edit.clone();
            edit["sketch"] = json!(SKETCH);
            json!({"op":"sketch_edit","document":self.doc.uuid(),"edit":edit})
        };
        edits.iter().map(op).collect()
    }

    /// The writes an assistant makes for `edits`, which it can take back after a reopen.
    fn made(&self, edits: &[Value]) -> Vec<Tx> {
        let mut w = self.window();
        let before = self.stored(&w);
        let request = Uuid::new_v4();
        w.batch(self.doc.uuid(), &self.ops(edits), false, request)
            .unwrap_or_else(|e| panic!("{e:?} {edits:?}"));
        let LogPayload::Changes(writes) = w.project.log().last().unwrap().payload() else {
            panic!("a batch is one entry");
        };
        let writes = writes
            .iter()
            .map(|write| write.transaction::<ModelingModule>().unwrap().1.clone())
            .collect();
        let key = w.project.log().last().unwrap().key();
        w.reopen();
        assert!(revert::committed(&w.project, request), "{edits:?}");
        assert_ne!(self.stored(&w), before);
        w.undo_batch(key)
            .unwrap_or_else(|e| panic!("{e:?} {edits:?}"));
        assert_eq!(self.stored(&w), before, "{edits:?}");
        writes
    }

    /// Whether History takes `writes` for those of an assistant once they carry its mark. By a
    /// person it never does.
    fn accepts(&self, writes: &[Tx]) -> bool {
        let request = Uuid::new_v4();
        let project = self.f.project();
        let marked = revert::typed_author(project.uuid(), project.current_branch(), request);
        let [assistant, person] = [marked, UserId::new()].map(|user| {
            let mut w = Window::new(project.fork_replica(user));
            let mut cb = ChangeBuilder::from(&w.project);
            let view = self.f.view();
            let part = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
            for tx in writes {
                part.apply_persistent(tx.clone(), &mut cb);
            }
            w.project.apply_changes(cb, &modules::registry()).unwrap();
            let key = w.project.log().last().unwrap().key();
            w.reopen();
            let len = w.project.log_len();
            let committed = revert::committed(&w.project, request);
            let undone = w.undo_batch(key);
            if committed {
                assert!(undone.is_ok(), "{undone:?} {writes:?}");
            } else {
                assert_eq!(undone, Err(Error::Denied), "{writes:?}");
                assert_eq!(w.project.log_len(), len);
            }
            committed
        });
        assert!(!person, "{writes:?}");
        assistant
    }
}

const fn on(step_id: Uuid, change: SketchChange) -> Tx {
    Tx::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    }
}

fn change(tx: &Tx) -> &SketchChange {
    let Tx::Edit {
        change: ModelingChange::Sketch(change),
        ..
    } = tx
    else {
        panic!("{tx:?} edits a sketch");
    };
    change
}

fn unrelated() -> Tx {
    let point = SketchPoint {
        pos: Point2D::new(-70., 5.),
        fixed: false,
    };
    on(SKETCH, SketchChange::AddPoint { id: id(99), point })
}

/// `writes` alone, before, after and between other writes of a batch.
fn placed(writes: &[Tx]) -> [Vec<Tx>; 3] {
    let moved = on(
        SKETCH,
        SketchChange::MovePoint {
            id: LONE,
            pos: Point2D::new(-41., 1.),
        },
    );
    [
        writes.to_vec(),
        [&[unrelated()], writes].concat(),
        [&[unrelated()], writes, &[moved]].concat(),
    ]
}

fn layouts() -> [Value; 4] {
    [
        json!({"kind":"offset","distance_mm":-3}),
        json!({"kind":"mirror","line":RAIL}),
        json!({"kind":"linear","line":RAIL,"count":3,"spacing_mm":9,
            "second":{"line":X_AXIS,"count":2,"spacing_mm":50}}),
        json!({"kind":"circular","center":LONE,"count":4,"angle_deg":60,"per_copy":true}),
    ]
}

#[test]
fn patterns_and_polygons_an_assistant_changes_can_be_reverted_after_a_reopen() {
    let d = Drawn::new();
    let mut edits: Vec<Vec<Value>> = layouts()
        .into_iter()
        .map(|layout| vec![json!({"action":"pattern","curves":[LINE],"layout":layout})])
        .collect();
    let row = json!({"kind":"linear","line":RAIL,"count":2,"spacing_mm":-9});
    let copy = json!({"action":"transform","geometry":[POLYGON],"move_mm":[-60,0],"copy":true});
    edits.extend([
        // A side of a polygon as the line, whose own polygon stays out.
        vec![
            json!({"action":"pattern","curves":[LINE],"layout":{"kind":"mirror",
            "line":polygon_part(POLYGON, PolygonPart::Side(1))}}),
        ],
        vec![
            json!({"action":"pattern","curves":[polygon_part(POLYGON, PolygonPart::Circle)],
            "layout":row}),
        ],
        vec![json!({"action":"edit_pattern","pattern":PATTERN,"layout":row})],
        vec![
            json!({"action":"edit_pattern","pattern":PATTERN,"curves":[CIRCLE,LINE],
            "layout":row}),
        ],
        vec![json!({"action":"delete","geometry":[PATTERN]})],
        vec![json!({"action":"delete","geometry":[POLYGON]})],
        vec![copy.clone()],
        vec![
            json!({"action":"transform","geometry":[LONE,POLYGON,LINE],"move_mm":[-60,0],
            "copy":true}),
        ],
        vec![
            copy.clone(),
            json!({"action":"delete","geometry":[POLYGON]}),
        ],
    ]);
    for edits in &edits {
        let writes = d.made(edits);
        assert!(d.accepts(&writes), "{edits:?}");
    }
    // The line leaves the corner of the polygon, and the one on its copy goes over with it.
    let moved = d.made(&[json!({"action":"transform","geometry":[LINKED],"move_mm":[2,3]})]);
    assert!(
        moved.iter().any(|tx| matches!(change(tx),
            SketchChange::SetPattern { id, pattern } if *id == MIRROR && pattern.sources.len() == 2)),
        "the pattern takes a line to the new point along for a moment: {moved:?}"
    );
    assert!(d.accepts(&moved));
}

#[test]
fn a_mark_cannot_make_a_pattern_no_command_makes() {
    let d = Drawn::new();
    let made = |layout: &Value| {
        let writes = d.made(&[json!({"action":"pattern","curves":[LINE],"layout":layout})]);
        let [write] = writes.as_slice() else {
            panic!("a pattern is one write: {writes:?}");
        };
        let SketchChange::SetPattern { id, pattern } = change(write) else {
            panic!("{write:?}");
        };
        (*id, pattern.clone())
    };
    let set = |id, pattern: &SketchPattern| SketchChange::SetPattern {
        id,
        pattern: pattern.clone(),
    };
    let [offset, mirror, linear, circular] = layouts().map(|layout| made(&layout));
    for (id, pattern) in [&offset, &mirror, &linear, &circular] {
        for writes in placed(&[on(SKETCH, set(*id, pattern))]) {
            assert!(d.accepts(&writes), "{writes:?}");
        }
    }
    let with = |(id, pattern): &(Uuid, SketchPattern), alter: &dyn Fn(&mut SketchPattern)| {
        let mut altered = pattern.clone();
        alter(&mut altered);
        assert_ne!(&altered, pattern);
        on(SKETCH, set(*id, &altered))
    };
    let own = |(id, pattern): &(Uuid, SketchPattern)| pattern.copy_id(*id, LINE, 1);
    let stored = |id| sketch().pattern(id).unwrap().clone();
    let copied = |id, source| stored(id).copy_id(id, source, 1);
    let mut forged = vec![
        // Another sketch, and IDs that are taken there.
        on(OTHER, set(offset.0, &offset.1)),
        on(id(77), set(offset.0, &offset.1)),
        on(SKETCH, set(LINE, &offset.1)),
        on(SKETCH, set(POLYGON, &offset.1)),
        on(
            SKETCH,
            set(polygon_part(POLYGON, PolygonPart::Side(0)), &offset.1),
        ),
        on(SKETCH, set(Uuid::nil(), &offset.1)),
        // The kind of a stored pattern stays, and so do the IDs of its copies.
        on(SKETCH, set(PATTERN, &offset.1)),
        with(&(PATTERN, linear.1.clone()), &|p| p.mixed_ids = false),
        with(&offset, &|p| p.mixed_ids = false),
        // Its own line or copy, twice the same, no curve of this sketch, or none.
        with(&mirror, &|p| p.sources.push(RAIL)),
        with(&linear, &|p| p.sources.push(RAIL)),
        with(&mirror, &|p| p.kind = PatternKind::Mirror { axis: LINE }),
        with(&mirror, &|p| {
            p.kind = PatternKind::Mirror { axis: own(&mirror) };
        }),
        with(&offset, &|p| p.sources.push(LINE)),
        with(&offset, &|p| p.sources.push(FOREIGN)),
        with(&offset, &|p| p.sources.push(id(88))),
        with(&offset, &|p| p.sources.push(LONE)),
        with(&offset, &|p| {
            p.sources.push(copied(PATTERN, CIRCLE));
        }),
        with(&offset, &|p| p.sources.clear()),
        // A copied line, and a curve that starts on a copy of the offset it joins.
        with(&mirror, &|p| {
            p.kind = PatternKind::Mirror {
                axis: copied(MIRROR, LINKED),
            }
        }),
        with(&(OFFSET, stored(OFFSET)), &|p| p.sources.push(ON_OFFSET)),
        with(&mirror, &|p| p.kind = PatternKind::Mirror { axis: FOREIGN }),
        with(&mirror, &|p| p.kind = PatternKind::Mirror { axis: CIRCLE }),
    ];
    // The copy of a circle is no point, and one of a point or a point of a source moves along.
    let copies = [copied(PATTERN, CIRCLE), copied(PATTERN, id(14))];
    for center in [[id(50), LINE], [id(88), id(10)], copies].concat() {
        forged.push(with(&circular, &|p| {
            if let PatternKind::Circular { center: at, .. } = &mut p.kind {
                *at = center;
            }
        }));
    }
    for (count, spacing) in [(1, 9.), (501, 9.), (3, 2_000_000.)] {
        forged.push(with(&linear, &|p| {
            if let PatternKind::Linear { first, second } = &mut p.kind {
                (first.count, first.spacing, *second) = (count, spacing, None);
            }
        }));
    }
    for distance in [0., 2_000_000.] {
        forged.push(with(&offset, &|p| {
            p.kind = PatternKind::Offset {
                distance,
                right: vec![],
            };
        }));
    }
    forged.push(with(&offset, &|p| {
        p.kind = PatternKind::Offset {
            distance: 3.,
            right: vec![RAIL],
        };
    }));
    // Nine curves in 500 places are more than a sketch may have.
    forged.push(with(&linear, &|p| {
        p.sources = sketch().polygon_curves(POLYGON);
        p.sources.extend([LINE, CIRCLE, LINKED]);
        if let PatternKind::Linear { first, second } = &mut p.kind {
            (first.count, *second) = (500, None);
        }
    }));
    for tx in forged {
        for writes in placed(&[tx]) {
            assert!(!d.accepts(&writes), "{writes:?}");
        }
    }
}

#[test]
fn a_mark_cannot_copy_or_delete_a_polygon_no_command_does() {
    let d = Drawn::new();
    let copy = json!({"action":"transform","geometry":[POLYGON],"move_mm":[-60,0],"copy":true});
    let copied = d.made(&[copy]);
    for writes in placed(&copied) {
        assert!(d.accepts(&writes), "{writes:?}");
    }
    let at = copied
        .iter()
        .position(|tx| matches!(change(tx), SketchChange::SetPolygon { .. }))
        .unwrap();
    let SketchChange::SetPolygon { id: new, polygon } = *change(&copied[at]) else {
        unreachable!()
    };
    let first = polygon_part(new, PolygonPart::Corner(0));
    let shape =
        |id: Uuid, polygon: SketchPolygon| on(SKETCH, SketchChange::SetPolygon { id, polygon });
    for forged in [
        // Other sides or fit, those of a polygon in the other sketch among them.
        shape(
            new,
            SketchPolygon {
                sides: 6,
                ..polygon
            },
        ),
        shape(
            new,
            SketchPolygon {
                sides: 7,
                ..polygon
            },
        ),
        shape(
            new,
            SketchPolygon {
                fit: PolygonFit::Circumscribed,
                ..polygon
            },
        ),
        // A center that is not here, a taken ID and one without its first corner.
        shape(
            new,
            SketchPolygon {
                center: id(50),
                ..polygon
            },
        ),
        shape(
            new,
            SketchPolygon {
                center: id(88),
                ..polygon
            },
        ),
        shape(POLYGON, polygon),
        shape(LINE, polygon),
        shape(PATTERN, polygon),
        shape(id(89), polygon),
        on(OTHER, SketchChange::SetPolygon { id: new, polygon }),
    ] {
        let mut writes = copied.clone();
        writes[at] = forged;
        for writes in placed(&writes) {
            assert!(!d.accepts(&writes), "{writes:?}");
        }
    }
    let mut without = copied.clone();
    without.retain(|tx| !matches!(change(tx), SketchChange::AddPoint { id, .. } if *id == first));
    assert!(!d.accepts(&without));
    // A polygon the same batch made does not vouch for a copy of it.
    let hexagon = json!({"action":"regular_polygon","x_mm":-90,"y_mm":0,"radius_mm":6,"sides":6,
        "fit":"inscribed"});
    let mut both = d.made(&[hexagon]);
    let mut sixth = copied;
    sixth[at] = shape(
        new,
        SketchPolygon {
            sides: 6,
            ..polygon
        },
    );
    both.extend(sixth);
    assert!(!d.accepts(&both));

    let delete = |step, id| on(step, SketchChange::DeletePolygon { id });
    for writes in placed(&[delete(SKETCH, POLYGON)]) {
        assert!(d.accepts(&writes), "{writes:?}");
    }
    for (step, id) in [
        (OTHER, POLYGON),
        (SKETCH, FOREIGN_POLYGON),
        (SKETCH, LINE),
        (SKETCH, id(88)),
        (id(88), POLYGON),
    ] {
        for writes in placed(&[delete(step, id)]) {
            assert!(!d.accepts(&writes), "{writes:?}");
        }
    }
    // Once is enough.
    let twice = [delete(SKETCH, POLYGON), delete(SKETCH, POLYGON)];
    assert!(!d.accepts(&twice));
}

#[test]
fn an_assistant_hears_why_a_polygon_stays() {
    let d = Drawn::new();
    let mut w = d.window();
    let hexagon = json!({"action":"regular_polygon","x_mm":-90,"y_mm":0,"radius_mm":6,"sides":6,
        "fit":"inscribed"});
    let mut ops = d.ops(&[
        hexagon,
        json!({"action":"transform","geometry":[{"ref":"new"}],"move_mm":[0,30],"copy":true}),
    ]);
    ops[0]["as"] = json!("new");
    let ran = w.batch(d.doc.uuid(), &ops, true, Uuid::new_v4());
    assert!(
        matches!(&ran, Err(Error::Operation { index: 1, source })
            if matches!(&**source, Error::Design(reason) if reason.contains("in a batch after"))),
        "{ran:?}"
    );
}

#[test]
fn what_a_user_gave_a_pattern_stays_when_an_assistant_edits_the_rest() {
    let mut d = Drawn::new();
    // A mirror about a copied line, which the tool takes from nobody now.
    let axis = {
        let mirror = sketch().pattern(MIRROR).unwrap().clone();
        mirror.copy_id(MIRROR, LINKED, 1)
    };
    let old = SketchPattern::new(vec![LINE], PatternKind::Mirror { axis });
    let set = |pattern: &SketchPattern| {
        let pattern = pattern.clone();
        on(
            SKETCH,
            SketchChange::SetPattern {
                id: id(33),
                pattern,
            },
        )
    };
    assert!(!d.accepts(&[set(&old)]));
    d.f.part_change(d.data, set(&old));
    let edits = [json!({"action":"edit_pattern","pattern":id(33),"curves":[LINE,BASE]})];
    let writes = d.made(&edits);
    assert!(d.accepts(&writes));
    // Another copy in its place is a new choice.
    let mut other = old;
    let far = sketch().pattern(OFFSET).unwrap().copy_id(OFFSET, BASE, 1);
    other.kind = PatternKind::Mirror { axis: far };
    assert!(!d.accepts(&[set(&other)]));
}

#[test]
fn a_batch_with_more_than_history_can_check_says_so() {
    // A copy takes a check for each polygon it makes and for the last two of their points, so 16
    // of them take the 256 there are. They go into several sketches, as every new polygon places
    // all the others of its sketch again.
    const SKETCHES: u128 = 8;
    const POLYGONS: u128 = 14;
    let polygon = |sketch: u128, n: u128| id(1000 + 100 * sketch + n);
    let mut d = Drawn::new();
    for sketch in 0..SKETCHES {
        let mut row = Sketch::default();
        for (n, at) in (0..POLYGONS).zip((0_u8..).map(|n| 20. * f64::from(n))) {
            let polygon = polygon(sketch, n);
            let center = polygon_part(polygon, PolygonPart::Center);
            let corner = polygon_part(polygon, PolygonPart::Corner(0));
            for (id, x) in [(center, at), (corner, at + 5.)] {
                let pos = Point2D::new(x, 0.);
                row.points.push((id, SketchPoint { pos, fixed: false }));
            }
            let shape = SketchPolygon {
                center,
                sides: 3,
                fit: PolygonFit::Inscribed,
            };
            row.polygons.push((polygon, shape));
        }
        d.f.step(d.data, 3 + sketch, ModelingOperation::Sketch(row));
    }
    let copies = |times: u128| -> Value {
        let copy = |n| {
            let (sketch, again) = (n % SKETCHES, 1 + n / SKETCHES);
            let polygons: Vec<Uuid> = (0..POLYGONS).map(|n| polygon(sketch, n)).collect();
            json!({"op":"sketch_edit","document":d.doc.uuid(),"edit":{"action":"transform",
                "sketch":id(3 + sketch),"geometry":polygons,"move_mm":[0, 150 * again],"copy":true}})
        };
        (0..times).map(copy).collect()
    };
    let mut w = d.window();
    let len = w.project.log_len();
    let mut run = |times| w.batch(d.doc.uuid(), &copies(times), true, Uuid::new_v4());
    run(16).unwrap();
    let refused = run(17);
    assert!(
        matches!(&refused, Err(Error::Design(reason)) if reason.contains("smaller batches")),
        "{refused:?}"
    );
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn a_large_pattern_counts_its_copies_once() {
    let mut d = Drawn::new();
    let mut row = Sketch::default();
    let circles: Vec<Uuid> = (0..5).map(|n| id(1100 + n)).collect();
    for (n, circle) in (0_u8..).zip(&circles) {
        let center = id(1000 + u128::from(n));
        let pos = Point2D::new(0., 5. * f64::from(n));
        row.points.push((center, SketchPoint { pos, fixed: true }));
        let entity = SketchEntity::Circle { center, radius: 1. };
        row.entities.push((*circle, entity));
        row.construction.push(*circle);
    }
    d.f.step(d.data, 3, ModelingOperation::Sketch(row));
    let layout = |count| json!({"kind":"linear","line":X_AXIS,"count":count,"spacing_mm":5});
    let run = |w: &mut Window, mut edit: Value| {
        edit["sketch"] = json!(id(3));
        let ops = json!([{"op":"sketch_edit","document":d.doc.uuid(),"edit":edit}]);
        w.batch(d.doc.uuid(), &ops, false, Uuid::new_v4()).unwrap();
    };
    let mut w = d.window();
    run(
        &mut w,
        json!({"action":"pattern","curves":circles,"layout":layout(480)}),
    );
    let part = d.stored(&w);
    let ModelingOperation::Sketch(sketch) = &part.steps().last().unwrap().operation else {
        panic!("the last step is the sketch");
    };
    let pattern = sketch.patterns[0].0;
    // The copies before and after the edit are more than a sketch may have together.
    run(
        &mut w,
        json!({"action":"edit_pattern","pattern":pattern,"layout":layout(500)}),
    );
}
