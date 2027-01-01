//! Projecting takes picks of the model, bound to the grant like those of the other Part commands.
use super::{common::Fixture, imported, DataView, Error, ModelingModule, UserId, Uuid, Window};
use modeling_module::operation::{
    sketch::{Sketch, SketchEntity},
    ModelingOperation,
};
use project::{Attachment, DocumentId};
use serde_json::{json, Value};
use std::sync::Arc;

/// A Part with a cube and an empty sketch above it, and another one with a cube.
struct Parts {
    w: Window,
    doc: DocumentId,
    other: DocumentId,
    sketch: Uuid,
}

fn picks(w: &mut Window, doc: DocumentId, query: &str) -> Vec<Value> {
    let page = w.call("geometry", json!({"query":query,"document":doc}));
    let page = page.unwrap();
    let items = page["result"]["items"].as_array().unwrap();
    items.iter().map(|item| item["selection"].clone()).collect()
}

impl Parts {
    fn new() -> Self {
        let mut f = Fixture::new();
        let (doc, _) = f.part(0.);
        Self::sketched(f, doc, 5)
    }

    /// The Part `doc` of `f` with a sketch at `height`.
    fn sketched(mut f: Fixture, doc: DocumentId, height: u8) -> Self {
        let (other, _) = f.part(0.);
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let create = json!([{"op":"sketch_edit","document":doc,"as":"above","edit":{
            "action":"create","name":"Above","plane":"xy","offset_mm":height}}]);
        w.batch(doc.uuid(), &create, false, Uuid::new_v4()).unwrap();
        let mut parts = Self {
            w,
            doc,
            other,
            sketch: Uuid::nil(),
        };
        let above = |step: &modeling_module::persistent_data::Step| {
            (step.name == "Above").then_some(step.id)
        };
        parts.sketch = parts
            .part(|part| part.steps().iter().find_map(above))
            .unwrap();
        parts
    }

    fn part<T>(&self, read: impl Fn(&modeling_module::persistent_data::PersistentData) -> T) -> T {
        let view = self.w.view();
        let data = view.open_document(self.doc).unwrap().primary();
        let part: DataView<'_, ModelingModule> = view.open_data_by_id(data).unwrap();
        read(part.persistent)
    }

    fn above(&self) -> Sketch {
        self.part(|part| {
            let step = part.steps().iter().find(|step| step.id == self.sketch);
            match &step.unwrap().operation {
                ModelingOperation::Sketch(sketch) => sketch.clone(),
                _ => panic!("the step is a sketch"),
            }
        })
    }

    fn project(&self, picks: &[Value]) -> Value {
        json!({"op":"sketch_edit","document":self.doc,"as":"edge","edit":{
            "action":"project","sketch":self.sketch,"picks":picks}})
    }

    fn run(&mut self, ops: &[&Value], preview: bool) -> Result<Value, Error> {
        let ops = json!(ops);
        self.w.batch(self.doc.uuid(), &ops, preview, Uuid::new_v4())
    }

    /// An edge that is a line in the sketch, not one that stands on it.
    fn edge(&mut self) -> Value {
        let mut edges = picks(&mut self.w, self.doc, "edges").into_iter();
        let lies = |edge: &Value| {
            let op = self.project(std::slice::from_ref(edge));
            self.run(&[&op], true).is_ok()
        };
        edges.find(lies).unwrap()
    }
}

#[test]
fn a_projection_only_takes_picks_of_its_own_grant_document_and_revision() {
    let mut p = Parts::new();
    let edge = p.edge();
    let face = picks(&mut p.w, p.doc, "faces").remove(0);
    let foreign = picks(&mut p.w, p.other, "edges").remove(0);
    let len = p.w.project.log_len();
    let stale = Err(Error::Stale.at(0));
    for (field, forged) in [
        ("id", json!(Uuid::new_v4())),
        ("id", face["id"].clone()),
        ("kind", json!("face")),
        ("snapshot", json!(Uuid::new_v4())),
        ("document", json!(p.other)),
    ] {
        let mut bad = edge.clone();
        bad[field] = forged;
        let op = p.project(&[bad]);
        assert_eq!(p.run(&[&op], false), stale, "{field}");
    }
    let op = p.project(&[foreign]);
    assert_eq!(p.run(&[&op], false), stale);
    // Another grant on the same project knows none of these.
    let mut other = Window::new(p.w.project.fork_replica(UserId::new()));
    let fresh = other.call("snapshot", json!({"document":p.doc})).unwrap();
    let mut stolen = edge.clone();
    stolen["snapshot"] = fresh["snapshot"].clone();
    let ops = json!([p.project(&[stolen])]);
    let ran = other.batch(p.doc.uuid(), &ops, true, Uuid::new_v4());
    assert_eq!(ran, stale);
    // The wrong kinds and the same pick twice never get that far.
    let mut vertex = edge.clone();
    vertex["kind"] = json!("vertex");
    for bad in [vec![], vec![vertex], vec![edge.clone(), edge]] {
        let op = p.project(&bad);
        assert_eq!(p.run(&[&op], false), Err(Error::Invalid), "{bad:?}");
    }
    assert_eq!(p.w.project.log_len(), len);
}

#[test]
fn a_projection_refuses_picks_from_before_an_edit_of_its_part() {
    let mut p = Parts::new();
    let edge = p.edge();
    let project = p.project(&[edge]);
    let depth = |mm: f64| {
        json!({"op":"part_edit","document":p.doc,"edit":{"action":"number",
            "step":Uuid::from_u128(2),"field":"depth","value":mm,"unit":"mm"}})
    };
    let point = json!({"op":"sketch_edit","document":p.doc,"edit":{
        "action":"point","sketch":p.sketch,"xy_mm":[9,9]}});
    let len = p.w.project.log_len();
    let (deeper, back) = (depth(2.), depth(1.));
    // Even an edit and its inverse, or one of the sketch alone.
    for ops in [
        vec![&deeper, &project],
        vec![&deeper, &back, &project],
        vec![&point, &project],
        vec![&project, &project],
    ] {
        let last = ops.len() - 1;
        let mut ops: Vec<Value> = ops.into_iter().cloned().collect();
        ops[last]["as"] = json!("last");
        let ops: Vec<&Value> = ops.iter().collect();
        let refused = p.run(&ops, false).unwrap_err();
        assert!(matches!(&refused, Error::Operation { index, .. } if *index == last));
        assert!(refused.to_string().contains("picks no longer count"));
    }
    assert_eq!(p.w.project.log_len(), len);
    p.run(&[&deeper], false).unwrap();
    assert_eq!(p.run(&[&project], false), Err(Error::Stale.at(0)));
}

#[test]
fn a_projection_follows_its_edge_and_a_later_edit_names_it() {
    let mut p = Parts::new();
    let before = p.above();
    let edge = p.edge();
    let project = p.project(&[edge]);
    let delete = json!({"op":"sketch_edit","document":p.doc,"edit":{
        "action":"delete","sketch":p.sketch,"geometry":[{"ref":"edge"}]}});
    let len = p.w.project.log_len();
    // A batch has to change something, so a point stays.
    let point = json!({"op":"sketch_edit","document":p.doc,"edit":{
        "action":"point","sketch":p.sketch,"xy_mm":[9,9]}});
    p.run(&[&project, &point, &delete], true).unwrap();
    // A reference of the sketch is no step of the Part.
    let mut wrong = delete.clone();
    wrong["edit"]["sketch"] = json!({"ref":"edge"});
    assert_eq!(p.run(&[&project, &wrong], true), Err(Error::Stale.at(1)));
    assert_eq!(p.w.project.log_len(), len);
    p.run(&[&project], false).unwrap();
    let key = p.w.project.log().last().unwrap().key();
    let after = p.above();
    assert_eq!(after.entities.len(), 1);
    assert!(matches!(
        after.entities[0].1,
        SketchEntity::Projected { .. }
    ));
    p.w.reopen();
    p.w.undo_batch(key).unwrap();
    assert_eq!(p.above(), before);
}

#[test]
fn a_sketch_command_without_picks_binds_and_plans_as_before() {
    let mut p = Parts::new();
    let edge = p.edge();
    let point = |name: &str, x: f64| {
        json!({"op":"sketch_edit","document":p.doc,"as":name,"edit":{
            "action":"point","sketch":p.sketch,"xy_mm":[x,9],"fixed":false}})
    };
    let line = json!({"op":"sketch_edit","document":p.doc,"edit":{
        "action":"line","sketch":p.sketch,"start":{"ref":"a"},"end":{"ref":"b"}}});
    let (a, b) = (point("a", 1.), point("b", 5.));
    // Edits of one Part may follow each other, before and after the picks of another command.
    p.run(&[&a, &b, &line], true).unwrap();
    let project = p.project(&[edge]);
    p.run(&[&project, &a, &b, &line], false).unwrap();
    let sketch = p.above();
    assert_eq!(sketch.points.len(), 2);
    assert_eq!(sketch.entities.len(), 2);
    // They take no picks at all.
    let mut picked = a.clone();
    picked["edit"]["picks"] = json!([]);
    assert_eq!(p.run(&[&picked], true), Err(Error::Invalid));
}

#[test]
fn an_edge_of_an_imported_body_projects_into_a_sketch() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<ModelingModule>();
    let file = include_bytes!("../../../occara/tests/data/plate.step");
    let file = f.attach(Arc::new(Attachment::new(file.to_vec())));
    f.step(data, 1, imported(file));
    let mut p = Parts::sketched(f, doc, 50);
    let before = p.above();
    let edge = p.edge();
    let project = p.project(&[edge]);
    p.run(&[&project], false).unwrap();
    let key = p.w.project.log().last().unwrap().key();
    assert!(matches!(
        p.above().entities[..],
        [(_, SketchEntity::Projected { .. })]
    ));
    p.w.undo_batch(key).unwrap();
    assert_eq!(p.above(), before);
}
