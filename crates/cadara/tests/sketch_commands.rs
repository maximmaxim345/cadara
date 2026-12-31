//! The dialogs that modify a sketch and the commands of an assistant make the same sketch of the
//! same input.
//!
//! The transactions themselves differ. A dialog previews each number and pick in the draft of its
//! sketch, so the draft saves the steps to the result, where a command writes the result at once.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use design_tools::{commands::sketch_edit::Edit, sketch_edit};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::copy_id;
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use module::DataSection;
use serde_json::{json, Value};
use uuid::Uuid;

fn data(part: &WorkspaceHarness) -> PersistentData {
    part.view()
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open")
        .persistent
        .clone()
}

fn sketch(data: &PersistentData) -> Sketch {
    let ModelingOperation::Sketch(sketch) = &data.steps()[0].operation else {
        panic!("the first step is the sketch");
    };
    sketch.clone()
}

/// A finished sketch with a rectangle of 40 by 25 mm from the origin.
fn rectangle() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part
}

/// A sketch as an edit left it, with nothing in it that depends on the way there.
fn settled(sketch: &Sketch) -> Sketch {
    let mut sketch = sketch.clone();
    let near = |v: f64| (v * 1e7).round() / 1e7;
    for (_, point) in &mut sketch.points {
        point.pos.x = near(point.pos.x);
        point.pos.y = near(point.pos.y);
    }
    sketch
}

/// Checks that `act` in the open sketch makes what the command `edit` makes, with the id `new`
/// finds in the result as its seed.
fn same(
    part: &mut WorkspaceHarness,
    edit: impl FnOnce(&Sketch) -> Value,
    new: impl FnOnce(&Sketch) -> Uuid,
    act: impl FnOnce(&mut WorkspaceHarness),
) {
    same_but(part, edit, |_, made| new(made), act, |_| {});
}

/// Like [`same`], with `new` reading the sketch before and after, and without what `forget` takes
/// out of both results.
fn same_but(
    part: &mut WorkspaceHarness,
    edit: impl FnOnce(&Sketch) -> Value,
    new: impl FnOnce(&Sketch, &Sketch) -> Uuid,
    act: impl FnOnce(&mut WorkspaceHarness),
    forget: impl Fn(&mut Sketch),
) {
    let mut planned = data(part);
    let model = part.built();
    let before = sketch(&planned);
    let mut edit = edit(&before);
    edit["sketch"] = json!(planned.steps()[0].id);
    part.msg("edit:0");
    act(part);
    part.msg("finish");
    let made = sketch(&data(part));
    assert_ne!(before, made, "the dialog changes something: {edit}");
    let seed = new(&before, &made);
    let edit: Edit = serde_json::from_value(edit).expect("the command is well formed");
    let (writes, _, _) =
        sketch_edit::plan(&planned, &model, &edit, seed).expect("the command is planned");
    for write in writes {
        planned.apply(write);
    }
    let result = |data: &PersistentData| {
        let mut sketch = settled(&sketch(data));
        forget(&mut sketch);
        sketch
    };
    assert_eq!(result(&data(part)), result(&planned));
    let mut formulas = [data(part), planned].map(|data| data.steps()[0].expressions.clone());
    for formulas in &mut formulas {
        formulas.sort_by_key(|(input, _)| format!("{input:?}"));
    }
    assert_eq!(formulas[0], formulas[1]);
}

fn curves(sketch: &Sketch) -> Vec<Uuid> {
    sketch.entities.iter().map(|(id, _)| *id).collect()
}

fn point_at(sketch: &Sketch, x: f64, y: f64) -> Uuid {
    let at = Point2D::new(x, y);
    let mut points = sketch.points.iter();
    let found = points.find(|(_, point)| point.pos.distance(at) < 1e-6);
    found.expect("a corner lies there").0
}

fn first_pattern(sketch: &Sketch) -> Uuid {
    sketch.patterns[0].0
}

fn first_fillet(sketch: &Sketch) -> Uuid {
    sketch.fillets[0].0
}

/// A finished sketch with a hexagon of radius 10 around (60, 30), its first corner to the right.
fn hexagon() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(60.0, 30.0);
    part.click_sketch(70.0, 30.0);
    part.msg("finish");
    let polygons = sketch(&data(&part)).polygons;
    assert_eq!(polygons[0].1.sides, 6);
    part
}

/// The middle of side `k` of [`hexagon`].
fn middle_of(k: u32) -> [f64; 2] {
    let (sin, cos) = (f64::from(k) * 60.0 + 30.0).to_radians().sin_cos();
    let apothem = 10.0 * 0.75_f64.sqrt();
    [apothem.mul_add(cos, 60.0), apothem.mul_add(sin, 30.0)]
}

fn side(sketch: &Sketch, k: u32) -> Uuid {
    polygon_part(sketch.polygons[0].0, PolygonPart::Side(k))
}

/// The id a copy was made with, from the copy of the curve `source`.
fn copied_with(before: &Sketch, made: &Sketch, source: Uuid) -> Uuid {
    let held = curves(before);
    // The id of a copy is the seed and that of its source, bit by bit.
    let seeds = curves(made).into_iter().filter(|id| !held.contains(id));
    let mut seeds = seeds
        .map(|copy| Uuid::from_u128(copy.as_u128() ^ copy_id(Uuid::nil(), source, 1).as_u128()));
    seeds
        .find(|seed| {
            let mut sources = held.iter();
            sources.all(|source| made.entity(copy_id(*seed, *source, 1)).is_some())
        })
        .expect("every curve has a copy")
}

#[test]
fn an_offset_and_its_new_distance() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "pattern", "curves": curves(sketch),
                "layout": {"kind": "offset", "distance_mm": 6}})
        },
        first_pattern,
        |part| {
            part.msg("spattern:offset");
            part.click_sketch(20.0, 0.0);
            part.msg("value:distance=6");
            part.msg("accept");
        },
    );
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_pattern", "pattern": first_pattern(sketch),
                "layout": {"kind": "offset", "distance_mm": -4}})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editpat:0");
            part.msg("value:distance=-4");
            part.msg("accept");
        },
    );
}

#[test]
fn a_mirror_and_a_linear_pattern() {
    for (kind, layout) in [
        ("mirror", json!({"kind": "mirror", "line": X_AXIS})),
        (
            "linear",
            json!({"kind": "linear", "line": X_AXIS, "count": 4, "spacing_mm": 50}),
        ),
    ] {
        let mut part = rectangle();
        same(
            &mut part,
            |sketch| json!({"action": "pattern", "curves": [curves(sketch)[2]], "layout": layout}),
            first_pattern,
            |part| {
                part.msg(&format!("spattern:{kind}"));
                part.click_sketch(20.0, 25.0);
                part.msg(if kind == "mirror" {
                    "spfield:line"
                } else {
                    "spfield:direction"
                });
                part.click_sketch(-20.0, 0.0);
                if kind == "linear" {
                    part.msg("value:count=4");
                    part.msg("value:spacing=50");
                }
                part.msg("accept");
            },
        );
    }
}

#[test]
fn a_fillet_its_radius_and_taking_control_of_it() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "corner", "corners": [sketch.points[1].0],
                "shape": {"kind": "fillet", "radius_mm": 3}})
        },
        first_fillet,
        |part| {
            part.msg("sfillet:fillet");
            part.msg("sfcorner:1");
            part.msg("sfvalue:radius=3");
            part.msg("sfaccept");
        },
    );
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_corner", "fillet": first_fillet(sketch),
                "shape": {"kind": "fillet", "radius_mm": 5}})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editfillet:0");
            part.msg("sfvalue:radius=5");
            part.msg("sfaccept");
        },
    );
    same(
        &mut part,
        |sketch| json!({"action": "release_corner", "fillet": first_fillet(sketch)}),
        |_| Uuid::new_v4(),
        |part| part.msg("releasefillet:0"),
    );
}

#[test]
fn a_chamfer_and_deleting_it() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "corner", "corners": [sketch.points[2].0],
                "shape": {"kind": "chamfer_distances", "first_mm": 2, "second_mm": 5}})
        },
        first_fillet,
        |part| {
            part.msg("sfillet:chamfer");
            part.msg("sfcorner:2");
            part.msg("sfkind:two");
            part.msg("sfvalue:distance=2");
            part.msg("sfvalue:distance2=5");
            part.msg("sfaccept");
        },
    );
    same(
        &mut part,
        |sketch| json!({"action": "delete", "geometry": [first_fillet(sketch)]}),
        |_| Uuid::new_v4(),
        |part| part.msg("delfillet:0"),
    );
}

#[test]
fn turning_curves_about_the_origin() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "transform", "geometry": curves(sketch), "move_mm": [3, -2],
                "angle_deg": 30, "about": ORIGIN})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("smove");
            for n in 0..4 {
                part.msg(&format!("smcurve:{n}"));
            }
            part.msg("smcenter:origin");
            part.msg("smvalue:x=3");
            part.msg("smvalue:y=-2");
            part.msg("smvalue:angle=30");
            part.msg("smaccept");
        },
    );
}

#[test]
fn a_change_of_a_text() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:text");
    part.click_sketch(5.0, 5.0);
    part.msg("text:Lid");
    part.msg("accept");
    part.msg("finish");
    let text = |sketch: &Sketch| {
        let ids = curves(sketch);
        ids.into_iter()
            .find(|id| sketch.text(*id).is_some())
            .unwrap()
    };
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_text", "text": text(sketch), "content": "Base",
                "font": "serif", "align": "right"})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("edittext:0");
            part.msg("text:Base");
            part.msg("textfont:serif");
            part.msg("textalign:right");
            part.msg("accept");
        },
    );
}

#[test]
fn a_circular_pattern_and_one_with_two_rows() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "pattern", "curves": [curves(sketch)[1], curves(sketch)[2]],
                "layout": {"kind": "circular", "center": point_at(sketch, 0.0, 0.0), "count": 3, "angle_deg": 80,
                    "per_copy": true}})
        },
        first_pattern,
        |part| {
            part.msg("spattern:circular");
            part.click_sketch(40.0, 12.0);
            part.click_sketch(20.0, 25.0);
            part.msg("spfield:center");
            part.click_sketch(0.0, 0.0);
            part.msg("value:count=3");
            part.msg("spspread:step");
            part.msg("value:angle=80");
            part.msg("accept");
        },
    );
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| {
            json!({"action": "pattern", "curves": [curves(sketch)[2]],
                "layout": {"kind": "linear", "line": X_AXIS, "count": 2, "spacing_mm": 50,
                    "second": {"line": Y_AXIS, "count": 3, "spacing_mm": 30}}})
        },
        first_pattern,
        |part| {
            part.msg("spattern:linear");
            part.click_sketch(20.0, 25.0);
            part.msg("spfield:direction");
            part.click_sketch(-20.0, 0.0);
            part.msg("value:count=2");
            part.msg("value:spacing=50");
            part.msg("spsecond");
            part.msg("spfield:direction2");
            part.click_sketch(0.0, -20.0);
            part.msg("value:count_2=3");
            part.msg("value:spacing_2=30");
            part.msg("accept");
        },
    );
}

#[test]
fn a_polygon_about_one_of_its_own_sides_and_then_about_an_axis() {
    let mut part = hexagon();
    let click = |part: &mut WorkspaceHarness, [x, y]: [f64; 2]| part.click_sketch(x, y);
    same(
        &mut part,
        |sketch| {
            json!({"action": "pattern", "curves": [side(sketch, 3)],
                "layout": {"kind": "mirror", "line": side(sketch, 0)}})
        },
        first_pattern,
        |part| {
            part.msg("spattern:mirror");
            click(part, middle_of(3));
            part.msg("spfield:line");
            click(part, middle_of(0));
            part.msg("accept");
        },
    );
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_pattern", "pattern": first_pattern(sketch),
                "layout": {"kind": "mirror", "line": X_AXIS}})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editpat:0");
            part.msg("spfield:line");
            part.click_sketch(-20.0, 0.0);
            part.msg("accept");
        },
    );
}

#[test]
fn new_curves_for_a_pattern_and_new_corners_for_a_fillet() {
    let mut part = rectangle();
    part.msg("edit:0");
    part.msg("spattern:mirror");
    part.click_sketch(20.0, 25.0);
    part.msg("spfield:line");
    part.click_sketch(-20.0, 0.0);
    part.msg("accept");
    part.msg("finish");
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_pattern", "pattern": first_pattern(sketch),
                "curves": [curves(sketch)[2], curves(sketch)[1]]})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editpat:0");
            part.msg("spfield:curves");
            part.click_sketch(40.0, 12.0);
            part.msg("accept");
        },
    );
    let mut part = rectangle();
    part.msg("edit:0");
    part.msg("sfillet:fillet");
    part.msg("sfcorner:1");
    part.msg("sfvalue:radius=3");
    part.msg("sfaccept");
    part.msg("finish");
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_corner", "fillet": first_fillet(sketch),
                "corners": [sketch.points[1].0, sketch.points[2].0]})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editfillet:0");
            part.msg("sfcorner:2");
            part.msg("sfaccept");
        },
    );
    // The first corner holds the size, so it goes to the next one.
    same(
        &mut part,
        |sketch| {
            json!({"action": "edit_corner", "fillet": first_fillet(sketch),
                "corners": [sketch.points[2].0]})
        },
        |_| Uuid::new_v4(),
        |part| {
            part.msg("editfillet:0");
            part.msg("sfcorner:1");
            part.msg("sfaccept");
        },
    );
}

#[test]
fn deleting_a_curve_a_point_and_a_polygon() {
    let delete = |at: [f64; 2]| {
        move |part: &mut WorkspaceHarness| {
            part.click_sketch(at[0], at[1]);
            part.key("Delete");
        }
    };
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| json!({"action": "delete", "geometry": [curves(sketch)[2]]}),
        |_| Uuid::new_v4(),
        delete([20.0, 25.0]),
    );
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| json!({"action": "delete", "geometry": [point_at(sketch, 40.0, 25.0)]}),
        |_| Uuid::new_v4(),
        delete([40.0, 25.0]),
    );
    let mut part = hexagon();
    same(
        &mut part,
        |sketch| json!({"action": "delete", "geometry": [sketch.polygons[0].0]}),
        |_| Uuid::new_v4(),
        delete(middle_of(2)),
    );
}

#[test]
fn scaling_curves_about_their_middle() {
    let mut part = rectangle();
    same(
        &mut part,
        |sketch| json!({"action": "transform", "geometry": curves(sketch), "scale": 0.5}),
        |_| Uuid::new_v4(),
        |part| {
            part.msg("smove");
            for n in 0..4 {
                part.msg(&format!("smcurve:{n}"));
            }
            part.msg("smvalue:scale=0.5");
            part.msg("smaccept");
        },
    );
}

/// With Dimension armed, picks `at`, places the value and types it.
fn dimension(part: &mut WorkspaceHarness, at: [f64; 2], label: [f64; 2], text: &str) {
    part.click_sketch(at[0], at[1]);
    part.click_sketch(label[0], label[1]);
    part.msg(&format!("dimval:{text}"));
    part.msg("dimcommit");
}

/// A rectangle whose sizes are dimensions, the width a formula.
fn sized_rectangle() -> WorkspaceHarness {
    let mut part = rectangle();
    part.msg("addparam:width=40 mm");
    part.msg("edit:0");
    part.msg("constraint:dimension");
    dimension(&mut part, [20.0, 0.0], [20.0, -20.0], "width");
    dimension(&mut part, [40.0, 12.0], [55.0, 12.0], "25");
    part.msg("escape");
    part.msg("finish");
    assert_eq!(data(&part).steps()[0].expressions.len(), 1);
    part
}

#[test]
fn copies_with_the_formula_of_a_dimension_and_scaled_without_it() {
    for scale in ["1", "2"] {
        let mut part = sized_rectangle();
        same_but(
            &mut part,
            |sketch| {
                json!({"action": "transform", "geometry": curves(sketch), "move_mm": [90, 5],
                    "scale": scale.parse::<f64>().unwrap(), "copy": true})
            },
            |before, made| copied_with(before, made, curves(before)[0]),
            |part| {
                part.msg("smove");
                for n in 0..4 {
                    part.msg(&format!("smcurve:{n}"));
                }
                part.msg("smvalue:x=90");
                part.msg("smvalue:y=5");
                part.msg(&format!("smvalue:scale={scale}"));
                part.msg("smcopy:1");
                part.msg("smaccept");
            },
            |_| {},
        );
        let formulas = data(&part).steps()[0].expressions.len();
        assert_eq!(formulas, if scale == "1" { 2 } else { 1 });
    }
}

#[test]
fn a_copy_of_a_polygon() {
    let mut part = hexagon();
    same_but(
        &mut part,
        |sketch| {
            json!({"action": "transform", "geometry": [sketch.polygons[0].0], "move_mm": [-35, 8],
                "angle_deg": 20, "scale": 1.5, "copy": true})
        },
        |before, made| {
            let source = copy_id(Uuid::nil(), before.polygons[0].0, 1);
            Uuid::from_u128(made.polygons[1].0.as_u128() ^ source.as_u128())
        },
        |part| {
            part.msg("smove");
            part.msg("smcurve:0");
            part.msg("smvalue:x=-35");
            part.msg("smvalue:y=8");
            part.msg("smvalue:angle=20");
            part.msg("smvalue:scale=1.5");
            part.msg("smcopy:1");
            part.msg("smaccept");
        },
        |_| {},
    );
    let made = sketch(&data(&part));
    assert_eq!(made.polygons.len(), 2);
    assert_ne!(made.polygons[0].1.center, made.polygons[1].1.center);
}

#[test]
fn a_dimension_of_what_the_sketch_defines() {
    let mut part = sized_rectangle();
    same_but(
        &mut part,
        |sketch| {
            json!({"action": "driven_dimension", "measure": {"kind": "distance",
                "a": point_at(sketch, 0.0, 0.0), "b": point_at(sketch, 40.0, 25.0),
                "axis": "aligned"}})
        },
        |_, made| made.constraints.last().expect("it was added").0,
        |part| {
            part.msg("constraint:dimension");
            part.click_sketch(0.0, 0.0);
            part.click_sketch(40.0, 25.0);
            part.click_sketch(25.0, 5.0);
            part.msg("escape");
        },
        // The click says where the value goes. A command leaves that to `place_dimension`.
        |sketch| {
            let driven = sketch.driven.clone();
            sketch
                .dimension_labels
                .retain(|(id, _)| !driven.contains(id));
        },
    );
}

#[test]
fn a_new_text_on_an_arc() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:arc-center");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(40.0, 0.0);
    part.click_sketch(20.0, 20.0);
    part.msg("escape");
    part.msg("finish");
    let text = |sketch: &Sketch| {
        let ids = curves(sketch);
        ids.into_iter()
            .find(|id| sketch.text(*id).is_some())
            .unwrap()
    };
    same(
        &mut part,
        // The dialog centers a text on a curve and turns it to read from left to right where the
        // click was. A command says both.
        |sketch| {
            json!({"action": "text", "curve": curves(sketch)[0], "content": "Lid",
                "height_mm": 6, "align": "center", "turned": true})
        },
        text,
        |part| {
            part.msg("tool:text");
            let reach = 20.0 * 0.5_f64.sqrt();
            part.click_sketch(20.0 + reach, reach);
            part.msg("text:Lid");
            part.msg("value:height=6");
            part.msg("accept");
        },
    );
}

/// What a slot drawn after `before` holds, in the order it was added and without its ids: where its
/// points lie, its curves by the points they go through and what holds them together. The line the
/// tool draws between the centers and the dimensions a command adds are left out.
fn outline(before: &Sketch, after: &Sketch) -> (Vec<String>, Vec<String>, Vec<String>) {
    let at = |id: Uuid| {
        let pos = after.point_position(id).expect("the point is stored");
        format!("{:.6} {:.6}", pos.x, pos.y)
    };
    let new = after.entities.iter().skip(before.entities.len());
    let curves: Vec<_> = new
        .filter(|(id, _)| !after.construction.contains(id))
        .collect();
    let place = |id: Uuid| curves.iter().position(|(curve, _)| *curve == id);
    let points = after.points.iter().skip(before.points.len());
    let constraints = after.constraints.iter().skip(before.constraints.len());
    (
        points.map(|(id, _)| at(*id)).collect(),
        curves
            .iter()
            .map(|(_, entity)| match entity {
                SketchEntity::Line { start, end } => format!("{} to {}", at(*start), at(*end)),
                SketchEntity::Arc { center, start, end } => {
                    let [center, start, end] = [center, start, end].map(|id| at(*id));
                    format!("{start} to {end} around {center}")
                }
                other => panic!("no curve of a slot: {other:?}"),
            })
            .collect(),
        constraints
            .filter_map(|(_, constraint)| match constraint {
                SketchConstraint::Tangent { a, b, internal } => Some(format!(
                    "{:?} touches {:?}, {internal}",
                    place(*a),
                    place(*b)
                )),
                SketchConstraint::EqualRadius { a, b } => {
                    Some(format!("{:?} equals {:?}", place(*a), place(*b)))
                }
                _ => None,
            })
            .collect(),
    )
}

#[test]
fn a_slot_drawn_by_hand_has_the_outline_of_one_by_command() {
    for (vertical, end, side) in [
        (false, [90.0, 40.0], [72.0, 48.0]),
        (true, [60.0, 70.0], [52.0, 58.0]),
    ] {
        let mut part = rectangle();
        let mut planned = data(&part);
        let before = sketch(&planned);
        let edit = json!({
            "action": "slot", "sketch": planned.steps()[0].id, "x_mm": 60, "y_mm": 40,
            "spacing_mm": 30, "width_mm": 16, "vertical": vertical,
        });
        let edit: Edit = serde_json::from_value(edit).expect("the command is well formed");
        let (writes, _, _) = sketch_edit::plan(&planned, &part.built(), &edit, Uuid::new_v4())
            .expect("the command is planned");
        for write in writes {
            planned.apply(write);
        }
        part.msg("edit:0");
        part.msg("tool:slot");
        for [x, y] in [[60.0, 40.0], end, side] {
            part.click_sketch(x, y);
        }
        part.msg("finish");
        let drawn = outline(&before, &sketch(&data(&part)));
        assert_eq!(drawn, outline(&before, &sketch(&planned)));
        let (points, curves, constraints) = drawn;
        assert_eq!([points.len(), curves.len(), constraints.len()], [6, 4, 5]);
    }
}
