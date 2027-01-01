//! What a reply says in the words of the model: a step that changes nothing, a warning, a note and
//! the reason a step fails.
use super::{
    batch, cache, DataId, DocumentId, Error, Fixture, GeometryKey, Inspection, Item, Kind,
    ModelingModule, Operation, Source, SubshapeKind, Uuid,
};
use project::UserId;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SNAPSHOT: Uuid = Uuid::from_u128(7);
const TOP: [f64; 3] = [30., 20., 20.];
const FRONT_EDGE: [f64; 3] = [30., 0., 20.];

/// Makes the operations of a case, with their picks.
type Ops<'a> = &'a dyn Fn(&mut Bench) -> Vec<Value>;

/// A Part with a 60 x 40 x 20 mm block.
struct Bench {
    f: Fixture,
    doc: DocumentId,
    data: DataId,
    keys: BTreeMap<Uuid, GeometryKey>,
}

/// Draws a sketch `name` on XY with the rectangle from `corner`.
fn rectangle(name: &str, corner: [f64; 2], size: [f64; 2]) -> [Value; 2] {
    [
        json!({"op":"sketch_edit","as":name,
            "edit":{"action":"create","name":name,"plane":"xy"}}),
        json!({"op":"sketch_edit","edit":{"action":"rectangle","sketch":{"ref":name},
            "anchor":"corner","xy_mm":corner,"width_mm":size[0],"height_mm":size[1]}}),
    ]
}

/// The step `name` that `edit` describes, whose output is `name` too.
fn step(name: &str, mut edit: Value) -> Value {
    edit["name"] = json!(name);
    json!({"op":"part_edit","as":name,"edit":edit})
}

fn extrude(name: &str, sketch: &str, mode: &str, depth: f64) -> Value {
    let edit = json!({"action":"extrude","sketch":{"ref":sketch},"mode":mode,"depth_mm":depth});
    step(name, edit)
}

impl Bench {
    fn new() -> Self {
        let mut f = Fixture::new();
        let (doc, data) = f.document::<ModelingModule>();
        let mut bench = Self {
            f,
            doc,
            data,
            keys: BTreeMap::new(),
        };
        let mut block = rectangle("Base", [0., 0.], [60., 40.]).to_vec();
        block.push(extrude("Block", "Base", "new_body", 20.));
        bench.commit(&block);
        bench
    }

    fn plan(&self, ops: &[Value]) -> Result<(Value, Vec<Vec<project::Change>>), Error> {
        let ops: Vec<Operation> = ops
            .iter()
            .map(|op| {
                let mut op = op.clone();
                op["document"] = json!(self.doc);
                serde_json::from_value(op).expect("the command is well formed")
            })
            .collect();
        // Each call has a user of its own, from which the ids of its steps come.
        let project = self.f.project().fork_replica(UserId::new());
        let reg = self.f.registry();
        let allow = |_: &_, _: &_, _, _: &[_]| Ok(());
        batch::plan_checked(&project, reg, &cache(), &ops, true, &self.keys, allow)
    }

    fn report(&self, ops: &[Value]) -> Value {
        self.plan(ops).expect("the batch is accepted").0
    }

    fn commit(&mut self, ops: &[Value]) -> Value {
        let (report, groups) = self.plan(ops).expect("the batch is accepted");
        for change in groups.iter().flatten() {
            let (_, tx) = change.transaction::<ModelingModule>().unwrap();
            self.f.part_change(self.data, tx.clone());
        }
        self.keys.clear();
        report
    }

    /// Why the batch is refused, and at which operation.
    fn refusal(&self, ops: &[Value]) -> (Option<usize>, String) {
        match self.plan(ops).expect_err("the batch is refused") {
            Error::Operation { index, source } => (Some(index), source.to_string()),
            error => (None, error.to_string()),
        }
    }

    /// The face or edge whose middle lies nearest to `at`.
    fn pick(&mut self, kind: SubshapeKind, at: [f64; 3]) -> Value {
        let view = self.f.view();
        let cache = cache();
        let source = Source::Definition(self.data);
        let inspect = Inspection::open(&view, &cache, self.doc, source).unwrap();
        let of = Kind::Topology(kind);
        let apart = |key: &GeometryKey| {
            let Ok(Item::Subshape { reference, .. }) = inspect.resolve(key, of) else {
                panic!("a page holds what it lists")
            };
            let middle = reference.fingerprint.centroid;
            (0..3).map(|i| (middle[i] - at[i]).powi(2)).sum::<f64>()
        };
        let found = inspect.page(of, 0).unwrap().0;
        let nearest = found
            .into_iter()
            .min_by(|a, b| apart(a).total_cmp(&apart(b)));
        let id = Uuid::new_v4();
        self.keys.insert(id, nearest.unwrap());
        let kind = match kind {
            SubshapeKind::Face => "face",
            SubshapeKind::Edge => "edge",
            SubshapeKind::Vertex => "vertex",
        };
        json!({"snapshot":SNAPSHOT,"document":self.doc,"id":id,"path":[],"kind":kind})
    }

    fn face(&mut self, at: [f64; 3]) -> Value {
        self.pick(SubshapeKind::Face, at)
    }

    fn edge(&mut self, at: [f64; 3]) -> Value {
        self.pick(SubshapeKind::Edge, at)
    }

    fn hole(&mut self, diameter: f64, end: &Value, flip: bool) -> Value {
        let place = json!({"kind":"face","face":self.face(TOP),"at_mm":[15,12,20]});
        let shape = json!({"kind":"round","diameter_mm":diameter});
        let edit = json!({"action":"hole","place":place,"shape":shape,"end":end,"flip":flip});
        step("Bore", edit)
    }
}

/// A round wire around the corner of the block at the origin, a little more than one turn. The
/// thinner the wire and the longer its way, the longer its mesh takes.
fn coil(mode: &str, wire: f64, around: f64) -> Value {
    let section = json!({"kind":"circle","diameter_mm":wire,"coil_diameter_mm":around});
    let edit = json!({"action":"coil","mode":mode,"axis":{"kind":"origin","axis":"z"},
        "section":section,"revolutions":1.25,"rise":{"kind":"pitch","pitch_mm":4}});
    step("Coil", edit)
}

/// What `report` says of the step `name`: the message under `no_effect` and the rows of
/// `diagnostics` with their severity.
fn said(report: &Value, name: &str) -> (Option<String>, Vec<(String, String)>) {
    let of = |rows: &Value| {
        let id = &report["aliases"][name]["id"];
        assert!(id.is_string());
        let rows = rows.as_array().into_iter().flatten();
        rows.filter(|row| row["step"] == *id)
            .cloned()
            .collect::<Vec<_>>()
    };
    let words = |value: &Value| value.as_str().expect("the row has words").to_owned();
    let nothing = of(&report["no_effect"]);
    assert!(nothing.len() <= 1);
    let rows = of(&report["diagnostics"]);
    let rows = rows.iter();
    (
        nothing.first().map(|row| words(&row["message"])),
        rows.map(|row| (words(&row["severity"]), words(&row["message"])))
            .collect(),
    )
}

#[test]
fn a_step_that_changes_nothing_is_reported_with_the_reason() {
    let along = |b: &mut Bench| {
        let edit = json!({"action":"move_face","faces":[b.face(TOP)],"movement":
            {"kind":"along","direction":{"kind":"origin","axis":"x"},"distance_mm":5}});
        vec![step("New", edit)]
    };
    let thicken = |b: &mut Bench| {
        let edit = json!({"action":"thicken","faces":[b.face(TOP)],"mode":"add",
            "thickness_mm":3,"inside":true});
        vec![step("New", edit)]
    };
    let drill = |b: &mut Bench| {
        let mut hole = b.hole(5., &json!({"kind":"blind"}), true);
        hole["as"] = json!("New");
        vec![hole]
    };
    let far = |_: &mut Bench| {
        let mut coil = coil("subtract", 3., 160.);
        coil["as"] = json!("New");
        vec![coil]
    };
    let inside = |_: &mut Bench| {
        let mut ops = rectangle("Inside", [10., 10.], [10., 10.]).to_vec();
        ops.push(extrude("New", "Inside", "add", 5.));
        ops
    };
    let next = |_: &mut Bench| {
        let mut ops = rectangle("Inside", [10., 10.], [10., 10.]).to_vec();
        let end = json!({"kind":"next"});
        ops.push(step(
            "New",
            json!({"action":"extrude","sketch":{"ref":"Inside"},
            "mode":"add","end":end}),
        ));
        ops
    };
    let cases: [(Ops, &str); 6] = [
        (&drill, "This hole removes nothing. Press Flip to drill the other way."),
        (&along, "The picked faces only slide along themselves this way, so this step changes nothing. Pick another axis."),
        (&far, "This cut removes nothing."),
        (&thicken, "This adds nothing. Pick Subtract to cut it."),
        (&inside, "This adds nothing. Press Flip to extrude the other way."),
        (&next, "This adds nothing."),
    ];
    for (ops, words) in cases {
        let mut bench = Bench::new();
        let ops = ops(&mut bench);
        let report = bench.report(&ops);
        let (nothing, rows) = said(&report, "New");
        assert_eq!(nothing.as_deref(), Some(words), "{report}");
        assert_eq!(rows, [("warning".to_owned(), words.to_owned())]);
        let row = &report["no_effect"][0];
        assert_eq!(row["operation"], ops.len() - 1);
        assert_eq!(row["document"], json!(bench.doc));
    }
}

#[test]
fn every_step_of_a_move_that_moves_nothing_is_reported() {
    let bench = Bench::new();
    let view = bench.f.view();
    let part = view.open_data_by_id::<ModelingModule>(bench.data).unwrap();
    let block = part.persistent.steps()[1].id;
    let mut ops = rectangle("Other", [100., 0.], [10., 10.]).to_vec();
    ops.push(extrude("Second", "Other", "new_body", 5.));
    ops.push(step(
        "Turn",
        json!({"action":"move","body_step":block,"more_body_steps":[{"ref":"Second"}],
            "rotation_deg":[0,0,360]}),
    ));
    let report = bench.report(&ops);
    let rows = report["no_effect"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{report}");
    let turn = &report["aliases"]["Turn"]["id"];
    assert!(rows.iter().any(|row| row["step"] == *turn), "{report}");
    assert_ne!(rows[0]["step"], rows[1]["step"]);
    assert!(rows.iter().all(|row| row["operation"] == 3), "{report}");
}

/// The rows are about the Part as the batch leaves it.
#[test]
fn only_a_step_without_an_effect_at_the_end_has_such_a_row() {
    let bench = Bench::new();
    let depth = |depth: f64| {
        json!({"op":"part_edit","edit":{"action":"number","step":{"ref":"New"},
            "field":"depth","unit":"mm","value":depth}})
    };
    let drawn = |depth: f64, then: &[Value]| {
        let mut ops = rectangle("Inside", [10., 10.], [10., 10.]).to_vec();
        ops.push(extrude("New", "Inside", "add", depth));
        ops.extend_from_slice(then);
        bench.report(&ops)
    };
    // The sketch grows out of the block.
    let mut beside = rectangle("Inside", [55., 10.], [20., 10.])[1].clone();
    beside["edit"]["sketch"] = json!({"ref":"Inside"});
    let gone = json!({"op":"part_edit","edit":{"action":"remove","step":{"ref":"New"}}});
    for then in [depth(30.), beside, gone] {
        let report = drawn(5., &[then]);
        assert!(report.get("no_effect").is_none(), "{report}");
    }

    let nothing = |report: &Value| {
        assert_eq!(report["no_effect"][0]["operation"], 2);
        said(report, "New").0.expect("it changes nothing")
    };
    assert!(nothing(&drawn(30., &[depth(5.)])).starts_with("This adds nothing."));
    // A later step that changes the block hides nothing.
    let mut more = rectangle("Beside", [70., 10.], [10., 10.]).to_vec();
    more.push(extrude("Post", "Beside", "add", 5.));
    let report = drawn(5., &more);
    assert!(nothing(&report).starts_with("This adds nothing."));
    assert_eq!(report["no_effect"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_step_that_does_only_a_part_says_so() {
    let mut bench = Bench::new();
    let free = bench.report(&[coil("add", 3., 160.)]);
    let note = "Doesn't touch the body, so this becomes a separate part.";
    let note = [("note".to_owned(), note.to_owned())];
    assert_eq!(said(&free, "Coil"), (None, note.to_vec()));
    bench.commit(&[coil("add", 3., 160.)]);
    // The next batch hears only about its own steps.
    let renamed = json!({"op":"part_edit","edit":{"action":"add_parameter","name":"width",
        "expression":"5 mm"}});
    assert_eq!(bench.report(&[renamed])["diagnostics"], json!([]));

    let mut bench = Bench::new();
    let mut low = rectangle("Beside", [70., 0.], [20., 20.]).to_vec();
    low.push(extrude("Low", "Beside", "new_body", 5.));
    let made = bench.commit(&low);
    let view = bench.f.view();
    let part = view.open_data_by_id::<ModelingModule>(bench.data).unwrap();
    let block = part.persistent.steps()[1].id;
    let low = &made["aliases"]["Low"]["id"];
    let by = json!({"kind":"face","face":bench.face([80., 10., 5.])});
    let split = json!({"action":"split","body_steps":[block, low],"by":by});
    let whole = "The cut doesn't pass all the way through a body, so it stays whole.";
    let whole = [("warning".to_owned(), whole.to_owned())];
    let report = bench.report(&[step("Cut", split)]);
    assert_eq!(said(&report, "Cut"), (None, whole.to_vec()));
}

#[test]
fn a_step_that_fails_is_refused_in_the_words_of_the_model() {
    let mut bench = Bench::new();
    let first = |text: &str| (Some(0), text.to_owned());
    let edge = bench.edge(FRONT_EDGE);
    let round = json!({"action":"fillet","edges":[edge],"radius_mm":50});
    assert_eq!(
        bench.refusal(&[step("Round", round)]),
        first("The fillet is larger than the face beside Edge 1 allows. Try a radius of 18 mm or less.")
    );
    assert_eq!(
        bench.refusal(&[coil("new_body", 5., 40.)]),
        first("The turns touch or overlap. Enter a pitch larger than the section size.")
    );
    let faces = [bench.face([30., 0., 10.]), bench.face([30., 40., 10.])];
    let gone = json!({"action":"delete_face","faces":faces});
    let gone = bench.refusal(&[step("Gone", gone)]);
    assert_eq!(gone.0, Some(0));
    assert!(!gone.1.contains("dependent model"), "{gone:?}");
    let flat = json!({"action":"draft","faces":[bench.face(TOP)],"angle_deg":5,
        "neutral":{"kind":"origin","plane":"xy"}});
    let flat = bench.refusal(&[step("Lean", flat)]);
    assert_eq!(flat.0, Some(0));
    assert!(!flat.1.contains("dependent model"), "{flat:?}");

    bench.keys.clear();
    let bore = bench.hole(8., &json!({"kind":"through"}), false);
    bench.commit(&[bore]);
    let wall = bench.face([15., 12., 10.]);
    let thread = json!({"action":"thread","faces":[wall],"form":{"kind":"screw","size":"M3"}});
    assert_eq!(
        bench.refusal(&[step("Thread", thread)]),
        first("The hole is too wide for this thread. Pick a larger size.")
    );
}

#[test]
fn a_refusal_names_the_step_no_operation_of_the_batch_made() {
    let mut bench = Bench::new();
    let edge = bench.edge(FRONT_EDGE);
    let round = json!({"action":"fillet","edges":[edge],"radius_mm":5});
    bench.commit(&[step("Round", round)]);
    let view = bench.f.view();
    let part = view.open_data_by_id::<ModelingModule>(bench.data).unwrap();
    let block = part.persistent.steps()[1].id;
    let flat = json!({"op":"part_edit","edit":{"action":"number","step":block,
        "field":"depth","unit":"mm","value":3}});
    let (at, words) = bench.refusal(&[flat]);
    assert_eq!(at, None);
    assert!(
        words.starts_with("\"Round\": The fillet is larger"),
        "{words}"
    );
}

/// Patterns and picked regions have a check of their own right after they are made.
#[test]
fn a_pattern_that_does_not_fit_is_refused_in_the_words_of_the_model() {
    let mut bench = Bench::new();
    let bore = bench.hole(5., &json!({"kind":"through"}), false);
    let made = bench.commit(&[bore]);
    let row = json!({"action":"linear_pattern","source":"feature","step":made["aliases"]["Bore"]["id"],"count":3,
        "axis":"x","spacing_mm":40});
    let (at, words) = bench.refusal(&[step("Row", row)]);
    assert_eq!(at, Some(0));
    assert!(words.contains("nothing"), "{words}");
    assert!(!words.contains("Some copies made no change"), "{words}");
}
