//! The commands on one sketch of a Part.
use super::{json, part, sketch_modify, smuggle::Named, Bench, Uuid, Value};
use desktop_mcp::policy::sketch_edit::Edit;
use modeling_module::{
    operation::{
        sketch::{
            Plane, Point2D, Sketch, SketchChange as S, SketchConstraint, SketchEntity, SketchPlane,
            SketchPoint, ORIGIN,
        },
        sketch_fillet::{CornerShape, SketchFillet},
        sketch_pattern::{PatternKind, SketchPattern},
        sketch_polygon::{PolygonFit, SketchPolygon},
        sketch_text::TextChange,
        ModelingChange, ModelingOperation,
    },
    persistent_data::{ModelingTransaction as Tx, PersistentData},
};

pub const SMUGGLED: &[&str] = &[
    "a repeated edit",
    "a missing point",
    "a new point",
    "a new curve",
    "a new relation",
    "a new pattern",
    "a new polygon",
    "a new fillet",
    "a deleted point",
    "a deleted curve",
    "a deleted relation",
    "a deleted pattern",
    "a deleted polygon",
    "a deleted fillet",
    "a released fillet",
    "a changed fillet",
    "another text",
    "a fixed point",
    "a construction curve",
    "a reference dimension",
    "a face as plane",
    "another plane",
    "another offset",
    "a closed spline",
    "a broken polygon",
    "a kept size",
];

/// Writes in the sketch of the command that this command does not make.
pub fn extras(part: &PersistentData, edit: &Edit, named: &Named) -> Vec<(&'static str, Tx)> {
    let own = part.steps().iter().find(|step| !named.none_of(step.id));
    let Some(step) = own else {
        // Only a new sketch names none.
        return Vec::new();
    };
    let ModelingOperation::Sketch(sketch) = &step.operation else {
        panic!("{edit:?} is about a sketch");
    };
    let new = Uuid::new_v4();
    let mut changes = vec![
        (
            "a missing point",
            S::MovePoint {
                id: new,
                pos: Point2D::new(1., 2.),
            },
        ),
        (
            "a new point",
            S::AddPoint {
                id: new,
                point: SketchPoint {
                    pos: Point2D::new(1., 2.),
                    fixed: false,
                },
            },
        ),
        (
            "a new curve",
            S::AddEntity {
                id: new,
                entity: SketchEntity::Circle {
                    center: ORIGIN,
                    radius: 1.,
                },
            },
        ),
        (
            "a new relation",
            S::AddConstraint {
                id: new,
                constraint: SketchConstraint::Fix { geometry: ORIGIN },
            },
        ),
        (
            "a new pattern",
            S::SetPattern {
                id: new,
                pattern: SketchPattern {
                    sources: Vec::new(),
                    kind: PatternKind::Mirror { axis: ORIGIN },
                    mixed_ids: true,
                },
            },
        ),
        (
            "a new polygon",
            S::SetPolygon {
                id: new,
                polygon: SketchPolygon {
                    center: ORIGIN,
                    sides: 3,
                    fit: PolygonFit::Inscribed,
                },
            },
        ),
        (
            "a new fillet",
            S::SetFillet {
                id: new,
                fillet: SketchFillet {
                    shape: CornerShape::Fillet,
                    corners: Vec::new(),
                },
            },
        ),
        ("a deleted pattern", S::DeletePattern { id: new }),
        ("a broken polygon", S::BreakPolygon { id: new }),
        (
            "a closed spline",
            S::SetSplineClosed {
                entity: new,
                closed: true,
            },
        ),
        ("a kept size", S::KeepSize),
        (
            "a face as plane",
            S::SetPlane(SketchPlane::World(Plane::YZ)),
        ),
    ];
    if !matches!(edit, Edit::Plane { .. }) {
        changes.push(("another plane", S::SetBase(SketchPlane::World(Plane::YZ))));
    }
    if !matches!(edit, Edit::Offset { .. }) {
        changes.push(("another offset", S::SetOffset(3.)));
    }
    changes.extend(on_others(sketch, edit, named));
    let changes = changes.into_iter();
    changes
        .map(|(what, change)| {
            let change = ModelingChange::Sketch(change);
            (
                what,
                Tx::Edit {
                    step_id: step.id,
                    change,
                },
            )
        })
        .collect()
}

/// What happens to geometry the command does not name. A trim may take any of
/// it apart and a move can break any relation, which is why the host plans
/// them again.
fn on_others(sketch: &Sketch, edit: &Edit, named: &Named) -> Vec<(&'static str, S)> {
    fn other<T>(items: &[(Uuid, T)], named: &Named) -> Option<Uuid> {
        let mut ids = items.iter().map(|(id, _)| *id);
        ids.find(|id| named.none_of(*id))
    }
    let trims = matches!(edit, Edit::Trim { .. });
    let moves = matches!(edit, Edit::Transform { copy: false, .. });
    let mut changes = Vec::new();
    if let Some(id) = other(&sketch.points, named) {
        changes.push(("a fixed point", S::SetPointFixed { id, fixed: true }));
        if !trims {
            changes.push(("a deleted point", S::DeletePoint { id }));
        }
    }
    if let Some(id) = other(&sketch.entities, named).filter(|_| !trims) {
        changes.push(("a deleted curve", S::DeleteEntity { id }));
        changes.push((
            "a construction curve",
            S::SetConstruction {
                id,
                construction: true,
            },
        ));
    }
    if let Some(id) = other(&sketch.constraints, named) {
        changes.push(("a reference dimension", S::SetDriven { id, driven: true }));
        // An extended end can lose what held it.
        if !trims && !moves && !matches!(edit, Edit::Extend { .. }) {
            changes.push(("a deleted relation", S::DeleteConstraint { id }));
        }
    }
    if let Some(id) = other(&sketch.patterns, named) {
        changes.push(("a deleted pattern", S::DeletePattern { id }));
    }
    if let Some(id) = other(&sketch.polygons, named).filter(|_| !trims) {
        changes.push(("a deleted polygon", S::DeletePolygon { id }));
    }
    let mut fillets = sketch.fillets.iter();
    if let Some((id, fillet)) = fillets.find(|(id, _)| named.none_of(*id)) {
        let id = *id;
        changes.push(("a deleted fillet", S::DeleteFillet { id }));
        changes.push(("a released fillet", S::ReleaseFillet { id }));
        // A moved source of a pattern can take a corner on its copies along.
        if !moves || sketch.patterns.is_empty() {
            let mut fillet = fillet.clone();
            fillet.corners.clear();
            changes.push(("a changed fillet", S::SetFillet { id, fillet }));
        }
    }
    let mut curves = sketch.entities.iter();
    let text = curves.find(|(_, entity)| matches!(entity, SketchEntity::Text(_)));
    if let Some((entity, _)) = text {
        changes.push((
            "another text",
            S::SetText {
                entity: *entity,
                change: TextChange::Content("Smuggled".into()),
            },
        ));
    }
    changes
}

pub fn run(inside: bool) -> Bench {
    let (mut bench, doc, _) = part::fixture(inside);
    let b = &mut bench;
    let sketch = b.run(
        "sketch_edit",
        doc,
        json!({"action":"create","name":"Drawn","plane":"xy"}),
    );
    let mut run = |mut edit: Value| {
        edit["sketch"] = json!(sketch);
        let id = b.run("sketch_edit", doc, edit);
        (id, b.report.clone())
    };
    let mut points = |at: &[[f64; 2]]| -> Vec<Uuid> {
        let at = at.iter();
        at.map(|at| run(json!({"action":"point","xy_mm":at})).0)
            .collect()
    };
    let corner = points(&[[10., 10.], [30., 10.], [30., 25.]]);
    let round = points(&[[50., 50.], [70., 50.], [75., 50.], [70., 55.]]);
    let oval = points(&[[90., 50.], [98., 50.]]);
    let bent = points(&[[10., 70.], [20., 80.], [30., 70.]]);
    let cut = points(&[[100., 100.], [140., 100.], [120., 90.], [120., 110.]]);
    let short = points(&[[150., 100.], [160., 100.], [170., 90.], [170., 110.]]);

    let mut line = |a: Uuid, b: Uuid| run(json!({"action":"line","start":a,"end":b})).0;
    let base = line(corner[0], corner[1]);
    let side = line(corner[1], corner[2]);
    let trimmed = line(cut[0], cut[1]);
    line(cut[2], cut[3]);
    let extended = line(short[0], short[1]);
    line(short[2], short[3]);
    let (upright, _) =
        run(json!({"action":"constrain","relation":{"kind":"vertical","line":side}}));
    run(json!({"action":"constrain","relation":{"kind":"horizontal","line":base}}));
    // The first length gives the whole sketch its size.
    let (length, _) = run(json!({"action":"constrain","relation":{
        "kind":"distance","a":corner[0],"b":corner[1],"axis":"aligned","distance_mm":20}}));
    run(json!({"action":"dimension","constraint":length,"value":25,"unit":"mm"}));
    run(json!({"action":"expression","constraint":length,"expression":"2 * 12 mm","unit":"mm"}));
    run(json!({"action":"place_dimension","constraint":length,"along_mm":1,"across_mm":2}));
    run(json!({"action":"remove_constraint","constraint":upright}));

    let (circle, _) = run(json!({"action":"circle","center":round[0],"radius_mm":5}));
    run(json!({"action":"construction","entity":circle,"construction":true}));
    run(json!({"action":"arc","center":round[1],"start":round[2],"end":round[3]}));
    run(json!({"action":"ellipse","center":oval[0],"major":oval[1],"minor_mm":3}));
    run(json!({"action":"spline","through":bent}));
    run(json!({"action":"move_point","point":bent[1],"xy_mm":[21,83]}));
    let (held, _) = run(json!({"action":"point","xy_mm":[200,200],"fixed":true}));
    run(json!({"action":"release_fix","geometry":held}));

    run(
        json!({"action":"rectangle","anchor":"center","xy_mm":[220,20],"width_mm":10,"height_mm":"8 mm"}),
    );
    let (_, hub) = run(json!({"action":"round_profile","x_mm":0,"y_mm":-40,"radius_mm":3}));
    run(json!({"action":"keep","constraint":hub["x_constraint"]}));
    run(json!({"action":"set_coordinate","constraint":hub["y_constraint"],"offset_mm":-50}));
    run(
        json!({"action":"regular_polygon","x_mm":60,"y_mm":-40,"radius_mm":6,"sides":6,"fit":"inscribed"}),
    );
    run(json!({"action":"slot","x_mm":100,"y_mm":-40,"spacing_mm":12,"width_mm":4}));

    run(json!({"action":"trim","entity":trimmed,"at_mm":[135,100]}));
    run(json!({"action":"extend","entity":extended,"endpoint":short[1]}));
    run(json!({"action":"plane","plane":"xz"}));
    run(json!({"action":"offset","offset_mm":5}));
    sketch_modify::run(b, doc);
    bench
}
