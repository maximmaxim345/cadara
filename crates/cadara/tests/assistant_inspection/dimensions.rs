//! An editable dimension has the same size in the Step summary and the sketch.
use super::{cache, design, id, Fixture};
use desktop_mcp::policy::{Section, Tool};
use modeling_module::{
    expression::Parameter,
    operation::{
        sketch::{
            DistanceAxis, Point2D, Sketch, SketchConstraint as Constraint, SketchEntity as Entity,
            SketchPoint,
        },
        ModelingOperation,
    },
    persistent_data::ModelingTransaction,
    ModelingModule,
};
use project::{DataId, DocumentId};
use serde_json::{json, Value};
use uuid::Uuid;

fn edit(f: &mut Fixture, data: DataId, input: Value) -> Value {
    let view = f.view();
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent;
    let input = serde_json::from_value(input).unwrap();
    let (writes, _, output) =
        design::sketch_edit::plan(part, &part.build(), &input, Uuid::new_v4()).unwrap();
    for tx in writes {
        f.part_change(data, tx);
    }
    output
}

fn read(f: &Fixture, doc: DocumentId, sketch: Uuid) -> (Value, Value) {
    let mut project = f.project().fork_replica(f.project().user());
    let history = project.log_len();
    let cache = cache();
    let document = doc.uuid();
    let mut execute =
        |tool| design::execute(&mut project, &tool, &cache, Default::default()).unwrap();
    let steps = execute(Tool::Inspect {
        document,
        inline_part: None,
        section: Section::Steps,
        offset: 0,
    });
    let detail = execute(Tool::Sketch {
        document,
        inline_part: None,
        sketch,
        offset: 0,
    });
    assert_eq!(project.log_len(), history);
    let summary = &steps["items"][0];
    assert_eq!(summary["step"], json!(sketch));
    assert_eq!(summary["input_error"], false);
    (summary.clone(), detail)
}

fn check((step, sketch): &(Value, Value), dimension: &Value, mm: f64, diameter: bool) {
    let field = step["dimensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["dimension"] == *dimension)
        .unwrap();
    let item = sketch["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == *dimension)
        .unwrap();
    assert_eq!(field["value"], mm);
    assert_eq!(field["unit"], "mm");
    assert_eq!(field["diameter"], diameter);
    for key in ["value", "unit", "diameter", "expression", "driven"] {
        assert_eq!(field[key], item[key], "{key} in {field} vs {item}");
    }
}

#[test]
fn round_profile_radii_are_read_and_edited_as_diameters() {
    for (radius, mm) in [
        (json!(4.5), 9.),
        (json!("9 mm / 2"), 9.),
        (json!(0.001), 0.002),
        (json!(500_000), 1_000_000.),
    ] {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<ModelingModule>();
        let made = edit(
            &mut f,
            data,
            json!({"action":"create","plane":"xy","name":"Flange"}),
        );
        let sketch: Uuid = serde_json::from_value(made["sketch"].clone()).unwrap();
        let result = edit(
            &mut f,
            data,
            json!({"action":"round_profile","sketch":sketch,
            "x_mm":0,"y_mm":0,"radius_mm":radius}),
        );
        let read = read(&f, doc, sketch);
        assert_eq!(read.0["dimension_count"], 1);
        assert!(read.0["dimensions"][0]["expression"].is_null());
        check(&read, &result["radius_constraint"], mm, true);
    }
}

#[test]
fn a_linked_diameter_follows_its_parameter_and_explicit_replacement() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let sketch = id(1);
    f.step(data, 1, ModelingOperation::Sketch(Sketch::default()));
    let mut bore = Parameter::new("bore", "9 mm");
    f.part_change(data, ModelingTransaction::SetParameter(bore.clone()));
    let result = edit(
        &mut f,
        data,
        json!({"action":"round_profile","sketch":sketch,
        "x_mm":0,"y_mm":0,"radius_mm":"bore / 2"}),
    );
    let dimension = &result["radius_constraint"];
    bore.expression.text = "13 mm".into();
    f.part_change(data, ModelingTransaction::SetParameter(bore));
    let linked = read(&f, doc, sketch);
    check(&linked, dimension, 13., true);
    assert!(linked.0["dimensions"][0]["expression"]
        .as_str()
        .unwrap()
        .contains("bore"));

    edit(
        &mut f,
        data,
        json!({"action":"dimension","sketch":sketch,
        "constraint":dimension,"unit":"mm","value":12.5,"replace_expression":true}),
    );
    let replaced = read(&f, doc, sketch);
    check(&replaced, dimension, 12.5, true);
    assert!(replaced.0["dimensions"][0]["expression"].is_null());
}

fn point(n: u128, x: f64, y: f64) -> (Uuid, SketchPoint) {
    (
        id(n),
        SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        },
    )
}

#[test]
fn only_full_ellipse_axes_are_diameters_and_arcs_keep_their_radius() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let sketch = Sketch {
        points: vec![
            point(2, 0., 0.),
            point(3, 4.5, 0.),
            point(4, 0., 4.5),
            point(5, 12., 0.),
            point(6, 17., 0.),
        ],
        entities: vec![
            (
                id(10),
                Entity::Arc {
                    center: id(2),
                    start: id(3),
                    end: id(4),
                },
            ),
            (
                id(11),
                Entity::Ellipse {
                    center: id(5),
                    major: id(6),
                    minor: 1.,
                },
            ),
        ],
        constraints: vec![
            (
                id(20),
                Constraint::Radius {
                    entity: id(10),
                    value: 4.5,
                },
            ),
            (
                id(21),
                Constraint::Radius {
                    entity: id(11),
                    value: 1.,
                },
            ),
            (
                id(22),
                Constraint::Distance {
                    a: id(6),
                    b: id(5),
                    value: 5.,
                    axis: DistanceAxis::Aligned,
                },
            ),
            (
                id(23),
                Constraint::Distance {
                    a: id(2),
                    b: id(5),
                    value: 12.,
                    axis: DistanceAxis::Horizontal,
                },
            ),
        ],
        driven: vec![id(23)],
        ..Sketch::default()
    };
    f.step(data, 1, ModelingOperation::Sketch(sketch));
    let read = read(&f, doc, id(1));
    check(&read, &json!(id(20)), 4.5, false);
    check(&read, &json!(id(21)), 2., true);
    check(&read, &json!(id(22)), 10., true);
    check(&read, &json!(id(23)), 12., false);
    assert_eq!(read.0["dimensions"][3]["driven"], true);
}

#[test]
fn only_the_first_twelve_inputs_are_listed_but_the_count_includes_all() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let mut sketch = Sketch::default();
    for i in 0..13_u32 {
        let n = u128::from(i);
        sketch.points.push(point(10 + n, 4. * f64::from(i), 0.));
        sketch.entities.push((
            id(30 + n),
            Entity::Circle {
                center: id(10 + n),
                radius: 1.,
            },
        ));
        sketch.constraints.push((
            id(50 + n),
            Constraint::Radius {
                entity: id(30 + n),
                value: 1.,
            },
        ));
    }
    f.step(data, 1, ModelingOperation::Sketch(sketch));
    let (step, _) = read(&f, doc, id(1));
    let fields = step["dimensions"].as_array().unwrap();
    assert_eq!(step["dimension_count"], 13);
    assert_eq!(fields.len(), 12);
    assert_eq!(fields[11]["dimension"], json!(id(61)));
    assert_eq!(fields[11]["value"], 2.);
    assert_eq!(fields[11]["diameter"], true);
}
