//! Renaming and deleting a parameter of an assembly reaches the parts modeled inside it, with the
//! history hooks of the app and with an edit written apart (`docs/specs/assembly-parameters.md`).

#[path = "common/peers.rs"]
mod peers;

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::tool::parameters::{ParameterTool, Stays};
use assembly_module::{new_inline_part, AssemblyModule};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::sketch::{DistanceAxis, SketchChange, SketchConstraint};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use module::DataSection;
use peers::{
    assert_alike, both_orders, bracket, create, plain_rectangle, point, sketch_of, sync, Peer,
    EXTRUDE, SKETCH,
};
use project::{ChangeBuilder, DataId, LogKey, ModuleRegistry};
use uuid::Uuid;

const WIDTH: Uuid = Uuid::from_u128(130);
const HEIGHT: Uuid = Uuid::from_u128(131);

fn typed(step_id: Uuid, input: Input, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id,
        input,
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

fn depth(text: &str) -> ModelingTransaction {
    typed(EXTRUDE, Input::Number(Number::Depth), text)
}

fn set(name: &str, text: &str) -> ModelingTransaction {
    ModelingTransaction::SetParameter(Parameter::new(name, text))
}

/// An assembly with `gap` = 4 mm and two parts modeled in it.
struct Table {
    /// Shows the part reading `gap` in a parameter, the depth of a step and two dimensions.
    peer: Peer,
    table: DataId,
    /// Has a `gap` of its own.
    other: DataId,
}

impl Table {
    fn new(reg: &ModuleRegistry) -> Self {
        let Peer { mut project, .. } = bracket(reg);
        let view = project.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let path = "/Table".try_into().unwrap();
        let table = view.create_document::<AssemblyModule>(&mut cb, path);
        let table = table.primary;
        project.apply_changes(cb, reg).unwrap();
        let [part, other] = [0.0, 100.0].map(|x| {
            let view = project.create_view(reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let at = Placement {
                translation: [x, 0.0, 0.0],
                ..Placement::default()
            };
            let part = new_inline_part(&view, &mut cb, table, at).unwrap();
            project.apply_changes(cb, reg).unwrap();
            part
        });
        let view = project.create_view(reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let gap = AssemblyTransaction::SetParameter(Parameter::new("gap", "4 mm"));
        let assembly = view.open_data_by_id::<AssemblyModule>(table).unwrap();
        assembly.apply_persistent(gap, &mut cb);
        project.apply_changes(cb, reg).unwrap();

        let ModelingOperation::Sketch(mut sketch) = plain_rectangle() else {
            unreachable!("a rectangle is a sketch");
        };
        sketch.points[0].1.fixed = true;
        for (id, a, b, value) in [(WIDTH, 0, 1, 40.0), (HEIGHT, 1, 2, 25.0)] {
            let constraint = SketchConstraint::Distance {
                a: point(a),
                b: point(b),
                value,
                axis: DistanceAxis::Aligned,
            };
            sketch.constraints.push((id, constraint));
        }
        let extrude = peers_extrude();
        let mut peer = Peer::open(project, part);
        for change in [
            create(SKETCH, "Sketch 1", ModelingOperation::Sketch(sketch)),
            create(EXTRUDE, "Extrude 1", extrude),
            typed(SKETCH, Input::Dimension(WIDTH), "gap * 4"),
            typed(SKETCH, Input::Dimension(HEIGHT), "gap * 3"),
            depth("gap + own"),
            set("own", "gap * 2"),
        ] {
            peer.commit(reg, change);
        }
        peer.part = other;
        peer.commit(reg, set("gap", "9 mm"));
        peer.commit(reg, set("own", "gap * 2"));
        peer.part = part;
        Self { peer, table, other }
    }

    fn data(&self, reg: &ModuleRegistry, part: DataId) -> PersistentData {
        Peer::open(self.peer.snapshot().project, part).data(reg)
    }
}

/// An extrude of the sketch, as the bracket has it.
fn peers_extrude() -> ModelingOperation {
    let reg = modules::registry();
    let bracket = bracket(&reg).data(&reg);
    let step = bracket.steps().iter().find(|step| step.id == EXTRUDE);
    step.unwrap().operation.clone()
}

/// What `peer` writes for a rename of `gap` in the assembly `table` to `to`, or for deleting it.
fn change(peer: &mut Peer, reg: &ModuleRegistry, table: DataId, to: Option<&str>) -> LogKey {
    let view = peer.project.create_view(reg).unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(table).unwrap();
    let tool = ParameterTool::new(&view, data.persistent, None);
    let writes = match to {
        Some(to) => tool.save(None, Some(("gap".to_owned(), to.to_owned()))),
        None => Ok(tool.delete("gap").unwrap()),
    };
    let mut cb = ChangeBuilder::from(&view);
    writes.unwrap().record(&view, &data, &mut cb);
    peer.project.apply_changes_in(cb, table, reg).unwrap();
    peer.last()
}

/// The texts of `data`: its parameters, then its numbers.
fn texts(data: &PersistentData) -> Vec<String> {
    let parameters = data.parameters().iter().map(|p| p.expression.text.clone());
    let numbers = data.steps().iter().flat_map(|step| &step.expressions);
    parameters
        .chain(numbers.map(|(_, expression)| expression.text.clone()))
        .collect()
}

/// The depth, width and height of the part, reading `outer`.
fn sizes(data: &PersistentData, outer: &[Parameter]) -> [f64; 3] {
    let resolved = |id: Uuid| {
        let step = data.steps().iter().find(|step| step.id == id).unwrap();
        data.resolve(step, outer).unwrap().operation
    };
    let ModelingOperation::Sketch(sketch) = resolved(SKETCH) else {
        unreachable!("the sketch is one");
    };
    let size = |dimension: Uuid| {
        let mut constraints = sketch.constraints.iter();
        match constraints.find(|(id, _)| *id == dimension) {
            Some((_, SketchConstraint::Distance { value, .. })) => *value,
            other => panic!("{other:?} is no distance"),
        }
    };
    let depth = Number::Depth.get(&resolved(EXTRUDE)).unwrap();
    [depth, size(WIDTH), size(HEIGHT)]
}

#[track_caller]
fn assert_near(now: [f64; 3], expected: [f64; 3]) {
    let near = now.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-9);
    assert!(near, "{now:?} is not {expected:?}");
}

#[test]
fn a_rename_reaches_every_text_of_the_part_as_one_undo_step() {
    let reg = modules::registry();
    let mut t = Table::new(&reg);
    let (part, table) = (t.peer.part, t.table);
    let [before, other] = [part, t.other].map(|part| t.data(&reg, part));
    assert_eq!(
        texts(&before),
        ["gap * 2", "gap * 4", "gap * 3", "gap + own"]
    );
    let gap = |name: &str| [Parameter::new(name, "4 mm")];
    assert_near(sizes(&before, &gap("gap")), [12.0, 16.0, 12.0]);

    let entries = t.peer.project.log_len();
    change(&mut t.peer, &reg, table, Some("play"));
    assert_eq!(t.peer.project.log_len(), entries + 1);
    let after = t.data(&reg, part);
    assert_eq!(
        texts(&after),
        ["play * 2", "play * 4", "play * 3", "play + own"]
    );
    assert_near(sizes(&after, &gap("play")), [12.0, 16.0, 12.0]);
    // The other part reads its own.
    assert_eq!(t.data(&reg, t.other), other);

    t.peer.project.undo_in(table);
    assert_eq!(t.data(&reg, part), before);
    t.peer.project.redo_in(table);
    assert_eq!(t.data(&reg, part), after);
    assert_eq!(t.data(&reg, t.other), other);
}

#[test]
fn a_deletion_leaves_the_value_in_every_text_of_the_part() {
    let reg = modules::registry();
    let mut t = Table::new(&reg);
    let (part, table) = (t.peer.part, t.table);
    let [before, other] = [part, t.other].map(|part| t.data(&reg, part));
    let entries = t.peer.project.log_len();
    change(&mut t.peer, &reg, table, None);
    assert_eq!(t.peer.project.log_len(), entries + 1);

    let after = t.data(&reg, part);
    // The dimensions read no name any more and are numbers, the depth still reads `own`.
    let left = texts(&after);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().all(|text| !text.contains("gap")), "{left:?}");
    assert_near(sizes(&after, &[]), [12.0, 16.0, 12.0]);
    let sketch = sketch_of(&after).unwrap();
    // The points are stored where the numbers put them.
    let at = |i| sketch.point_position(point(i)).unwrap();
    for (a, b, length) in [(at(0), at(1), 16.0), (at(1), at(2), 12.0)] {
        assert!(((a.x - b.x).hypot(a.y - b.y) - length).abs() < 1e-6);
    }
    assert_eq!(t.data(&reg, t.other), other);

    t.peer.project.undo_in(table);
    assert_eq!(t.data(&reg, part), before);
    t.peer.project.redo_in(table);
    assert_eq!(t.data(&reg, part), after);
}

#[test]
fn a_parameter_stays_while_a_sketch_reading_it_does_not_solve() {
    let reg = modules::registry();
    let mut t = Table::new(&reg);
    let part = t.peer.part;
    let ModelingOperation::Sketch(sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    for (id, _) in &sketch.points {
        let fixed = ModelingChange::Sketch(SketchChange::SetPointFixed {
            id: *id,
            fixed: true,
        });
        let change = ModelingTransaction::Edit {
            step_id: SKETCH,
            change: fixed,
        };
        t.peer.commit(&reg, change);
    }
    let before = t.data(&reg, part);
    let refused = |t: &Table| {
        let view = t.peer.project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(t.table).unwrap();
        let tool = ParameterTool::new(&view, data.persistent, None);
        tool.delete("gap").err()
    };
    let Some(Stays::Unsolved { name, .. }) = refused(&t) else {
        panic!("the sizes contradict the fixed points");
    };
    assert_eq!(name, "gap");
    // Renaming changes no size and hides nothing.
    let table = t.table;
    change(&mut t.peer, &reg, table, Some("play"));
    assert_eq!(texts(&t.data(&reg, part))[1..3], ["play * 4", "play * 3"]);
    t.peer.project.undo_in(table);
    assert_eq!(t.data(&reg, part), before);

    // With points that can follow, the sketch solves and the value goes in.
    for (id, _) in &sketch.points[1..] {
        let free = ModelingChange::Sketch(SketchChange::SetPointFixed {
            id: *id,
            fixed: false,
        });
        let change = ModelingTransaction::Edit {
            step_id: SKETCH,
            change: free,
        };
        t.peer.commit(&reg, change);
    }
    assert_eq!(refused(&t), None);
}

/// The volume of the part built with `outer`, which has to build without an error.
#[track_caller]
fn volume(data: &PersistentData, outer: &[Parameter]) -> f64 {
    let mut data = data.clone();
    for parameter in outer {
        data.apply(ModelingTransaction::SetParameter(parameter.clone()));
    }
    let model = data.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    model.shape.volume()
}

#[test]
fn a_body_keeps_its_size_whichever_dimension_was_deleted() {
    let reg = modules::registry();
    let gap = |name: &str, value: &str| [Parameter::new(name, value)];
    for gone in [WIDTH, HEIGHT] {
        for value in ["4 mm", "6 mm"] {
            let mut t = Table::new(&reg);
            let (part, table) = (t.peer.part, t.table);
            let delete = ModelingTransaction::Edit {
                step_id: SKETCH,
                change: ModelingChange::Sketch(SketchChange::DeleteConstraint { id: gone }),
            };
            t.peer.commit(&reg, delete);
            let first = volume(&t.data(&reg, part), &gap("gap", "4 mm"));
            // Another value writes nothing into the part, which reads it with each build.
            let before = t.data(&reg, part);
            let view = t.peer.project.create_view(&reg).unwrap();
            let data = view.open_data_by_id::<AssemblyModule>(table).unwrap();
            let mut set = data.persistent.parameters().iter().next().unwrap().clone();
            set.expression.text = value.to_owned();
            let tool = ParameterTool::new(&view, data.persistent, None);
            let writes = tool.save(Some(set), None).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            writes.record(&view, &data, &mut cb);
            t.peer.project.apply_changes_in(cb, table, &reg).unwrap();
            assert_eq!(t.data(&reg, part), before);
            let size = volume(&before, &gap("gap", value));
            assert_eq!(value == "4 mm", (size - first).abs() < 1e-6);

            for to in [Some("play"), None] {
                change(&mut t.peer, &reg, table, to);
                let outer = to.map(|name| gap(name, value));
                let after = volume(&t.data(&reg, part), outer.as_ref().map_or(&[], |o| o));
                assert!((after - size).abs() < 1e-6, "{after} is no {size}, {to:?}");
                t.peer.project.undo_in(table);
            }
        }
    }
}

#[test]
fn a_rename_hides_no_sketch_without_a_solution() {
    let reg = modules::registry();
    let mut t = Table::new(&reg);
    let (part, table) = (t.peer.part, t.table);
    let ModelingOperation::Sketch(sketch) = plain_rectangle() else {
        unreachable!("a rectangle is a sketch");
    };
    let edit = |change| ModelingTransaction::Edit {
        step_id: SKETCH,
        change: ModelingChange::Sketch(change),
    };
    // The height is a number no point can follow, and only a deleted dimension reads `gap`.
    t.peer.commit(&reg, set("tall", "12 mm"));
    let height = typed(SKETCH, Input::Dimension(HEIGHT), "tall");
    t.peer.commit(&reg, height);
    for (id, _) in &sketch.points {
        let fixed = SketchChange::SetPointFixed {
            id: *id,
            fixed: true,
        };
        t.peer.commit(&reg, edit(fixed));
    }
    let delete = SketchChange::DeleteConstraint { id: WIDTH };
    t.peer.commit(&reg, edit(delete));
    let lost = ModelingTransaction::DeleteParameter {
        name: "tall".to_owned(),
        value: Some("12 mm".to_owned()),
        settled: None,
    };
    t.peer.commit(&reg, lost);
    let errors = |t: &Table, name: &str| {
        let mut data = t.data(&reg, part);
        data.apply(set(name, "4 mm"));
        data.build().errors.len()
    };
    assert_eq!(errors(&t, "gap"), 1);
    change(&mut t.peer, &reg, table, Some("play"));
    assert_eq!(errors(&t, "play"), 1);
}

#[test]
fn the_formula_of_a_deleted_dimension_follows_until_it_comes_back() {
    let reg = modules::registry();
    let cases = [WIDTH, HEIGHT].map(|gone| [Some("play"), None].map(|to| (gone, to)));
    for (gone, to) in cases.into_iter().flatten() {
        let mut t = Table::new(&reg);
        let (part, table) = (t.peer.part, t.table);
        let delete = ModelingChange::Sketch(SketchChange::DeleteConstraint { id: gone });
        let delete = ModelingTransaction::Edit {
            step_id: SKETCH,
            change: delete,
        };
        t.peer.commit(&reg, delete);
        let sketch = |data: &PersistentData| sketch_of(data).unwrap().constraints.len();
        assert_eq!(sketch(&t.data(&reg, part)), 1);
        change(&mut t.peer, &reg, table, to);
        let after = t.data(&reg, part);
        assert!(texts(&after).iter().all(|text| !text.contains("gap")));
        // The part undoes the deletion of the dimension on its own.
        t.peer.project.undo_in(part);
        let back = t.data(&reg, part);
        assert_eq!(sketch(&back), 2);
        let outer: Vec<_> = to
            .map(|name| Parameter::new(name, "4 mm"))
            .into_iter()
            .collect();
        assert_near(sizes(&back, &outer), [12.0, 16.0, 12.0]);
    }
}

#[test]
fn a_rename_and_a_text_typed_apart_end_alike_with_the_later_of_the_two() {
    let reg = modules::registry();
    let t = Table::new(&reg);
    for text in ["7 mm", "gap * 5"] {
        both_orders(&t.peer, &reg, |mut alex, mut robin| {
            let renamed = change(&mut alex, &reg, t.table, Some("play"));
            let set = robin.commit(&reg, depth(text));
            sync(&mut [&mut alex, &mut robin], &reg);

            assert_alike(&alex, &robin, &reg);
            let data = alex.data(&reg);
            let step = data.steps().iter().find(|step| step.id == EXTRUDE);
            let step = step.unwrap();
            let play = [Parameter::new("play", "4 mm")];
            let depth = data.resolve(step, &play);
            let depth = depth.map(|step| Number::Depth.get(&step.operation).unwrap());
            if renamed > set {
                assert!((depth.unwrap() - 12.0).abs() < 1e-9);
                let review = alex.items(&reg);
                assert!(!review.is_empty(), "the other text is listed");
            } else if text == "7 mm" {
                assert!((depth.unwrap() - 7.0).abs() < 1e-9);
            } else {
                // The step says that nothing is called `gap`.
                assert!(depth.is_err());
            }
            // What they did not edit both follows the rename.
            let rest = texts(&data);
            for text in ["play * 2", "play * 4", "play * 3"] {
                assert!(rest.iter().any(|t| t == text), "{text} in {rest:?}");
            }
        });
    }
}
