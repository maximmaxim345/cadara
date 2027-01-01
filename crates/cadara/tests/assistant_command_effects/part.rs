//! The commands on the steps, folders and parameters of a Part.
use super::{
    common::Fixture,
    json,
    smuggle::{Extra, Named},
    Bench, Change, DataId, DocumentId, Operation, ProjectView, SubshapeKind, Uuid, Value,
};
use assembly_module::{
    assembly::{AssemblyTransaction as Assembly, InlinePart},
    AssemblyModule,
};
use modeling_module::{
    body::BodyId,
    expression::{Expression, LengthUnit, Parameter, Units},
    flat_pattern::{BendAllowance, KFactor},
    number::{Input, Number},
    operation::{
        datum::DatumChange,
        extrude::{ExtrudeChange, ExtrudeMode},
        reference_image::ReferenceImage,
        shell::Shell,
        sketch::{Plane, Point2D, Sketch, SketchChange, SketchPlane, SketchPoint},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{
        Create, Delete, ModelingTransaction as Tx, PersistentData, Rename, RenameBody, Reorder,
        SetBodyMaterial,
    },
    ModelingModule,
};

/// Steps, a folder and a parameter no command names.
const SKETCH: Uuid = Uuid::from_u128(900);
const BAR: Uuid = Uuid::from_u128(901);
const FOLDER: Uuid = Uuid::from_u128(902);
const GUARD: &str = "guard";

pub const SMUGGLED: &[&str] = &[
    "a write to another document",
    "a write to no document",
    "a transaction of another module",
    "a repeated create",
    "a repeated edit",
    "another new step",
    "another deleted step",
    "another renamed step",
    "another suppressed step",
    "another moved step",
    "an edit of another step",
    "a formula of another step",
    "piece marks of another step",
    "a new parameter",
    "another parameter",
    "a renamed parameter",
    "a deleted parameter",
    "other units",
    "a new folder",
    "another renamed folder",
    "another dissolved folder",
    "a moved folder",
    "a body name",
    "a material",
    "a flat pattern",
    "replaced references",
    "a point of another sketch",
    "a deleted curve of another sketch",
    "a new point in another sketch",
    "the plane of another sketch",
    "another new sketch",
    "a formula of another sketch",
    "copies of another sketch",
    "copies of a missing sketch",
    // What the command says itself.
    "another name",
    "another ID for the new step",
    "another feature",
    "a new step in the middle",
    "the opposite switch",
    "another place in the timeline",
    "another folder of steps",
    "another unit",
    "another K factor",
    "a flat pattern of another body",
    "a name of another body",
    "another material",
    "a material of another body",
    "another offset",
];

fn part(view: &ProjectView, data: DataId) -> &PersistentData {
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
}

/// Writes about the guards, which no command here names, and what no command
/// writes at all.
pub fn extras(
    view: &ProjectView,
    data: DataId,
    op: &Operation,
    named: &Named,
    seed: Uuid,
) -> Vec<Extra> {
    let part = part(view, data);
    let guard = |name: &str| part.parameters().iter().find(|p| p.name == name).cloned();
    assert!(named.none_of(BAR) && named.none_of(SKETCH) && named.none_of(FOLDER));
    let step = |id| part.steps().iter().find(|s| s.id == id).unwrap();
    let new = Uuid::new_v4();
    let create = |operation| {
        Tx::Create(Create {
            id: new,
            before: None,
            name: "Smuggled".into(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        })
    };
    let bar = BodyId {
        step: BAR,
        seed: None,
        index: 0,
    };
    let draw = |change| Tx::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(change),
    };
    let derived = Uuid::new_v5(&seed, &1_u32.to_be_bytes());
    let mut extras = vec![
        ("another new step", create(step(BAR).operation.clone())),
        ("another new sketch", create(step(SKETCH).operation.clone())),
        (
            "another deleted step",
            Tx::Delete(Delete {
                id: BAR,
                name: String::new(),
            }),
        ),
        (
            "another renamed step",
            Tx::Rename(Rename {
                id: BAR,
                new_name: "Smuggled".into(),
            }),
        ),
        (
            "another suppressed step",
            Tx::Suppress {
                step_id: BAR,
                suppressed: true,
            },
        ),
        (
            "another moved step",
            Tx::Reorder(Reorder {
                id: BAR,
                before: None,
                folder: None,
            }),
        ),
        (
            "an edit of another step",
            Tx::Edit {
                step_id: BAR,
                change: ModelingChange::Extrude(ExtrudeChange::SetTaper(0.1)),
            },
        ),
        (
            "a formula of another step",
            Tx::SetExpression {
                step_id: BAR,
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new("2 mm", Units::default())),
                settled: None,
            },
        ),
        (
            "piece marks of another step",
            Tx::MarkPieces {
                step_id: BAR,
                marks: Vec::new(),
            },
        ),
        (
            "a new parameter",
            Tx::SetParameter(Parameter::new("smuggled", "1 mm")),
        ),
        ("other units", Tx::SetUnits(Units::default())),
        (
            "a new folder",
            Tx::Group {
                id: new,
                name: "Smuggled".into(),
                steps: vec![BAR],
            },
        ),
        (
            "another renamed folder",
            Tx::RenameFolder {
                id: FOLDER,
                new_name: "Smuggled".into(),
            },
        ),
        (
            "another dissolved folder",
            Tx::Ungroup {
                id: FOLDER,
                name: String::new(),
            },
        ),
        (
            "a moved folder",
            Tx::MoveFolder {
                id: FOLDER,
                before: None,
                steps: vec![SKETCH, BAR],
            },
        ),
        (
            "a body name",
            Tx::RenameBody(RenameBody {
                id: bar.clone(),
                new_name: "Smuggled".into(),
            }),
        ),
        (
            "a material",
            Tx::SetBodyMaterial(SetBodyMaterial {
                id: bar.clone(),
                material: Some(new),
            }),
        ),
        (
            "a flat pattern",
            Tx::SetFlatPattern {
                body: bar,
                pattern: None,
            },
        ),
        (
            "replaced references",
            Tx::ReplaceReferences {
                step_id: BAR,
                replacements: Vec::new(),
            },
        ),
        (
            "a point of another sketch",
            draw(SketchChange::MovePoint {
                id: Uuid::from_u128(90_000),
                pos: Point2D::new(1., 1.),
            }),
        ),
        (
            "a deleted curve of another sketch",
            draw(SketchChange::DeleteEntity {
                id: Uuid::from_u128(90_010),
            }),
        ),
        (
            "a new point in another sketch",
            draw(SketchChange::AddPoint {
                id: derived,
                point: SketchPoint {
                    pos: Point2D::new(0., 0.),
                    fixed: false,
                },
            }),
        ),
        (
            "the plane of another sketch",
            draw(SketchChange::SetBase(SketchPlane::World(Plane::XZ))),
        ),
        (
            "copies of a missing sketch",
            Tx::Edit {
                step_id: new,
                change: ModelingChange::Sketch(SketchChange::SettleCopies),
            },
        ),
        (
            "a formula of another sketch",
            Tx::SetExpression {
                step_id: SKETCH,
                input: Input::SketchOffset,
                expression: None,
                settled: None,
            },
        ),
    ];
    if let Some(guard) = guard(GUARD) {
        extras.extend([
            (
                "another parameter",
                Tx::SetParameter(Parameter {
                    expression: Expression::new("9 mm", Units::default()),
                    ..guard
                }),
            ),
            (
                "a renamed parameter",
                Tx::RenameParameter {
                    from: GUARD.into(),
                    to: "smuggled".into(),
                },
            ),
            (
                "a deleted parameter",
                Tx::DeleteParameter {
                    name: GUARD.into(),
                    value: None,
                    settled: None,
                },
            ),
        ]);
    }
    // Copies in any sketch follow a changed parameter.
    let parameter = matches!(op, Operation::PartEdit { edit, .. }
        if edit.action().name().ends_with("parameter"));
    if !parameter {
        extras.push(("copies of another sketch", draw(SketchChange::SettleCopies)));
    }
    if let Operation::SketchEdit { edit, .. } = op {
        extras.extend(super::sketch::extras(part, edit, named));
    }
    let extras = extras.into_iter();
    extras
        .map(|(what, tx)| (what, Change::new_transaction::<ModelingModule>(data, tx)))
        .collect()
}

/// The writes of a plan with one thing changed that the command itself states.
pub fn tampered(group: &[Change]) -> Vec<(&'static str, usize, Change)> {
    let mut tampered = Vec::new();
    for (index, change) in group.iter().enumerate() {
        let Some((data, tx)) = change.transaction::<ModelingModule>() else {
            continue;
        };
        let mut add = |what, tx| {
            let change = Change::new_transaction::<ModelingModule>(data, tx);
            tampered.push((what, index, change));
        };
        match tx.clone() {
            Tx::Create(c) => {
                let mut other = c.clone();
                other.name.push('2');
                add("another name", Tx::Create(other));
                let mut other = c.clone();
                other.id = Uuid::new_v4();
                add("another ID for the new step", Tx::Create(other));
                let mut other = c.clone();
                other.before = Some(SKETCH);
                add("a new step in the middle", Tx::Create(other));
                let mut other = c.clone();
                other.folder = Some(FOLDER);
                add("a new step in the middle", Tx::Create(other));
                let mut other = c;
                other.operation = match other.operation {
                    ModelingOperation::Sketch(_) => ModelingOperation::Shell(Shell {
                        thickness: 1.,
                        faces: Vec::new(),
                    }),
                    _ => ModelingOperation::Sketch(Sketch::default()),
                };
                add("another feature", Tx::Create(other));
            }
            Tx::Rename(mut r) => {
                r.new_name.push('2');
                add("another name", Tx::Rename(r));
            }
            Tx::RenameFolder { id, mut new_name } => {
                new_name.push('2');
                add("another name", Tx::RenameFolder { id, new_name });
            }
            Tx::Suppress {
                step_id,
                suppressed,
            } => add(
                "the opposite switch",
                Tx::Suppress {
                    step_id,
                    suppressed: !suppressed,
                },
            ),
            Tx::Reorder(r) => {
                let mut other = r.clone();
                other.before = Some(BAR);
                add("another place in the timeline", Tx::Reorder(other));
                let mut other = r;
                other.folder = Some(FOLDER);
                add("another place in the timeline", Tx::Reorder(other));
            }
            Tx::MoveFolder { id, before, steps } => {
                add(
                    "another place in the timeline",
                    Tx::MoveFolder {
                        id,
                        before: Some(BAR),
                        steps: steps.clone(),
                    },
                );
                let mut more = steps;
                more.push(BAR);
                add(
                    "another folder of steps",
                    Tx::MoveFolder {
                        id,
                        before,
                        steps: more,
                    },
                );
            }
            Tx::Group { id, name, steps } => {
                let mut more = steps.clone();
                more.push(BAR);
                add(
                    "another folder of steps",
                    Tx::Group {
                        id,
                        name: name.clone(),
                        steps: more,
                    },
                );
                add(
                    "another name",
                    Tx::Group {
                        id,
                        name: format!("{name}2"),
                        steps,
                    },
                );
            }
            Tx::SetFlatPattern { body, pattern } => {
                let mut other = pattern.clone().unwrap_or_default();
                other.bend = BendAllowance::KFactor(KFactor::new(0.9).unwrap());
                add(
                    "another K factor",
                    Tx::SetFlatPattern {
                        body: body.clone(),
                        pattern: Some(other),
                    },
                );
                add(
                    "a flat pattern of another body",
                    Tx::SetFlatPattern {
                        body: BodyId { step: BAR, ..body },
                        pattern,
                    },
                );
            }
            Tx::RenameBody(rename) => {
                let mut other = rename.clone();
                other.new_name.push('2');
                add("another name", Tx::RenameBody(other));
                let mut other = rename;
                other.id.step = BAR;
                add("a name of another body", Tx::RenameBody(other));
            }
            Tx::SetBodyMaterial(set) => {
                let mut other = set.clone();
                other.material = Some(Uuid::new_v4());
                add("another material", Tx::SetBodyMaterial(other));
                let mut other = set;
                other.id.step = BAR;
                add("a material of another body", Tx::SetBodyMaterial(other));
            }
            Tx::Edit {
                step_id,
                change: ModelingChange::Datum(_),
            } => add(
                "another offset",
                Tx::Edit {
                    step_id,
                    change: ModelingChange::Datum(DatumChange::SetOffset(77.)),
                },
            ),
            Tx::SetUnits(units) => add(
                "another unit",
                Tx::SetUnits(Units {
                    length: LengthUnit::Meter,
                    ..units
                }),
            ),
            _ => {}
        }
    }
    tampered
}

/// A cube beside the guards, which stand far away, in a Part document or, if `inside`, in a part
/// modeled in an Assembly.
pub fn fixture(inside: bool) -> (Bench, DocumentId, DataId) {
    let mut f = Fixture::new();
    f.part(0.);
    let (doc, data) = if inside { inline(&mut f) } else { f.part(5.) };
    f.bar(data, [500., 501.], 900, ExtrudeMode::NewBody);
    f.modeling(data, Tx::SetParameter(Parameter::new(GUARD, "7 mm")));
    f.modeling(
        data,
        Tx::Group {
            id: FOLDER,
            name: "Guards".into(),
            steps: vec![SKETCH, BAR],
        },
    );
    let mut bench = Bench::new(f.project());
    bench.inside = inside.then_some(data);
    (bench, doc, data)
}

/// A part with the cube of a Part document, placed in an Assembly beside another one.
fn inline(f: &mut Fixture) -> (DocumentId, DataId) {
    let (doc, assembly) = f.document::<AssemblyModule>();
    let [beside, data] = [0, 1].map(|_| f.inline_part(doc));
    for (id, part) in [(10, beside), (11, data)] {
        let name = "Inside".into();
        f.change(
            assembly,
            Assembly::AddInlinePart(InlinePart { data: part, name }),
        );
        f.place(assembly, id, part, 0.);
    }
    let around = Parameter::new("around", "4 mm");
    f.change(assembly, Assembly::SetParameter(around));
    let corners = [[5., 0.], [6., 0.], [6., 1.], [5., 1.]];
    for (id, [x, y]) in (100..).zip(corners) {
        let id = Uuid::from_u128(id);
        let pos = Point2D::new(x, y);
        let change = ModelingChange::Sketch(SketchChange::MovePoint { id, pos });
        let step_id = Uuid::from_u128(1);
        f.modeling(data, Tx::Edit { step_id, change });
    }
    (doc, data)
}

/// Moves on to another fixture, keeping what was seen so far.
pub fn next(from: &mut Bench) -> DocumentId {
    let (mut bench, doc, _) = fixture(from.inside.is_some());
    bench.ran = std::mem::take(&mut from.ran);
    bench.refused = std::mem::take(&mut from.refused);
    *from = bench;
    doc
}

/// A sketch with a rectangle around a point of the plane.
fn profile(bench: &mut Bench, doc: DocumentId, offset: f64, at: [f64; 2], size: f64) -> Uuid {
    let sketch = bench.run(
        "sketch_edit",
        doc,
        json!({"action":"create","name":"Profile","plane":"xy","offset_mm":offset}),
    );
    bench.run(
        "sketch_edit",
        doc,
        json!({"action":"rectangle","sketch":sketch,"anchor":"center","xy_mm":at,"width_mm":size,"height_mm":size}),
    );
    sketch
}

fn body(bench: &mut Bench, doc: DocumentId, at: [f64; 2]) -> Uuid {
    let sketch = profile(bench, doc, 0., at, 4.);
    bench.run(
        "part_edit",
        doc,
        json!({"action":"extrude","name":"Block","sketch":sketch,"mode":"new_body","depth_mm":3}),
    )
}

pub fn run(inside: bool) -> Bench {
    let (mut bench, doc, _) = fixture(inside);
    let b = &mut bench;
    let edit = |b: &mut Bench, doc, edit: Value| b.run("part_edit", doc, edit);

    let block = body(b, doc, [20., 20.]);
    let tool = body(b, doc, [21., 21.]);
    edit(
        b,
        doc,
        json!({"action":"combine","name":"Cut","target_step":block,"tool_steps":[tool],"mode":"subtract","keep_tools":false}),
    );
    edit(
        b,
        doc,
        json!({"action":"move","name":"Shift","body_step":block,"translation_mm":[1,0,0]}),
    );
    edit(
        b,
        doc,
        json!({"action":"scale","name":"Grow","body_steps":[block],"factor":2,"center":"origin"}),
    );

    for pattern in [
        json!({"action":"linear_pattern","name":"Row","axis":"x","count":3,"spacing_mm":10}),
        json!({"action":"circular_pattern","name":"Ring","axis":"z","count":3,"angle_deg":180}),
        json!({"action":"mirror","name":"Twin","plane":"yz"}),
    ] {
        let doc = next(b);
        let mut pattern = pattern;
        pattern["step"] = json!(body(b, doc, [20., 20.]));
        pattern["source"] = json!("body");
        edit(b, doc, pattern);
    }

    let doc = next(b);
    let turned = profile(b, doc, 0., [20., 20.], 4.);
    edit(
        b,
        doc,
        json!({"action":"revolve","name":"Bend","sketch":turned,"mode":"new_body","axis":"x","angle_deg":180}),
    );

    let doc = next(b);
    let sections = [
        profile(b, doc, 0., [20., 20.], 4.),
        profile(b, doc, 10., [20., 20.], 2.),
    ];
    edit(
        b,
        doc,
        json!({"action":"loft","name":"Taper","sections":sections,"mode":"new_body"}),
    );

    let doc = next(b);
    let path = b.run(
        "sketch_edit",
        doc,
        json!({"action":"create","name":"Path","plane":"xz"}),
    );
    let ends = [[20., 0.], [20., 15.]].map(|at| {
        b.run(
            "sketch_edit",
            doc,
            json!({"action":"point","sketch":path,"xy_mm":at}),
        )
    });
    let line = b.run(
        "sketch_edit",
        doc,
        json!({"action":"line","sketch":path,"start":ends[0],"end":ends[1]}),
    );
    edit(
        b,
        doc,
        json!({"action":"sweep","name":"Rod","mode":"new_body","path_sketch":path,"path":[line],"profile":{"kind":"round","diameter_mm":2}}),
    );

    let doc = next(b);
    edit(
        b,
        doc,
        json!({"action":"through_hole","name":"Bore","plane":"xy","centers_mm":[[5.5,0.5]],"diameter_mm":0.2}),
    );

    let doc = next(b);
    let top = [5.5, 0.5, 1.];
    let [face] = b.near(doc, [(SubshapeKind::Face, top)]);
    edit(
        b,
        doc,
        json!({"action":"hole","name":"Bore","place":{"kind":"face","face":face,"at_mm":top},
            "shape":{"kind":"round","diameter_mm":0.2},"end":{"kind":"blind","depth_mm":0.3}}),
    );

    faces(b);
    forms(b);
    sheets(b);
    options(b);
    copies(b);

    for (action, kind, picks, size) in [
        ("fillet", SubshapeKind::Edge, "edges", "radius_mm"),
        ("chamfer", SubshapeKind::Edge, "edges", "distance_mm"),
        ("shell", SubshapeKind::Face, "faces", "thickness_mm"),
    ] {
        let doc = next(b);
        let pick = b.pick(doc, &[], kind);
        edit(
            b,
            doc,
            json!({"action":action,"name":"Finish",(picks):[pick],(size):0.1}),
        );
    }

    let doc = next(b);
    let corner = b.pick(doc, &[], SubshapeKind::Vertex);
    edit(
        b,
        doc,
        json!({"action":"datum","name":"Corner","kind":"point","inputs":[{"kind":"pick","pick":corner}]}),
    );
    let guide = edit(
        b,
        doc,
        json!({"action":"datum","name":"Guide","kind":"offset_plane","inputs":[{"kind":"plane","plane":"xy"}],"offset_mm":3}),
    );
    edit(
        b,
        doc,
        json!({"action":"edit_datum","step":guide,"kind":"offset_plane","inputs":[{"kind":"plane","plane":"xz"}],"offset_mm":4}),
    );

    photo(b);

    let doc = next(b);
    let block = body(b, doc, [20., 20.]);
    super::material::first(b, doc);
    super::material::commands(b, doc, block);
    timeline(b, doc, block);
    parameters(b, doc);
    bench
}

/// Places an image with a formula, which only the person brings in.
fn photo(b: &mut Bench) {
    let (mut bench, doc, data) = fixture(b.inside.is_some());
    bench.ran = std::mem::take(&mut b.ran);
    bench.refused = std::mem::take(&mut b.refused);
    *b = bench;
    let step = Uuid::from_u128(910);
    b.write::<ModelingModule>(
        data,
        Tx::Create(Create {
            id: step,
            before: None,
            name: "Photo".into(),
            operation: ModelingOperation::ReferenceImage(ReferenceImage {
                image: project::AttachmentId::of(b"photo"),
                pixels: [400, 200],
                plane: SketchPlane::World(Plane::XY),
                center: [0.; 2],
                rotation_deg: 0.,
                width: 100.,
                flipped: false,
                opacity: 50.,
            }),
            part_number: None,
            joins_touching: true,
            folder: None,
        }),
    );
    b.write::<ModelingModule>(
        data,
        Tx::SetExpression {
            step_id: step,
            input: Input::Number(Number::Width),
            expression: Some(Expression::new("2 * 40 mm", Units::default())),
            settled: None,
        },
    );
    b.run(
        "part_edit",
        doc,
        json!({"action":"edit_reference_image","step":step,"x_mm":3,"rotation_deg":10,"flipped":true,
            "opacity_percent":70,"plane":{"kind":"origin","plane":"xz"}}),
    );
    b.run(
        "part_edit",
        doc,
        json!({"action":"edit_reference_image","step":step,"replace_expression":true,
            "calibrate":{"first_px":[10,20],"second_px":[310,20],"distance_mm":45}}),
    );
}

/// The commands that change picked faces, each on a cube of its own.
fn faces(b: &mut Bench) {
    let (side, top) = ([6., 0.5, 0.5], [5.5, 0.5, 1.]);
    for (at, inputs) in [
        (top, json!({"action":"offset_face","offset_mm":0.2})),
        (
            side,
            json!({"action":"move_face","movement":{"kind":"along","distance_mm":0.2,
                "direction":{"kind":"origin","axis":"x"}}}),
        ),
        (
            side,
            json!({"action":"draft","neutral":{"kind":"origin","plane":"xy"},"angle_deg":5}),
        ),
        (
            top,
            json!({"action":"thicken","mode":"new_body","thickness_mm":0.1}),
        ),
    ] {
        let doc = next(b);
        let mut edit = inputs;
        edit["name"] = json!("Change");
        edit["faces"] = json!(b.near(doc, [(SubshapeKind::Face, at)]));
        b.run("part_edit", doc, edit);
    }

    let doc = next(b);
    let [face] = b.near(doc, [(SubshapeKind::Face, top)]);
    b.run(
        "part_edit",
        doc,
        json!({"action":"hole","name":"Bore","place":{"kind":"face","face":face,"at_mm":top},
            "shape":{"kind":"round","diameter_mm":0.2},"end":{"kind":"through"}}),
    );
    let wall = b.near(doc, [(SubshapeKind::Face, [5.5, 0.5, 0.5])]);
    b.run(
        "part_edit",
        doc,
        json!({"action":"delete_face","name":"Close","faces":wall}),
    );
}

/// A block around a point of the plane.
fn plate(b: &mut Bench, doc: DocumentId, mode: &str, at: [f64; 2], size: [f64; 3]) -> Uuid {
    let sketch = b.run(
        "sketch_edit",
        doc,
        json!({"action":"create","name":"Outline","plane":"xy"}),
    );
    b.run(
        "sketch_edit",
        doc,
        json!({"action":"rectangle","sketch":sketch,"anchor":"center","xy_mm":at,"width_mm":size[0],"height_mm":size[1]}),
    );
    b.run(
        "part_edit",
        doc,
        json!({"action":"extrude","name":"Plate","sketch":sketch,"mode":mode,"depth_mm":size[2]}),
    )
}

/// A plate with a room open at its top.
fn tray(b: &mut Bench, doc: DocumentId, size: [f64; 3], wall: f64) {
    plate(b, doc, "new_body", [20., 20.], size);
    let top = b.near(doc, [(SubshapeKind::Face, [20., 20., size[2]])]);
    b.run(
        "part_edit",
        doc,
        json!({"action":"shell","name":"Room","faces":top,"thickness_mm":wall}),
    );
}

/// A sketch with one line, and the line.
fn stroke(b: &mut Bench, doc: DocumentId, offset: f64, ends: [[f64; 2]; 2]) -> [Uuid; 2] {
    let sketch = b.run(
        "sketch_edit",
        doc,
        json!({"action":"create","name":"Stroke","plane":"xy","offset_mm":offset}),
    );
    let [start, end] = ends.map(|at| {
        b.run(
            "sketch_edit",
            doc,
            json!({"action":"point","sketch":sketch,"xy_mm":at}),
        )
    });
    let line = b.run(
        "sketch_edit",
        doc,
        json!({"action":"line","sketch":sketch,"start":start,"end":end}),
    );
    [sketch, line]
}

/// The commands for steps with a form of their own.
fn forms(b: &mut Bench) {
    let edit = |b: &mut Bench, doc, edit: Value| b.run("part_edit", doc, edit);
    let doc = next(b);
    let block = body(b, doc, [0., 0.]);
    edit(
        b,
        doc,
        json!({"action":"split","name":"Halves","body_steps":[block],"by":{"kind":"origin","plane":"yz"}}),
    );

    let doc = next(b);
    plate(b, doc, "new_body", [25., 1.], [10., 2., 3.]);
    plate(b, doc, "add", [21., 5.], [2., 10., 3.]);
    let [sketch, line] = stroke(b, doc, 1.5, [[24., 7.], [27., 4.]]);
    edit(
        b,
        doc,
        json!({"action":"rib","name":"Web","sketch":sketch,"curve":line,"thickness_mm":1}),
    );

    let doc = next(b);
    edit(
        b,
        doc,
        json!({"action":"coil","name":"Spring","mode":"new_body","axis":{"kind":"origin","axis":"z"},
            "section":{"kind":"circle","diameter_mm":1,"coil_diameter_mm":8},"revolutions":2,
            "rise":{"kind":"pitch","pitch_mm":3}}),
    );

    let doc = next(b);
    plate(b, doc, "new_body", [20., 20.], [20., 20., 10.]);
    let top = [20., 20., 10.];
    let [face] = b.near(doc, [(SubshapeKind::Face, top)]);
    edit(
        b,
        doc,
        json!({"action":"hole","name":"Bore","place":{"kind":"face","face":face,"at_mm":top},
            "shape":{"kind":"round","diameter_mm":8},"end":{"kind":"through"}}),
    );
    let wall = b.near(doc, [(SubshapeKind::Face, [20., 20., 5.])]);
    edit(
        b,
        doc,
        json!({"action":"thread","name":"Turns","faces":wall}),
    );

    let doc = next(b);
    edit(
        b,
        doc,
        json!({"action":"gear","name":"Wheel","new_body":true,"center":{"kind":"origin"},
            "form":{"kind":"outside"},"teeth":10,"module_mm":1,"width_mm":2}),
    );

    let doc = next(b);
    tray(b, doc, [40., 30., 20.], 3.);
    let [rim] = b.near(doc, [(SubshapeKind::Face, [20., 20., 20.])]);
    edit(b, doc, json!({"action":"lid","name":"Cover","rim":rim}));
}

/// The sheet metal commands.
fn sheets(b: &mut Bench) {
    let edit = |b: &mut Bench, doc, edit: Value| b.run("part_edit", doc, edit);
    let doc = next(b);
    let [sketch, line] = stroke(b, doc, 0., [[20., 20.], [50., 20.]]);
    edit(
        b,
        doc,
        json!({"action":"contour_flange","name":"Strip","mode":"new_body","sketch":sketch,"curve":line,"width_mm":20}),
    );

    let doc = next(b);
    plate(b, doc, "new_body", [20., 20.], [40., 25., 2.]);
    let edges = b.near(doc, [(SubshapeKind::Edge, [20., 7.5, 2.])]);
    edit(
        b,
        doc,
        json!({"action":"flange","name":"Wall","edges":edges,"length_mm":10}),
    );

    let doc = next(b);
    tray(b, doc, [40., 25., 10.], 0.5);
    let [face] = b.near(doc, [(SubshapeKind::Face, [20., 7.5, 5.])]);
    edit(
        b,
        doc,
        json!({"action":"convert_to_sheet","name":"Sheet","face":face}),
    );
}

/// What Extrude, Revolve, Fillet and Chamfer take besides one size.
fn options(b: &mut Bench) {
    let edit = |b: &mut Bench, doc, edit: Value| b.run("part_edit", doc, edit);
    let doc = next(b);
    plate(b, doc, "new_body", [20., 20.], [20., 20., 10.]);
    let slot = profile(b, doc, 0., [20., 20.], 4.);
    edit(
        b,
        doc,
        json!({"action":"extrude","name":"Slot","sketch":slot,"mode":"subtract","end":{"kind":"through"}}),
    );
    let post = profile(b, doc, 0., [40., 20.], 4.);
    let [top] = b.near(doc, [(SubshapeKind::Face, [20., 20., 10.])]);
    edit(
        b,
        doc,
        json!({"action":"extrude","name":"Post","sketch":post,"mode":"new_body","end":{"kind":"face","face":top}}),
    );

    let doc = next(b);
    let [sketch, line] = stroke(b, doc, 0., [[0., 0.], [0., 30.]]);
    let turned = profile(b, doc, 0., [20., 20.], 4.);
    edit(
        b,
        doc,
        json!({"action":"revolve","name":"Bend","sketch":turned,"mode":"new_body","angle_deg":90,
            "second_angle_deg":45,"around":{"kind":"line","sketch":sketch,"line":line}}),
    );

    let doc = next(b);
    plate(b, doc, "new_body", [20., 20.], [20., 20., 10.]);
    let [front, back] = b.near(
        doc,
        [
            (SubshapeKind::Edge, [20., 10., 10.]),
            (SubshapeKind::Edge, [20., 30., 10.]),
        ],
    );
    edit(
        b,
        doc,
        json!({"action":"fillet","name":"Rims","edges":[front],"radius_mm":1,
            "more_sets":[{"edges":[back],"radius_mm":2}]}),
    );
    let [side] = b.near(doc, [(SubshapeKind::Edge, [10., 20., 0.])]);
    edit(
        b,
        doc,
        json!({"action":"chamfer","name":"Foot","edges":[side],"distance_mm":1,
            "second":{"kind":"angle","angle_deg":30},"flip":true}),
    );
}

/// What Pattern, Mirror, Move, Combine and a new sketch take besides the world axes and planes.
fn copies(b: &mut Bench) {
    let doc = next(b);
    let first = plate(b, doc, "new_body", [20., 20.], [10., 10., 10.]);
    let second = plate(b, doc, "new_body", [40., 20.], [10., 10., 10.]);
    let [edge] = b.near(doc, [(SubshapeKind::Edge, [25., 25., 5.])]);
    let [face] = b.near(doc, [(SubshapeKind::Face, [25., 20., 5.])]);
    let copy = |action: &str| json!({"action":action,"name":"Copies","source":"body","step":first});
    let mut ring = copy("circular_pattern");
    ring["count"] = json!(3);
    ring["angle_deg"] = json!(180);
    ring["around"] = json!({"kind":"edge","edge":edge});
    let mut pair = copy("mirror");
    pair["across"] = json!({"kind":"face","face":face});
    for edit in [ring, pair] {
        b.check("part_edit", doc, &edit);
    }
    b.run(
        "part_edit",
        doc,
        json!({"action":"move","name":"Turn","body_step":first,"more_body_steps":[second],
            "rotation_deg":[0,0,30],"pivot":{"kind":"point","at_mm":[1,2,3]}}),
    );

    let doc = next(b);
    let target = plate(b, doc, "new_body", [20., 20.], [10., 10., 10.]);
    let tool = plate(b, doc, "new_body", [26., 20.], [4., 4., 10.]);
    let row = b.run(
        "part_edit",
        doc,
        json!({"action":"linear_pattern","name":"Row","source":"body","step":tool,"axis":"x","count":3,"spacing_mm":2}),
    );
    b.run(
        "part_edit",
        doc,
        json!({"action":"combine","name":"Join","target_step":target,"tool_steps":[row],"mode":"add","keep_tools":false}),
    );
}

fn timeline(b: &mut Bench, doc: DocumentId, block: Uuid) {
    let first = Uuid::from_u128(2);
    let pla = materials::built_in_named("PLA").unwrap().id;
    let library = materials::library_id(&b.project);
    let view = b.view();
    let mut cb = project::ChangeBuilder::from(&*view);
    let steel = materials::built_in_named("Steel").unwrap().id;
    for material in [pla, steel] {
        materials::plan_use(&view, library, material, &mut cb).unwrap();
    }
    b.project.apply_changes(cb, &modules::registry()).unwrap();
    let folder = b.run(
        "part_edit",
        doc,
        json!({"action":"group","steps":[Uuid::from_u128(1),first],"name":"Cube"}),
    );
    for edit in [
        json!({"action":"number","step":block,"field":"depth","unit":"mm","value":5}),
        json!({"action":"expression","step":block,"field":"depth","unit":"mm","expression":"2 * 3 mm"}),
        json!({"action":"rename","step":block,"name":"Base"}),
        json!({"action":"rename_folder","folder":folder,"name":"Start"}),
        json!({"action":"leave_folder","step":first}),
        json!({"action":"join_folder","step":first,"folder":folder}),
        json!({"action":"move_folder","folder":folder}),
        json!({"action":"move_folder","folder":folder,"before":block}),
        json!({"action":"ungroup","folder":folder}),
        json!({"action":"suppress","step":block,"suppressed":true}),
        json!({"action":"suppress","step":block,"suppressed":false}),
        json!({"action":"reorder","step":first}),
        json!({"action":"reorder","step":first,"before":block}),
        json!({"action":"set_flat_pattern","body_step":block,"k_factor":0.3}),
        json!({"action":"rename_body","body_step":block,"name":"Lid"}),
        json!({"action":"set_material","body_steps":[block, first],"material":pla}),
        json!({"action":"remove_material","body_steps":[block]}),
        json!({"action":"set_units","length":"in","angle":"rad"}),
        json!({"action":"remove","step":block}),
    ] {
        // A part modeled in an Assembly shows the units of the Assembly.
        if b.inside.is_none() || edit["action"] != "set_units" {
            b.run("part_edit", doc, edit);
        }
    }
}

fn parameters(b: &mut Bench, doc: DocumentId) {
    let width = b.run(
        "part_edit",
        doc,
        json!({"action":"add_parameter","name":"width","expression":"3 mm"}),
    );
    for edit in [
        json!({"action":"edit_parameter","parameter":width,"expression":"4 mm"}),
        json!({"action":"rename_parameter","parameter":width,"name":"breadth"}),
        json!({"action":"remove_parameter","parameter":width}),
    ] {
        b.run("part_edit", doc, edit);
    }
}
