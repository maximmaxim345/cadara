#![cfg(not(target_arch = "wasm32"))]
//! The modify commands of a sketch: what they write, what stays editable and what the solver says
//! of the result.

#[path = "common/budget.rs"]
mod budget;

use budget::check_budget;
use design_tools::{commands::sketch_edit::Edit, part_edit, sketch_edit, PlanError};
use modeling_module::{
    expression::{Expression, Units},
    inputs::NoProject,
    number::Input,
    operation::{
        sketch::{
            Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint, ORIGIN,
            X_AXIS, Y_AXIS,
        },
        sketch_pattern::{copy_id, PatternValue},
        sketch_text::{SketchFont, SketchText, TextAlign, TextChange, TextPlace},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{BuiltModel, ModelingTransaction, PersistentData},
    topo::name::{SubshapeKind, TopoRef},
};
use module::DataSection;
use occara::shape::Shape;
use project::AttachmentId;
use serde_json::{json, Value};
use uuid::Uuid;

const SKETCH: Uuid = Uuid::from_u128(1);
/// The freedom of a rectangle with its anchor placed and both sizes dimensioned.
const PLACED: i64 = 0;

/// A part with one sketch on XY, edited through the commands.
struct Fixture {
    part: PersistentData,
    next: u128,
}

impl Fixture {
    fn new() -> Self {
        let mut fixture = Self {
            part: PersistentData::default(),
            next: 1,
        };
        fixture.edit(json!({"action":"create","name":"Profile","plane":"xy"}));
        fixture
    }

    fn try_edit(
        &self,
        args: &Value,
        seed: Uuid,
    ) -> Result<(PersistentData, Uuid, Value), PlanError> {
        let mut args = args.clone();
        if args["action"] != "create" {
            args["sketch"] = json!(SKETCH);
        }
        let edit: Edit =
            serde_json::from_value(args.clone()).unwrap_or_else(|e| panic!("{e} {args}"));
        assert!(edit.valid(), "{args}");
        let model = self.part.build();
        let planned = sketch_edit::plan(&self.part, &model, &edit, seed);
        // The host plans again from the same seed and refuses any difference.
        let (writes, id, report) = planned?;
        let again = sketch_edit::plan(&self.part, &model, &edit, seed)?;
        assert_eq!(
            (&writes, id, &report),
            (&again.0, again.1, &again.2),
            "{args}"
        );
        let mut part = self.part.clone();
        for tx in writes {
            part.apply(tx);
        }
        Ok((part, id, report))
    }

    /// Makes an edit that must work and gives its output id and report.
    fn edit(&mut self, args: Value) -> (Uuid, Value) {
        let seed = Uuid::from_u128(self.next);
        self.next += 1;
        let (part, id, report) = self
            .try_edit(&args, seed)
            .unwrap_or_else(|e| panic!("{e:?} {args}"));
        self.part = part;
        let model = self.part.build();
        assert!(model.errors.is_empty(), "{args}: {:?}", model.errors);
        (id, report)
    }

    /// The reason an edit is refused for.
    fn refused(&self, args: Value) -> String {
        match self.try_edit(&args, Uuid::from_u128(9999)) {
            Ok(_) => panic!("{args} was taken"),
            Err(PlanError::Design(reason)) => reason,
            Err(error) => format!("{error:?}"),
        }
    }

    fn sketch(&self) -> Sketch {
        self.part.build().sketches[0].1.clone()
    }

    fn stored(&self) -> &Sketch {
        let ModelingOperation::Sketch(sketch) = &self.part.steps()[0].operation else {
            panic!("the first step is the sketch");
        };
        sketch
    }

    fn at(&self, id: Uuid) -> Point2D {
        self.sketch().point_position(id).unwrap()
    }

    fn point(&mut self, x: f64, y: f64) -> Uuid {
        self.edit(json!({"action":"point","xy_mm":[x,y],"fixed":false}))
            .0
    }

    fn line(&mut self, a: Uuid, b: Uuid) -> Uuid {
        self.edit(json!({"action":"line","start":a,"end":b})).0
    }

    /// A rectangle from the origin with its corners and lines, counterclockwise from the lower left.
    fn rectangle(&mut self, width: f64, height: f64) -> ([Uuid; 4], [Uuid; 4]) {
        let (_, report) = self.edit(json!({
            "action":"rectangle","anchor":"corner","xy_mm":[0.,0.],
            "width_mm":width,"height_mm":height}));
        let ids = |key: &str| serde_json::from_value(report[key].clone()).unwrap();
        (ids("corners"), ids("lines"))
    }
}

fn dof(report: &Value) -> i64 {
    assert_eq!(report["solver"]["status"], "converged", "{report}");
    report["solver"]["dof"].as_i64().unwrap()
}

fn near(a: Point2D, b: [f64; 2]) {
    assert!(
        a.distance(Point2D::new(b[0], b[1])) < 1e-6,
        "{a:?} != {b:?}"
    );
}

fn fixes(sketch: &Sketch) -> usize {
    let constraints = sketch.constraints.iter();
    constraints
        .filter(|(_, c)| matches!(c, SketchConstraint::Fix { .. }))
        .count()
        + sketch.points.iter().filter(|(_, p)| p.fixed).count()
}

#[test]
fn an_offset_follows_its_curves_and_its_distance_can_change() {
    let mut f = Fixture::new();
    let (_, lines) = f.rectangle(40., 20.);
    let before = f.stored().clone();
    let (id, report) = f.edit(json!({"action":"pattern","curves":lines,
        "layout":{"kind":"offset","distance_mm":5}}));
    // The copy adds no freedom and holds nothing fixed.
    assert_eq!(report["sources"].as_array().unwrap().len(), 4);
    assert_eq!(report["copies"], 1);
    assert_eq!(report["removed"], json!({}));
    assert_eq!(dof(&report), PLACED);
    assert_eq!(fixes(f.stored()), fixes(&before));
    let span = |f: &Fixture| {
        let sketch = f.sketch();
        let copies: Vec<_> = sketch
            .points
            .iter()
            .filter(|(id, _)| sketch.pattern_copy(*id).is_some())
            .map(|(_, p)| p.pos)
            .collect();
        assert_eq!(copies.len(), 4);
        let xs = copies.iter().map(|p| p.x);
        xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min)
    };
    assert!((span(&f) - 50.).abs() < 1e-6, "outside by 5 on both sides");
    let (same, _) = f.edit(json!({"action":"edit_pattern","pattern":id,
        "layout":{"kind":"offset","distance_mm":-3}}));
    assert_eq!(same, id);
    assert!((span(&f) - 34.).abs() < 1e-6);
    assert!(f
        .refused(json!({"action":"edit_pattern","pattern":id,
            "layout":{"kind":"offset","distance_mm":-15}}))
        .contains("too large"));
    assert!(f
        .refused(json!({"action":"edit_pattern","pattern":id,
            "layout":{"kind":"mirror","line":X_AXIS}}))
        .contains("keeps its kind"));
}

#[test]
fn a_mirror_takes_new_curves_and_stays_a_mirror() {
    let mut f = Fixture::new();
    let (a, b, c) = (f.point(5., 5.), f.point(15., 5.), f.point(15., 12.));
    let (first, second) = (f.line(a, b), f.line(b, c));
    let (id, report) = f.edit(json!({"action":"pattern","curves":[first],
        "layout":{"kind":"mirror","line":X_AXIS}}));
    assert_eq!(dof(&report), 6, "only the three drawn points are free");
    let pattern = f.sketch().pattern(id).unwrap().clone();
    near(f.at(pattern.copy_id(id, a, 1)), [5., -5.]);
    let (_, report) = f.edit(json!({"action":"edit_pattern","pattern":id,"curves":[first,second]}));
    assert_eq!(report["sources"], json!([first, second]));
    assert_eq!(dof(&report), 6);
    f.edit(json!({"action":"move_point","point":c,"xy_mm":[20.,9.]}));
    near(f.at(pattern.copy_id(id, c, 1)), [20., -9.]);
    // A copy is no source and no mirror line.
    let copy = pattern.copy_id(id, first, 1);
    for args in [
        json!({"action":"pattern","curves":[copy],"layout":{"kind":"offset","distance_mm":1}}),
        json!({"action":"pattern","curves":[second],"layout":{"kind":"mirror","line":second}}),
        json!({"action":"pattern","curves":[a],"layout":{"kind":"mirror","line":X_AXIS}}),
        json!({"action":"pattern","curves":[Uuid::from_u128(77)],"layout":{"kind":"mirror","line":X_AXIS}}),
    ] {
        f.refused(args);
    }
}

#[test]
fn linear_and_circular_patterns_place_and_change_their_copies() {
    let mut f = Fixture::new();
    let center = f.point(10., 0.);
    let (circle, _) = f.edit(json!({"action":"circle","center":center,"radius_mm":2}));
    let (row, report) = f.edit(json!({"action":"pattern","curves":[circle],"layout":{
        "kind":"linear","line":X_AXIS,"count":3,"spacing_mm":8}}));
    assert_eq!(report["copies"], 2);
    assert_eq!(
        dof(&report),
        3,
        "the copies share the freedom of the circle"
    );
    let pattern = f.sketch().pattern(row).unwrap().clone();
    near(f.at(pattern.copy_id(row, center, 2)), [26., 0.]);
    f.edit(json!({"action":"edit_pattern","pattern":row,"layout":{
        "kind":"linear","line":X_AXIS,"count":2,"spacing_mm":-5}}));
    near(f.at(pattern.copy_id(row, center, 1)), [5., 0.]);
    let (removed, report) = f.edit(json!({"action":"delete","geometry":[row]}));
    assert_eq!(removed, row);
    assert_eq!(report["removed"]["patterns"]["ids"], json!([row]));
    assert!(f.stored().entity(circle).is_some());

    let (ring, report) = f.edit(json!({"action":"pattern","curves":[circle],"layout":{
        "kind":"circular","center":ORIGIN,"count":4,"angle_deg":360}}));
    assert_eq!(report["copies"], 3);
    assert_eq!(dof(&report), 3);
    let pattern = f.sketch().pattern(ring).unwrap().clone();
    near(f.at(pattern.copy_id(ring, center, 1)), [0., 10.]);
    f.edit(json!({"action":"edit_pattern","pattern":ring,"layout":{
        "kind":"circular","center":ORIGIN,"count":3,"angle_deg":-90,"per_copy":true}}));
    near(f.at(pattern.copy_id(ring, center, 1)), [0., -10.]);
}

#[test]
fn a_fillet_can_change_its_radius_take_corners_and_let_go() {
    let mut f = Fixture::new();
    let (corners, _) = f.rectangle(40., 20.);
    let (id, report) = f.edit(json!({"action":"corner","corners":[corners[0]],
        "shape":{"kind":"fillet","radius_mm":3}}));
    assert_eq!(dof(&report), PLACED, "the radius is a dimension");
    let radius = report["sizes"]["radius_constraints"][0].clone();
    let arc: Uuid = serde_json::from_value(report["corners"][0]["curve"].clone()).unwrap();
    assert!(matches!(
        f.stored().entity(arc),
        Some(SketchEntity::Arc { .. })
    ));
    // The dimension of the fillet is no constraint to remove on its own.
    f.refused(json!({"action":"remove_constraint","constraint":radius}));
    let (_, report) = f.edit(json!({"action":"edit_corner","fillet":id,
        "corners":[corners[0],corners[2]],"shape":{"kind":"fillet","radius_mm":4}}));
    assert_eq!(report["corners"].as_array().unwrap().len(), 2);
    assert_eq!(dof(&report), PLACED);
    assert!(!f
        .refused(
            json!({"action":"edit_corner","fillet":id,"shape":{"kind":"fillet","radius_mm":30}})
        )
        .is_empty());
    assert!(f
        .refused(
            json!({"action":"edit_corner","fillet":id,"shape":{"kind":"chamfer","distance_mm":2}})
        )
        .contains("stays a fillet"));
    let entities = f.stored().entities.len();
    let (released, report) = f.edit(json!({"action":"release_corner","fillet":id}));
    assert_eq!(released, id);
    assert_eq!(dof(&report), PLACED, "the arcs keep their constraints");
    assert!(f.stored().fillets.is_empty());
    assert_eq!(f.stored().entities.len(), entities);
}

#[test]
fn a_chamfer_keeps_its_two_sizes_and_deleting_it_puts_the_corner_back() {
    let mut f = Fixture::new();
    let (corners, lines) = f.rectangle(40., 20.);
    let before = f.stored().clone();
    let (id, report) = f.edit(json!({"action":"corner","corners":[corners[1]],
        "shape":{"kind":"chamfer_distances","first_mm":2,"second_mm":5}}));
    assert_eq!(dof(&report), PLACED);
    assert!(report["sizes"]["second_distance_constraints"][0].is_string());
    let (_, report) = f.edit(json!({"action":"edit_corner","fillet":id,
        "shape":{"kind":"chamfer_angle","distance_mm":3,"angle_deg":30}}));
    assert_eq!(dof(&report), PLACED);
    assert!(report["sizes"]["angle_constraints"][0].is_string());
    let (_, report) = f.edit(json!({"action":"delete","geometry":[id]}));
    assert_eq!(dof(&report), PLACED);
    assert_eq!(f.stored().entities.len(), before.entities.len());
    assert!(lines.iter().all(|line| f.stored().entity(*line).is_some()));
    assert!(f
        .refused(json!({"action":"delete","geometry":[id]}))
        .contains("Stale"));
}

#[test]
fn deleting_tells_what_goes_along() {
    let mut f = Fixture::new();
    let (corners, lines) = f.rectangle(40., 20.);
    let (_, report) = f.edit(json!({"action":"delete","geometry":[lines[1]]}));
    // The ends stay in use by the lines beside it, its height dimension stays with them.
    let removed = &report["removed"];
    assert_eq!(removed["curves"]["ids"], json!([lines[1]]));
    assert!(removed["points"].is_null(), "{removed}");
    assert!(dof(&report) > PLACED, "{report}");
    let (_, report) = f.edit(json!({"action":"delete","geometry":[corners[0]]}));
    assert_eq!(report["removed"]["curves"]["count"], 2);
    assert!(f.stored().point_position(corners[0]).is_none());
    for args in [
        json!({"action":"delete","geometry":[ORIGIN]}),
        json!({"action":"delete","geometry":[Uuid::from_u128(77)]}),
    ] {
        f.refused(args);
    }
}

#[test]
fn a_polygon_is_named_whole() {
    let mut f = Fixture::new();
    let (id, report) = f.edit(
        json!({"action":"regular_polygon","x_mm":0,"y_mm":0,"radius_mm":10,
        "sides":6,"fit":"inscribed"}),
    );
    let circle = report["circle"].clone();
    assert!(circle.is_string(), "{report}");
    assert!(f
        .refused(json!({"action":"delete","geometry":[circle]}))
        .contains("polygon itself"));
    let (copy, report) =
        f.edit(json!({"action":"transform","geometry":[id],"move_mm":[30.,0.],"copy":true}));
    assert_eq!(copy, copy_id(Uuid::from_u128(f.next - 1), id, 1));
    assert!(f.stored().polygon(copy).is_some(), "{report}");
    let (_, report) = f.edit(json!({"action":"delete","geometry":[id]}));
    assert_eq!(report["removed"]["polygons"]["ids"], json!([id]));
    assert!(f.stored().polygon(copy).is_some());
}

#[test]
fn a_circle_takes_a_radius_no_dimension_holds() {
    let mut f = Fixture::new();
    let center = f.point(3., 4.);
    let (circle, _) = f.edit(json!({"action":"circle","center":center,"radius_mm":2}));
    let (_, report) = f.edit(json!({"action":"resize","entity":circle,"radius_mm":7}));
    assert_eq!(dof(&report), 3, "the radius stays free");
    // Its copies follow, and take no radius of their own.
    let layout = json!({"kind":"offset","distance_mm":1});
    let (offset, _) = f.edit(json!({"action":"pattern","curves":[circle],"layout":layout}));
    f.edit(json!({"action":"resize","entity":circle,"radius_mm":9}));
    let radii: Vec<f64> = f
        .sketch()
        .entities
        .iter()
        .filter_map(|(_, e)| match e {
            SketchEntity::Circle { radius, .. } => Some(*radius),
            _ => None,
        })
        .collect();
    assert!(
        (radii[0] - 9.).abs() < 1e-9 && (radii[1] - 10.).abs() < 1e-9,
        "{radii:?}"
    );
    f.edit(json!({"action":"delete","geometry":[offset]}));
    f.edit(
        json!({"action":"constrain","relation":{"kind":"radius","entity":circle,"radius_mm":7}}),
    );
    assert!(f
        .refused(json!({"action":"resize","entity":circle,"radius_mm":8}))
        .contains("hold this radius"));
}

#[test]
fn a_circle_or_ellipse_under_a_fix_keeps_its_radius() {
    let mut f = Fixture::new();
    let (center, major) = (f.point(3., 4.), f.point(9., 4.));
    let (circle, _) = f.edit(json!({"action":"circle","center":center,"radius_mm":2}));
    let (oval, _) = f.edit(json!({"action":"ellipse","center":center,"major":major,"minor_mm":2}));
    for curve in [circle, oval] {
        let (fix, _) =
            f.edit(json!({"action":"constrain","relation":{"kind":"fix","geometry":curve}}));
        let resize = json!({"action":"resize","entity":curve,"radius_mm":3});
        assert!(f.refused(resize.clone()).contains("Fix holds"));
        f.edit(json!({"action":"remove_constraint","constraint":fix}));
        f.edit(resize);
    }
    // The other circle of an Equal is as fixed as the one the Fix names.
    let other = f.point(40., 4.);
    let (equal, _) = f.edit(json!({"action":"circle","center":other,"radius_mm":3}));
    f.edit(json!({"action":"constrain","relation":{"kind":"fix","geometry":circle}}));
    f.edit(json!({"action":"constrain","relation":{"kind":"equal_radius","a":circle,"b":equal}}));
    assert!(f
        .refused(json!({"action":"resize","entity":equal,"radius_mm":8}))
        .contains("hold this radius"));
}

#[test]
fn a_pattern_about_a_side_of_its_own_polygon_copies_the_others() {
    let mut f = Fixture::new();
    let (_, report) = f.edit(
        json!({"action":"regular_polygon","x_mm":0,"y_mm":30,"radius_mm":10,
        "sides":6,"fit":"inscribed"}),
    );
    let side = |n: usize| -> Uuid { serde_json::from_value(report["lines"][n].clone()).unwrap() };
    let circle: Uuid = serde_json::from_value(report["circle"].clone()).unwrap();
    let mirror = |line: Uuid| json!({"kind":"mirror","line":line});
    let rows = json!({"kind":"linear","line":side(1),"count":2,"spacing_mm":40,
        "second":{"line":side(3),"count":2,"spacing_mm":40}});
    let check = |f: &Fixture, id: Uuid, axes: &[Uuid]| {
        let sources = &f.stored().pattern(id).unwrap().sources;
        for (n, line) in (0..6).map(|n| (n, side(n))) {
            assert_eq!(sources.contains(&line), !axes.contains(&line), "side {n}");
        }
        assert!(sources.contains(&circle));
        assert_eq!(sources.len(), 7 - axes.len(), "each once");
    };
    let (id, _) = f.edit(json!({"action":"pattern","curves":[side(3)],"layout":mirror(side(1))}));
    check(&f, id, &[side(1)]);
    // The same input again changes nothing.
    let again =
        json!({"action":"edit_pattern","pattern":id,"curves":[side(3)],"layout":mirror(side(1))});
    assert!(f.refused(again).contains("Nothing changed, the pattern"));
    for (line, axes) in [
        (side(4), vec![side(4)]),
        (X_AXIS, vec![]),
        (side(0), vec![side(0)]),
    ] {
        f.edit(json!({"action":"edit_pattern","pattern":id,"layout":mirror(line)}));
        check(&f, id, &axes);
    }
    let (id, _) = f.edit(json!({"action":"pattern","curves":[side(0)],"layout":rows}));
    check(&f, id, &[side(1), side(3)]);
}

/// A row of `count` lines without anything that holds them.
fn row(f: &mut Fixture, count: u32) -> Vec<Uuid> {
    let place = |n: u32| f64::from(n) * 3.;
    (0..count)
        .map(|n| {
            let (a, b) = (f.point(place(n), 1.), f.point(place(n), 2.));
            f.line(a, b)
        })
        .collect()
}

#[test]
fn copies_beyond_what_a_plan_can_take_are_refused_before_any_work() {
    let mut f = Fixture::new();
    let all = row(&mut f, 9);
    let layout = |count: u32| json!({"kind":"linear","line":X_AXIS,"count":count,"spacing_mm":40});
    let grid = json!({"kind":"linear","line":X_AXIS,"count":25,"spacing_mm":40,
        "second":{"line":Y_AXIS,"count":20,"spacing_mm":40}});
    let limit = sketch_edit::MOST_CURVES.to_string();
    let refused = |f: &Fixture, edit: Value| {
        let reason = f.refused(edit.clone());
        assert!(reason.contains(&limit), "{edit}: {reason}");
    };
    // The sources are in the sketch already, so 500 of 8 curves would just fit.
    refused(
        &f,
        json!({"action":"pattern","curves":all,"layout":layout(500)}),
    );
    let (pattern, _) = f.edit(json!({"action":"pattern","curves":all,"layout":layout(2)}));
    for edit in [
        json!({"action":"edit_pattern","pattern":pattern,"layout":layout(500)}),
        json!({"action":"edit_pattern","pattern":pattern,"layout":grid}),
    ] {
        refused(&f, edit);
    }
    // Every side of a polygon and its circle count, whichever of them is named.
    let (_, polygon) = f.edit(
        json!({"action":"regular_polygon","x_mm":0,"y_mm":90,"radius_mm":10,
        "sides":32,"fit":"inscribed"}),
    );
    let side = polygon["lines"][0].clone();
    refused(
        &f,
        json!({"action":"pattern","curves":[side],"layout":layout(200)}),
    );
    let count = |f: &Fixture| sketch_edit::curve_count(f.stored());
    assert_eq!(count(&f), f.sketch().entities.len());
    // In a sketch at the limit even one more copy or corner is too many, but fewer always fit.
    let mut f = Fixture::new();
    let (a, corner, b) = (f.point(-9., 1.), f.point(-5., 1.), f.point(-5., 9.));
    let side = f.line(a, corner);
    let mut all = vec![side, f.line(corner, b)];
    all.extend(row(&mut f, 6));
    let (pattern, _) = f.edit(json!({"action":"pattern","curves":all,"layout":layout(500)}));
    let held = f.sketch().entities.len();
    assert_eq!(held, sketch_edit::MOST_CURVES);
    assert_eq!(count(&f), held);
    for edit in [
        json!({"action":"pattern","curves":[side],"layout":layout(2)}),
        json!({"action":"transform","geometry":[side],"move_mm":[0,-9],"copy":true}),
        json!({"action":"corner","corners":[corner],"shape":{"kind":"fillet","radius_mm":1}}),
    ] {
        refused(&f, edit);
    }
    f.edit(json!({"action":"edit_pattern","pattern":pattern,"layout":layout(2)}));
    f.edit(json!({"action":"transform","geometry":[side],"move_mm":[0,-9],"copy":true}));
}

/// A line with a text of `letters` letters on it.
fn lettered(f: &mut Fixture, letters: usize) -> (Uuid, Uuid) {
    let (a, b) = (f.point(0., 0.), f.point(900., 0.));
    let line = f.line(a, b);
    let content = "a".repeat(letters);
    let text = json!({"action":"text","curve":line,"content":content,"height_mm":5});
    (line, f.edit(text).0)
}

#[test]
fn the_letters_of_a_text_count_for_the_limit() {
    let limit = sketch_edit::MOST_CURVES.to_string();
    let refused = |f: &Fixture, edit: Value| {
        let reason = f.refused(edit.clone());
        assert!(
            reason.contains(&limit) && reason.contains("letter"),
            "{edit}: {reason}"
        );
    };
    let rows = |count| json!({"kind":"linear","line":Y_AXIS,"count":count,"spacing_mm":9});
    let mut f = Fixture::new();
    let (line, text) = lettered(&mut f, 200);
    refused(
        &f,
        json!({"action":"pattern","curves":[text],"layout":rows(500)}),
    );
    let copy = json!({"action":"transform","geometry":[line,text],"move_mm":[0,9],"copy":true});
    let mut copies = 1;
    while f.try_edit(&copy, Uuid::from_u128(9999)).is_ok() {
        f.edit(copy.clone());
        copies += 1;
        assert!(copies < 10, "a sketch takes {copies} texts of 200 letters");
    }
    assert!(copies > 1, "a text of 200 letters can be copied");
    refused(&f, copy);
    // Longer letters for all copies of a text, and one more text, are copies as well.
    let mut f = Fixture::new();
    let (line, text) = lettered(&mut f, 1);
    f.edit(json!({"action":"pattern","curves":[text],"layout":rows(20)}));
    let long = "b".repeat(200);
    refused(&f, json!({"action":"edit_text","text":text,"content":long}));
    f.edit(json!({"action":"edit_text","text":text,"content":"bcd"}));
    f.edit(json!({"action":"text","curve":line,"content":"short","height_mm":5}));
}

#[test]
fn a_parameter_cannot_take_a_pattern_past_the_limit() {
    let mut f = Fixture::new();
    let sources = row(&mut f, 9);
    let layout = json!({"kind":"linear","line":X_AXIS,"count":2,"spacing_mm":40});
    let (pattern, _) = f.edit(json!({"action":"pattern","curves":sources,"layout":layout}));
    let plan = |f: &Fixture, edit: Value, seed: u128| {
        let edit = serde_json::from_value(edit).unwrap();
        part_edit::plan(&f.part, &f.part.build(), &edit, Uuid::from_u128(seed))
    };
    let run = |f: &mut Fixture, edit: Value, seed: u128| {
        let (writes, id, _) = plan(f, edit, seed).unwrap();
        for tx in writes {
            f.part.apply(tx);
        }
        id
    };
    let n = run(
        &mut f,
        json!({"action":"add_parameter","name":"n","expression":"2"}),
        500,
    );
    f.part.apply(ModelingTransaction::SetExpression {
        step_id: SKETCH,
        input: Input::SketchPattern {
            pattern,
            value: PatternValue::Count,
        },
        expression: Some(Expression::new("n", Units::default())),
        settled: None,
    });
    let set = |n: Uuid, to: &str| json!({"action":"edit_parameter","parameter":n,"expression":to});
    let reason = match plan(&f, set(n, "500"), 501) {
        Err(PlanError::Design(reason)) => reason,
        other => panic!("{other:?}"),
    };
    assert!(
        reason.contains(&sketch_edit::MOST_CURVES.to_string()),
        "{reason}"
    );
    run(&mut f, set(n, "4"), 502);
    assert_eq!(f.sketch().entities.len(), 9 * 4);
    // What a user made larger can only shrink, and any other number may change.
    let mut large = f.part.clone();
    let Some(ModelingTransaction::SetParameter(mut stored)) = plan(&f, set(n, "3"), 503)
        .unwrap()
        .0
        .into_iter()
        .find(|tx| matches!(tx, ModelingTransaction::SetParameter(_)))
    else {
        panic!("a parameter is one write");
    };
    stored.expression = Expression::new("490", Units::default());
    large.apply(ModelingTransaction::SetParameter(stored.clone()));
    stored.expression = Expression::new("480", Units::default());
    let mut smaller = large.clone();
    smaller.apply(ModelingTransaction::SetParameter(stored));
    check_budget(&large, &smaller).unwrap();
    check_budget(&large, &large).unwrap();
    assert!(check_budget(&smaller, &large).is_err());
}

#[test]
fn extend_reports_that_a_driving_length_holds_the_end_back() {
    let mut f = Fixture::new();
    let (a, b) = (f.point(0., 0.), f.point(10., 0.));
    let line = f.line(a, b);
    let (c, d) = (f.point(20., -5.), f.point(20., 5.));
    f.line(c, d);
    f.edit(json!({"action":"constrain","relation":{"kind":"fix","geometry":a}}));
    f.edit(json!({"action":"constrain","relation":{"kind":"horizontal","line":line}}));
    f.edit(json!({"action":"constrain","relation":{
        "kind":"distance","a":a,"b":b,"axis":"aligned","distance_mm":10}}));
    let reason = f.refused(json!({"action":"extend","entity":line,"endpoint":b}));
    assert_eq!(
        reason,
        "The constraints keep this end from reaching the next curve."
    );
}

#[test]
fn a_move_turns_scales_and_says_what_it_removes() {
    let mut f = Fixture::new();
    let (a, b) = (f.point(0., 1.), f.point(10., 1.));
    let line = f.line(a, b);
    let (level, _) =
        f.edit(json!({"action":"constrain","relation":{"kind":"horizontal","line":line}}));
    let (_, report) = f.edit(json!({"action":"transform","geometry":[line],"move_mm":[5.,2.]}));
    assert_eq!(report["removed"], json!({}));
    near(f.at(a), [5., 3.]);
    let (target, report) =
        f.edit(json!({"action":"transform","geometry":[line],"angle_deg":90,"about":a}));
    assert_eq!(target, line);
    near(f.at(b), [5., 13.]);
    assert_eq!(
        report["removed"]["constraints"]["ids"],
        json!([level]),
        "{report}"
    );
    assert_eq!(dof(&report), 4);
    f.edit(json!({"action":"transform","geometry":[line],"scale":0.5,"about":a}));
    near(f.at(b), [5., 8.]);
    f.edit(json!({"action":"constrain","relation":{"kind":"fix","geometry":a}}));
    let reason = f.refused(json!({"action":"transform","geometry":[line],"move_mm":[1.,0.]}));
    assert_eq!(reason, format!("Fixed geometry holds the selection. {a}"));
}

#[test]
fn a_copy_brings_its_dimensions_and_their_formulas() {
    let mut f = Fixture::new();
    let (writes, _, _) = part_edit::plan(
        &f.part,
        &f.part.build(),
        &serde_json::from_value(
            json!({"action":"add_parameter","name":"span","expression":"12 mm"}),
        )
        .unwrap(),
        Uuid::from_u128(500),
    )
    .unwrap();
    for tx in writes {
        f.part.apply(tx);
    }
    let (a, b) = (f.point(0., 1.), f.point(10., 1.));
    let line = f.line(a, b);
    let (length, _) = f.edit(json!({"action":"constrain","relation":{
        "kind":"distance","a":a,"b":b,"axis":"aligned","distance_mm":10}}));
    f.edit(json!({"action":"expression","constraint":length,"expression":"span","unit":"mm"}));
    let (copy, report) =
        f.edit(json!({"action":"transform","geometry":[line],"move_mm":[0.,9.],"copy":true}));
    assert_eq!(report["copies"], json!([{"source":line,"copy":copy}]));
    assert_eq!(dof(&report), 6);
    assert_eq!(f.part.steps()[0].expressions.len(), 2);
    let Some(SketchEntity::Line { start, end }) = f.stored().entity(copy) else {
        panic!("the copy is a line");
    };
    assert!((f.at(start).distance(f.at(end)) - 12.).abs() < 1e-6);
    // A larger copy cannot follow the formula, and a move that scales it is refused whole.
    f.edit(
        json!({"action":"transform","geometry":[line],"move_mm":[0.,30.],"scale":2.,
        "copy":true}),
    );
    assert_eq!(f.part.steps()[0].expressions.len(), 2);
    let reason = f.refused(json!({"action":"transform","geometry":[line],"scale":2.}));
    assert_eq!(
        reason,
        format!("A dimension of the selection follows an expression. {length}")
    );
}

#[test]
fn a_copy_names_the_fixes_it_brings() {
    let mut f = Fixture::new();
    let (a, b, c) = (f.point(0., 1.), f.point(10., 1.), f.point(30., 1.));
    let line = f.line(a, b);
    let (circle, _) = f.edit(json!({"action":"circle","center":c,"radius_mm":3}));
    let copy = json!({"action":"transform","geometry":[line,circle],"move_mm":[0.,9.],"copy":true});
    let (_, report) = f.edit(copy.clone());
    assert!(report["notice"].is_null(), "{report}");
    assert_ne!(report["solver"]["state"], "fully_constrained");
    f.edit(
        json!({"action":"delete","geometry":report["copies"].as_array().unwrap()
        .iter().map(|row| row["copy"].clone()).collect::<Vec<_>>()}),
    );
    for geometry in [line, circle] {
        f.edit(json!({"action":"constrain","relation":{"kind":"fix","geometry":geometry}}));
    }
    let held: Vec<Uuid> = f.stored().constraints.iter().map(|(id, _)| *id).collect();
    let (_, report) = f.edit(copy);
    let made = f.stored().constraints.iter();
    let made: Vec<Uuid> = made
        .map(|(id, _)| *id)
        .filter(|id| !held.contains(id))
        .collect();
    assert_eq!((fixes(f.stored()), made.len()), (4, 2));
    assert_eq!(report["solver"]["state"], "fully_constrained");
    let notice = report["notice"].as_str().unwrap();
    assert!(
        made.iter().all(|id| notice.contains(&id.to_string())),
        "{notice}"
    );
}

#[test]
fn a_driven_dimension_measures_without_holding() {
    let mut f = Fixture::new();
    let (corners, _) = f.rectangle(30., 40.);
    let measure = json!({"kind":"distance","a":corners[0],"b":corners[2],"axis":"aligned"});
    let (id, report) = f.edit(json!({"action":"driven_dimension","measure":measure}));
    assert_eq!(dof(&report), PLACED);
    assert!(f.stored().is_driven(id));
    let read = sketch_edit::inspect(&f.part, &f.part.build(), SKETCH, 0).unwrap();
    let row = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .unwrap();
    assert_eq!(row["driven"], true);
    assert!((row["value"].as_f64().unwrap() - 50.).abs() < 1e-6);
    assert!(f
        .refused(json!({"action":"driven_dimension","measure":measure}))
        .contains("already"));
    // What nothing defines yet would have to drive.
    let far = f.point(80., 3.);
    let open = json!({"kind":"distance","a":corners[0],"b":far,"axis":"aligned"});
    assert!(f
        .refused(json!({"action":"driven_dimension","measure":open}))
        .contains("does not define"));
}

#[test]
fn a_text_stands_on_its_curve_and_every_field_can_change() {
    let mut f = Fixture::new();
    let (a, b) = (f.point(0., 0.), f.point(60., 0.));
    let line = f.line(a, b);
    let (id, report) =
        f.edit(json!({"action":"text","curve":line,"content":"CADara","height_mm":8}));
    assert_eq!(dof(&report), 4, "the letters add no freedom");
    assert!(report["notice"].is_null());
    f.edit(
        json!({"action":"edit_text","text":id,"content":"Lid","font":"serif","align":"center",
        "stands":"middle","height_mm":5,"turned":true}),
    );
    let text = f.stored().text(id).unwrap().clone();
    assert_eq!(
        (text.content.as_str(), text.height, text.turned),
        ("Lid", 5., true)
    );
    assert_eq!(text.on, line);
    let (_, report) = f.edit(json!({"action":"edit_text","text":id,"content":"Lid \u{2603}"}));
    assert!(report["notice"].as_str().unwrap().contains("U+2603"));
    f.refused(json!({"action":"edit_text","text":id,"height_mm":5}));
    f.refused(json!({"action":"text","curve":id,"content":"x","height_mm":5}));
    let (_, report) = f.edit(json!({"action":"delete","geometry":[line]}));
    assert!(f.stored().text(id).is_none());
    assert_eq!(report["removed"]["curves"]["count"], 2, "{report}");
}

#[test]
fn a_text_in_a_font_file_says_what_is_not_known() {
    let mut f = Fixture::new();
    let (line, text) = lettered(&mut f, 3);
    let font = SketchFont::File {
        file: AttachmentId::of(b"no font"),
        name: "Brand.ttf".into(),
    };
    f.part.apply(ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(SketchChange::SetText {
            entity: text,
            change: TextChange::Font(font),
        }),
    });
    let run = |edit: Value| f.try_edit(&edit, Uuid::from_u128(9999));
    let (_, _, report) = run(json!({"action":"edit_text","text":text,"content":"Lid"})).unwrap();
    assert!(
        report["notice"].as_str().unwrap().contains("not checked"),
        "{report}"
    );
    // Another font can be checked again.
    let (_, _, report) = run(json!({"action":"edit_text","text":text,"font":"serif"})).unwrap();
    assert!(report["notice"].is_null(), "{report}");
    for turn in [json!({"angle_deg":30}), json!({"scale":2})] {
        let mut edit = json!({"action":"transform","geometry":[line,text]});
        edit.as_object_mut()
            .unwrap()
            .extend(turn.as_object().unwrap().clone());
        let reason = f.refused(edit.clone());
        assert!(reason.contains("middle"), "{reason}");
        edit["about"] = json!(ORIGIN);
        run(edit).unwrap();
    }
    run(json!({"action":"transform","geometry":[line,text],"move_mm":[1,2]})).unwrap();
}

/// A block standing on XY with a second sketch on its plane, and the reference of its top face.
fn block() -> (Fixture, Uuid) {
    let mut f = Fixture::new();
    f.rectangle(40., 20.);
    let extrude = serde_json::from_value(
        json!({"action":"extrude","name":"Block","sketch":SKETCH,"mode":"new_body",
        "depth_mm":10}),
    )
    .unwrap();
    let mut feature = |seed: u128, edit| {
        let (writes, id, _) =
            part_edit::plan(&f.part, &f.part.build(), edit, Uuid::from_u128(seed)).unwrap();
        for tx in writes {
            f.part.apply(tx);
        }
        id
    };
    feature(600, &extrude);
    let edit = serde_json::from_value(
        json!({"action":"create","name":"Above","plane":"xy","offset_mm":10}),
    )
    .unwrap();
    let above = Uuid::from_u128(601);
    let (writes, _, _) = sketch_edit::plan(&f.part, &f.part.build(), &edit, above).unwrap();
    for tx in writes {
        f.part.apply(tx);
    }
    (f, above)
}

/// The top face of the [`block`].
fn top(model: &BuiltModel) -> TopoRef {
    let neighbors = model.neighbors();
    let faces = model.shape.faces();
    let mut faces = faces.map(|face| neighbors.reference(&Shape::from_face(&face)).unwrap());
    faces
        .find(|face| {
            let edges = model.face_edge_refs(face);
            edges.len() == 4 && edges.iter().all(|edge| edge.fingerprint.centroid[2] > 9.99)
        })
        .unwrap()
}

#[test]
fn projected_edges_follow_the_model_and_only_what_stands_before_the_sketch() {
    let (mut f, above) = block();
    let model = f.part.build();
    let picks = [(SubshapeKind::Face, top(&model))];
    let seed = Uuid::from_u128(700);
    let plan =
        |sketch| sketch_edit::plan_projection(&f.part, &model, sketch, &picks, seed, &NoProject);
    let (writes, id, report) = plan(above).unwrap();
    assert_eq!(plan(above).unwrap().0, writes);
    assert_eq!(id, seed);
    assert_eq!(report["curves"].as_array().unwrap().len(), 4);
    assert_eq!(dof(&report), 0);
    // The first sketch makes the block, so it can't stand on it.
    assert!(
        matches!(plan(SKETCH), Err(PlanError::Design(reason)) if reason.contains("not exist yet"))
    );
    let mut part = f.part.clone();
    for tx in writes {
        part.apply(tx);
    }
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let shown = &built
        .sketches
        .iter()
        .find(|(id, _)| *id == above)
        .unwrap()
        .1;
    assert!(matches!(
        shown.entity(seed),
        Some(SketchEntity::Line { .. })
    ));
    let again = sketch_edit::plan_projection(
        &part,
        &built,
        above,
        &picks,
        Uuid::from_u128(701),
        &NoProject,
    );
    assert!(matches!(again, Err(PlanError::Design(reason)) if reason.contains("already")));
    // The block grows and the projection with it.
    let width = |part: &PersistentData| {
        let built = part.build();
        let sketch = &built
            .sketches
            .iter()
            .find(|(id, _)| *id == above)
            .unwrap()
            .1;
        let xs = sketch.points.iter().map(|(_, p)| p.pos.x);
        xs.clone().fold(f64::MIN, f64::max) - xs.fold(f64::MAX, f64::min)
    };
    assert!((width(&part) - 40.).abs() < 1e-6);
    f.part = part;
    let read = sketch_edit::inspect(&f.part, &built, SKETCH, 0).unwrap();
    let constraint = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["relation"] == "distance" && row["value"] == 40.)
        .unwrap()["id"]
        .clone();
    f.edit(json!({"action":"dimension","constraint":constraint,"unit":"mm","value":55}));
    assert!((width(&f.part) - 55.).abs() < 1e-6);
    // It goes like any other curve.
    let mut args = json!({"action":"delete","geometry":[seed]});
    args["sketch"] = json!(above);
    let edit: Edit = serde_json::from_value(args).unwrap();
    let (writes, _, report) =
        sketch_edit::plan(&f.part, &f.part.build(), &edit, Uuid::from_u128(702)).unwrap();
    assert_eq!(report["removed"]["curves"]["ids"], json!([seed]));
    for tx in writes {
        f.part.apply(tx);
    }
    // The other edges keep their corners, also the ones they shared with it.
    let built = f.part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!((width(&f.part) - 55.).abs() < 1e-6);
}

#[test]
fn edges_are_only_projected_into_a_sketch_with_room_for_them() {
    let (mut f, above) = block();
    let mut draw = |change| {
        f.part.apply(ModelingTransaction::Edit {
            step_id: above,
            change: ModelingChange::Sketch(change),
        });
    };
    let [start, end, line, text] = [10, 11, 12, 13].map(Uuid::from_u128);
    for (id, x) in [(start, 0.), (end, 9000.)] {
        let pos = Point2D::new(x, 50.);
        let point = SketchPoint { pos, fixed: true };
        draw(SketchChange::AddPoint { id, point });
    }
    let entity = SketchEntity::Line { start, end };
    draw(SketchChange::AddEntity { id: line, entity });
    // The line, the text and the four edges of the top are six curves, and a letter is two.
    let full = (sketch_edit::MOST_CURVES - 6) / 2;
    let entity = SketchEntity::Text(Box::new(SketchText {
        on: line,
        content: "i".repeat(full + 1),
        font: SketchFont::default(),
        height: 1.,
        align: TextAlign::default(),
        stands: TextPlace::default(),
        mirrored: false,
        turned: false,
    }));
    draw(SketchChange::AddEntity { id: text, entity });
    let project = |part: &PersistentData| {
        let model = part.build();
        let picks = [(SubshapeKind::Face, top(&model))];
        sketch_edit::plan_projection(
            part,
            &model,
            above,
            &picks,
            Uuid::from_u128(700),
            &NoProject,
        )
    };
    let refused = project(&f.part);
    assert!(
        matches!(&refused, Err(PlanError::Design(reason)) if reason.contains("Project fewer")),
        "{refused:?}"
    );
    f.part.apply(ModelingTransaction::Edit {
        step_id: above,
        change: ModelingChange::Sketch(SketchChange::SetText {
            entity: text,
            change: TextChange::Content("i".repeat(full)),
        }),
    });
    project(&f.part).unwrap();
}
