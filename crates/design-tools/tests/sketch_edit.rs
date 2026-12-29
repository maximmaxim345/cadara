#![cfg(not(target_arch = "wasm32"))]

use design_tools::commands as wire;
use design_tools::part_edit;
use design_tools::sketch_edit;

use modeling_module::{
    operation::{
        sketch::{Sketch, SketchConstraint},
        ModelingOperation,
    },
    persistent_data::PersistentData,
    ModelingModule,
};
use project::{Change, ChangeBuilder, Project};
use serde_json::json;
use uuid::Uuid;

fn profile(part: &PersistentData) -> &Sketch {
    let ModelingOperation::Sketch(s) = &part.steps()[0].operation else {
        panic!()
    };
    s
}

fn fixture(mut project: Project) {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let data = view.documents().next().unwrap().primary();
    let read = |project: &Project| {
        project
            .create_view(&reg)
            .unwrap()
            .open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .persistent
            .clone()
    };
    let original = read(&project);
    let sketch = original.steps()[0].id;
    let width = profile(&original)
        .constraints
        .iter()
        .find(|(_, c)| matches!(c,SketchConstraint::Distance{value,..} if (*value-40.0).abs()<1e-6))
        .unwrap()
        .0;
    let inspect = sketch_edit::inspect(&original, &original.build(), sketch, 0).unwrap();
    assert_eq!(inspect["solver"]["state"], "fully_constrained");
    let automatic = profile(&original).automatic[0].0;
    let keep = wire::sketch_edit::Edit::Keep {
        sketch: wire::sketch_edit::Target::Id(sketch),
        constraint: wire::sketch_edit::Target::Id(automatic),
    };
    let (writes, kept, _) =
        sketch_edit::plan(&original, &original.build(), &keep, Uuid::new_v4()).unwrap();
    let mut retained = original.clone();
    for tx in writes {
        retained.apply(tx);
    }
    assert_eq!(kept, automatic);
    assert!(!profile(&retained).is_automatic(automatic));
    assert_eq!(
        profile(&retained).constraints,
        profile(&original).constraints
    );
    let plan = |part: &PersistentData, value: f64| {
        let edit=serde_json::from_value(json!({"action":"dimension","sketch":sketch,"constraint":width,"unit":"mm","value":value})).unwrap();
        sketch_edit::plan(part, &part.build(), &edit, Uuid::from_u128(123_456))
    };
    let volume = |part: &PersistentData, expected: f64| {
        let model = part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert!((model.shape.volume() - expected).abs() < 1e-6);
    };
    volume(&original, 6000.);
    let (writes, changed, report) = plan(&original, 48.).unwrap();
    assert_eq!(changed, width);
    assert_eq!(report["solver"]["dof"], 0);
    assert_eq!(writes, plan(&original, 48.).unwrap().0);
    let mut cb = ChangeBuilder::from(&view);
    for tx in writes {
        cb.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project.apply_changes(cb, &reg).unwrap();
    let updated = read(&project);
    volume(&updated, 3360.);
    let old = profile(&original);
    let new = profile(&updated);
    assert_eq!(old.entities, new.entities);
    assert_eq!(old.automatic, new.automatic);
    assert_eq!(old.constraints.len(), 7);
    assert!(old
        .points
        .iter()
        .map(|(i, _)| i)
        .eq(new.points.iter().map(|(i, _)| i)));
    assert!(old
        .constraints
        .iter()
        .map(|(i, _)| i)
        .eq(new.constraints.iter().map(|(i, _)| i)));
    assert_eq!(&original.steps()[1..], &updated.steps()[1..]);
    let rejected = plan(&updated, 60.).unwrap_err();
    assert!(
        matches!(rejected, design_tools::PlanError::Design(_)),
        "{rejected}"
    );
    assert_eq!(read(&project), updated);
    project.undo();
    assert_eq!(read(&project), original);
    project.redo();
    assert_eq!(read(&project), updated);
    let reopened = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(read(&reopened), updated);
    volume(&read(&reopened), 3360.);
}

use modeling_module::{
    operation::sketch::{DistanceAxis, Point2D, SketchEntity, SketchPoint, ORIGIN},
    persistent_data::ModelingTransaction as Tx,
};
use module::DataSection;
use serde_json::Value;

#[test]
fn existing_diagonal_held_while_width_changes() {
    // Same construction as the desktop fixture: an automatic origin snap,
    // horizontal and vertical sides, a 50 mm diagonal and a 40 mm width.
    let uid = Uuid::from_u128;
    let mut s = Sketch::default();
    for (i, (x, y)) in [(0., 0.), (40., 0.), (40., 30.), (0., 30.)]
        .into_iter()
        .enumerate()
    {
        let i = i as u128;
        s.points.push((
            uid(10 + i),
            SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        ));
        let line = uid(20 + i);
        s.entities.push((
            line,
            SketchEntity::Line {
                start: uid(10 + i),
                end: uid(10 + (i + 1) % 4),
            },
        ));
        s.constraints.push((
            uid(30 + i),
            if i.is_multiple_of(2) {
                SketchConstraint::Horizontal { line }
            } else {
                SketchConstraint::Vertical { line }
            },
        ));
    }
    s.constraints.push((
        uid(34),
        SketchConstraint::Coincident {
            a: uid(10),
            b: ORIGIN,
        },
    ));
    s.automatic.push((uid(34), uid(10)));
    for (i, b, value) in [(35, 11, 40.), (36, 12, 50.)] {
        s.constraints.push((
            uid(i),
            SketchConstraint::Distance {
                a: uid(10),
                b: uid(b),
                value,
                axis: DistanceAxis::Aligned,
            },
        ));
    }
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let data = view
        .create_document::<ModelingModule>(&mut changes, "/Block".try_into().unwrap())
        .primary;
    let mut part = PersistentData::default();
    let tx = Tx::Create(modeling_module::persistent_data::Create {
        id: uid(1),
        name: "Rectangle".into(),
        operation: ModelingOperation::Sketch(s),
        folder: None,
        part_number: None,
        joins_touching: true,
        before: None,
    });
    part.apply(tx.clone());
    changes.push(Change::new_transaction::<ModelingModule>(data, tx));
    let extrude = serde_json::from_value(
        json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Block","sketch":uid(1)}),
    )
    .unwrap();
    for tx in part_edit::plan(&part, &part.build(), &extrude, uid(2))
        .unwrap()
        .0
    {
        changes.push(Change::new_transaction::<ModelingModule>(data, tx));
    }
    project.apply_changes(changes, &reg).unwrap();
    fixture(project);
}

#[derive(Default)]
struct Part {
    part: PersistentData,
    ids: std::collections::BTreeMap<String, Uuid>,
}

impl Part {
    fn apply(&mut self, alias: &str, plan: (Vec<Tx>, Uuid, Value)) -> Uuid {
        let (writes, id, _) = plan;
        for tx in writes {
            self.part.apply(tx);
        }
        self.ids.insert(alias.into(), id);
        id
    }
    fn sketch(&mut self, alias: &str, args: Value) -> Uuid {
        let mut e: wire::sketch_edit::Edit = serde_json::from_value(args).unwrap();
        assert!(e.valid());
        assert!(e.resolve(|name| self.ids.get(name).copied()));
        let seed = Uuid::new_v5(&Uuid::NAMESPACE_OID, alias.as_bytes());
        let plan = sketch_edit::plan(&self.part, &self.part.build(), &e, seed)
            .unwrap_or_else(|e| panic!("{alias}: {e}"));
        assert_eq!(
            sketch_edit::plan(&self.part, &self.part.build(), &e, seed)
                .unwrap()
                .0,
            plan.0
        );
        self.apply(alias, plan)
    }
    fn feature(&mut self, alias: &str, args: Value) -> Uuid {
        let mut e: wire::part_edit::Edit = serde_json::from_value(args).unwrap();
        assert!(e.valid());
        assert!(e.resolve(|name| self.ids.get(name).copied()));
        let seed = Uuid::new_v5(&Uuid::NAMESPACE_OID, alias.as_bytes());
        let plan = part_edit::plan(&self.part, &self.part.build(), &e, seed)
            .unwrap_or_else(|e| panic!("{alias}: {e}"));
        self.apply(alias, plan)
    }
    fn volume(&self, v: f64) {
        let model = self.part.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        assert!(
            (model.shape.volume() - v).abs() < 1e-5,
            "{}",
            model.shape.volume()
        );
    }
    fn rectangle(&mut self) -> Uuid {
        let sketch = self.sketch(
            "profile",
            json!({"action":"create","name":"Base","plane":"xy"}),
        );
        for (p, xy) in [
            ("a", [0, 0]),
            ("b", [40, 0]),
            ("c", [40, 20]),
            ("d", [0, 20]),
        ] {
            self.sketch(
                p,
                json!({"action":"point","sketch":sketch,"xy_mm":xy,"fixed":p=="a"}),
            );
        }
        for (start, end, kind) in [
            ("a", "b", "horizontal"),
            ("b", "c", "vertical"),
            ("c", "d", "horizontal"),
            ("d", "a", "vertical"),
        ] {
            let line=self.sketch(&format!("{start}{end}"),json!({"action":"line","sketch":{"ref":"profile"},"start":{"ref":start},"end":{"ref":end}}));
            self.sketch(
                &format!("dir_{start}"),
                json!({"action":"constrain","sketch":sketch,"relation":{"kind":kind,"line":line}}),
            );
        }
        for (name, b, distance) in [("w", "b", 40.), ("h", "d", 20.)] {
            self.sketch(name,json!({"action":"constrain","sketch":sketch,"relation":{"kind":"distance","a":{"ref":"a"},"b":{"ref":b},"axis":"aligned","distance_mm":distance}}));
        }
        self.feature("solid",json!({"action":"extrude","mode":"new_body","depth_mm":5,"name":"Block","sketch":{"ref":"profile"}}));
        sketch
    }
}

#[test]
fn create_profile_then_revise_formula_and_dependent_steps() {
    let mut p = Part::default();
    let sketch = p.rectangle();
    p.volume(4000.);
    let width = p.feature(
        "width",
        json!({"action":"add_parameter","name":"width","expression":"4 cm"}),
    );
    let dimension=p.sketch("linked",json!({"action":"expression","sketch":sketch,"constraint":{"ref":"w"},"unit":"mm","expression":"width + 2 mm"}));
    p.volume(4200.);
    let read = sketch_edit::inspect(&p.part, &p.part.build(), sketch, 0).unwrap();
    let row = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(dimension))
        .unwrap();
    assert_eq!(row["expression"], "width + 2 mm");
    assert_eq!(row["value"], 42.);
    let replace = serde_json::from_value(
        json!({"action":"dimension","sketch":sketch,"constraint":dimension,"unit":"mm","value":35}),
    )
    .unwrap();
    assert!(sketch_edit::plan(&p.part, &p.part.build(), &replace, Uuid::new_v4()).is_err());
    p.feature(
        "new_width",
        json!({"action":"edit_parameter","parameter":width,"expression":"43 mm"}),
    );
    p.volume(4500.);
    p.feature(
        "rename",
        json!({"action":"rename_parameter","parameter":width,"name":"span"}),
    );
    p.volume(4500.);
    p.feature(
        "depth",
        json!({"action":"number","step":{"ref":"solid"},"field":"depth","unit":"mm","value":10.}),
    );
    p.volume(9000.);
    p.feature("hole",json!({"action":"through_hole","name":"Clearance","plane":"xy","centers_mm":[[10,10]],"diameter_mm":2.}));
    p.volume(10.0_f64.mul_add(-std::f64::consts::PI, 9000.));
    p.feature(
        "suppressed",
        json!({"action":"suppress","step":{"ref":"hole"},"suppressed":true}),
    );
    p.volume(9000.);
    p.feature("delete", json!({"action":"remove","step":{"ref":"hole"}}));
    assert_eq!(p.part.steps().len(), 2);
    p.feature(
        "remove_width",
        json!({"action":"remove_parameter","parameter":width}),
    );
    assert!(p.part.parameters().is_empty());
    p.volume(9000.);
}

#[test]
fn open_sketch_pagination_and_strict_inputs() {
    let mut p = Part::default();
    let s = p.sketch(
        "s",
        json!({"action":"create","name":"Layout","plane":"xz","offset_mm":5}),
    );
    for i in 0..34 {
        p.sketch(
            &format!("pt_{i}"),
            json!({"action":"point","sketch":s,"xy_mm":[i,2]}),
        );
    }
    let model = p.part.build();
    let first = sketch_edit::inspect(&p.part, &model, s, 0).unwrap();
    assert_eq!(first["solver"]["state"], "under_constrained");
    assert_eq!(first["solver"]["dof"], 68);
    assert_eq!(first["next_offset"], 32);
    let last = sketch_edit::inspect(&p.part, &model, s, 32).unwrap();
    assert_eq!(last["items"].as_array().unwrap().len(), 2);
    assert_eq!(last["frame"]["origin_mm"], json!([0., -5., 0.]));
    let wrong =
        serde_json::from_value(json!({"action":"line","sketch":s,"start":s,"end":p.ids["pt_1"]}))
            .unwrap();
    assert!(sketch_edit::plan(&p.part, &model, &wrong, Uuid::new_v4()).is_err());
    assert!(serde_json::from_value::<wire::sketch_edit::Edit>(
        json!({"action":"point","sketch":s,"xy_mm":[0,0],"path":"bad"})
    )
    .is_err());
    let mut missing: wire::sketch_edit::Edit =
        serde_json::from_value(json!({"action":"point","sketch":{"ref":"missing"},"xy_mm":[0,0]}))
            .unwrap();
    assert!(!missing.resolve(|_| None));
}

#[test]
fn circular_profile_reads_displayed_diameter_and_rebuilds() {
    let mut p = Part::default();
    let sketch = p.sketch(
        "boss",
        json!({"action":"create","name":"Boss","plane":"xy"}),
    );
    p.sketch(
        "center",
        json!({"action":"point","sketch":{"ref":"boss"},"xy_mm":[55,10],"fixed":true}),
    );
    let circle = p.sketch(
        "rim",
        json!({"action":"circle","sketch":{"ref":"boss"},"center":{"ref":"center"},"radius_mm":5}),
    );
    p.feature("boss_solid",json!({"action":"extrude","mode":"new_body","depth_mm":4,"name":"Boss","sketch":{"ref":"boss"}}));
    p.volume(100. * std::f64::consts::PI);
    let read = sketch_edit::inspect(&p.part, &p.part.build(), sketch, 0).unwrap();
    assert_eq!(read["solver"]["state"], "under_constrained");
    let dimension=p.sketch("radius",json!({"action":"constrain","sketch":sketch,"relation":{"kind":"radius","entity":circle,"radius_mm":5}}));
    let read = sketch_edit::inspect(&p.part, &p.part.build(), sketch, 0).unwrap();
    let row = read["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(dimension))
        .unwrap();
    assert_eq!(row["value"], 10.);
    assert_eq!(row["diameter"], true);
    p.sketch("diameter",json!({"action":"dimension","sketch":sketch,"constraint":dimension,"unit":"mm","value":12.}));
    p.volume(144. * std::f64::consts::PI);
}

#[test]
fn expressions_follow_parameter_renames_and_preserve_units() {
    let mut p = Part::default();
    let sketch = p.rectangle();
    let solid = p.ids["solid"];
    let height = p.feature(
        "height",
        json!({"action":"add_parameter","name":"height","expression":"12 mm"}),
    );
    p.feature("link",json!({"action":"expression","step":solid,"field":"depth","unit":"mm","expression":"height"}));
    p.volume(9600.);
    let allowance = p.feature(
        "clearance",
        json!({"action":"add_parameter","name":"clearance","expression":"2 mm"}),
    );
    p.feature(
        "update",
        json!({"action":"edit_parameter","parameter":allowance,"expression":"3 mm"}),
    );
    p.feature(
        "rename",
        json!({"action":"rename_parameter","parameter":allowance,"name":"allowance"}),
    );
    p.feature("adjust",json!({"action":"expression","step":solid,"field":"depth","unit":"mm","expression":"height + allowance"}));
    p.volume(12000.);
    for invalid in [
        json!({"action":"edit_parameter","parameter":height,"expression":"2 deg"}),
        json!({"action":"edit_parameter","parameter":height,"expression":"height + 1 mm"}),
        json!({"action":"add_parameter","name":"allowance","expression":"3 mm"}),
        json!({"action":"rename_parameter","parameter":height,"name":"allowance"}),
        json!({"action":"number","step":solid,"field":"depth","unit":"mm","value":5}),
        json!({"action":"number","step":solid,"field":"depth","unit":"deg","value":5,"replace_expression":true}),
        json!({"action":"number","step":sketch,"field":"depth","unit":"mm","value":5}),
        json!({"action":"reorder","step":solid,"before":sketch}),
        json!({"action":"group","steps":[solid,sketch],"name":"Reverse"}),
    ] {
        let e = serde_json::from_value(invalid.clone()).unwrap();
        assert!(
            part_edit::plan(&p.part, &p.part.build(), &e, Uuid::new_v4()).is_err(),
            "{invalid}"
        );
    }
    p.feature(
        "remove",
        json!({"action":"remove_parameter","parameter":allowance}),
    );
    p.volume(12000.);
    p.feature("explicit",json!({"action":"number","step":solid,"field":"depth","unit":"mm","value":12,"replace_expression":true}));
    p.volume(9600.);
    let folder = p.feature(
        "folder",
        json!({"action":"group","name":"Steps","steps":[sketch,solid]}),
    );
    assert_eq!(p.part.folder(folder).unwrap().steps, vec![sketch, solid]);
    p.feature(
        "renamed",
        json!({"action":"rename_folder","folder":folder,"name":"Body"}),
    );
    assert_eq!(p.part.folder(folder).unwrap().name, "Body");
    p.feature("ungroup", json!({"action":"ungroup","folder":folder}));
    assert!(p.part.folder(folder).is_none());
    p.volume(9600.);
}

#[test]
fn points_use_the_inspected_origin_and_axes_as_constraint_references() {
    let mut p = Part::default();
    let sketch = p.sketch("s", json!({"action":"create","plane":"xz","name":"Layout"}));
    let frame = sketch_edit::inspect(&p.part, &p.part.build(), sketch, 0).unwrap();
    let a = p.sketch("a", json!({"action":"point","sketch":sketch,"xy_mm":[6,3]}));
    let b = p.sketch("b", json!({"action":"point","sketch":sketch,"xy_mm":[0,8]}));
    for (name, relation) in [
        (
            "width",
            json!({"kind":"distance","a":frame["origin"],"b":a,"axis":"horizontal","distance_mm":6}),
        ),
        (
            "height",
            json!({"kind":"point_line_distance","point":a,"line":frame["x_axis"],"distance_mm":3}),
        ),
        (
            "place",
            json!({"kind":"point_on_entity","point":b,"entity":frame["y_axis"]}),
        ),
    ] {
        p.sketch(
            name,
            json!({"action":"constrain","sketch":sketch,"relation":relation}),
        );
    }
    p.sketch("resize",json!({"action":"dimension","sketch":sketch,"constraint":{"ref":"height"},"value":5,"unit":"mm"}));
    let model = p.part.build();
    assert!(model.errors.is_empty());
    let resolved = &model.sketches[0].1;
    assert!(
        resolved
            .point_position(a)
            .unwrap()
            .distance(Point2D::new(6., 5.))
            < 1e-6
    );
    assert_eq!(resolved.points.len(), 2);
    assert!(resolved.entities.is_empty());
    let read = sketch_edit::inspect(&p.part, &model, sketch, 0).unwrap();
    assert_eq!(read["solver"]["dof"], 1);
    assert_eq!(read["diagnostics"]["free_points"]["ids"], json!([b]));
}

fn free_line() -> (Part, Uuid, Uuid, Uuid) {
    let mut p = Part::default();
    let sketch = p.sketch("s", json!({"action":"create","plane":"xy","name":"Layout"}));
    let a = p.sketch(
        "a",
        json!({"action":"point","sketch":sketch,"xy_mm":[-5,0]}),
    );
    let b = p.sketch("b", json!({"action":"point","sketch":sketch,"xy_mm":[5,0]}));
    let line = p.sketch(
        "line",
        json!({"action":"line","sketch":sketch,"start":a,"end":b}),
    );
    (p, sketch, line, a)
}

#[test]
fn an_axis_can_set_a_lines_direction_or_position_and_the_origin_can_center_it() {
    use modeling_module::operation::sketch::{X_AXIS, Y_AXIS};
    let (p, sketch, line, _) = free_line();
    let model = p.part.build();
    for (relation, dof) in [
        (json!({"kind":"parallel","a":X_AXIS,"b":line}), 3),
        (json!({"kind":"perpendicular","a":line,"b":Y_AXIS}), 3),
        (json!({"kind":"collinear","a":line,"b":X_AXIS}), 2),
        (
            json!({"kind":"angle","a":line,"b":Y_AXIS,"angle_deg":90,"reversed":false}),
            3,
        ),
        (json!({"kind":"midpoint","point":ORIGIN,"line":line}), 2),
        (
            json!({"kind":"point_on_entity","point":ORIGIN,"entity":line}),
            3,
        ),
    ] {
        let edit = serde_json::from_value(
            json!({"action":"constrain","sketch":sketch,"relation":relation}),
        )
        .unwrap();
        let (_, _, report) = sketch_edit::plan(&p.part, &model, &edit, Uuid::new_v4())
            .unwrap_or_else(|e| panic!("{relation}: {e}"));
        assert_eq!(report["solver"]["dof"], dof, "{relation}");
    }
}

#[test]
fn the_frame_cannot_be_edited_or_used_as_finite_geometry() {
    use modeling_module::operation::sketch::{axis_ends, X_AXIS, Y_AXIS};
    let (p, sketch, line, point) = free_line();
    let model = p.part.build();
    let reject = |args: Value, seed| {
        let edit = serde_json::from_value(args.clone()).unwrap();
        assert!(
            sketch_edit::plan(&p.part, &model, &edit, seed).is_err(),
            "{args}"
        );
    };
    let hidden = axis_ends()[0].0;
    for relation in [
        json!({"kind":"fix","geometry":ORIGIN}),
        json!({"kind":"fix","geometry":X_AXIS}),
        json!({"kind":"equal_length","a":X_AXIS,"b":line}),
        json!({"kind":"midpoint","point":point,"line":Y_AXIS}),
        json!({"kind":"parallel","a":X_AXIS,"b":Y_AXIS}),
        json!({"kind":"point_on_entity","point":ORIGIN,"entity":X_AXIS}),
        json!({"kind":"coincident","a":X_AXIS,"b":point}),
        json!({"kind":"coincident","a":hidden,"b":point}),
        json!({"kind":"coincident","a":Uuid::new_v4(),"b":point}),
        json!({"kind":"parallel","a":ORIGIN,"b":line}),
    ] {
        reject(
            json!({"action":"constrain","sketch":sketch,"relation":relation}),
            Uuid::new_v4(),
        );
    }
    for args in [
        json!({"action":"line","sketch":sketch,"start":ORIGIN,"end":point}),
        json!({"action":"construction","sketch":sketch,"entity":X_AXIS,"construction":true}),
        json!({"action":"trim","sketch":sketch,"entity":Y_AXIS,"at_mm":[0,1]}),
        json!({"action":"extend","sketch":sketch,"entity":line,"endpoint":ORIGIN}),
    ] {
        reject(args, Uuid::new_v4());
    }
    for reserved in [ORIGIN, X_AXIS, Y_AXIS, hidden] {
        reject(
            json!({"action":"point","sketch":sketch,"xy_mm":[1,2]}),
            reserved,
        );
    }
}
