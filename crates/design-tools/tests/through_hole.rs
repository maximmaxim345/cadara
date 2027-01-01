//! `through_hole` cuts through the whole Part wherever its plane lies, and says the same about it
//! as about a hole saved before a drill could go both ways.
#![cfg(not(target_arch = "wasm32"))]

use design_tools::part_edit::{complaint, plan, without_effect};
use design_tools::sketch_edit;
use model_cache::ModelCache;
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction as Tx, PersistentData};
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use project::{Change, ChangeBuilder, Project};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::sync::Arc;
use uuid::Uuid;

/// A Part with the transactions that made it.
#[derive(Default, Clone)]
struct Part {
    data: PersistentData,
    writes: Vec<Tx>,
}

impl Part {
    fn write(&mut self, writes: Vec<Tx>) {
        for tx in writes {
            self.data.apply(tx.clone());
            self.writes.push(tx);
        }
    }

    fn draw(&mut self, input: Value) -> Uuid {
        let edit = serde_json::from_value(input).unwrap();
        let model = self.data.build();
        let (writes, id, _) = sketch_edit::plan(&self.data, &model, &edit, Uuid::new_v4()).unwrap();
        self.write(writes);
        id
    }

    fn add(&mut self, input: Value) -> Uuid {
        let edit = serde_json::from_value(input).unwrap();
        let model = self.data.build();
        let (writes, id, _) = plan(&self.data, &model, &edit, Uuid::new_v4()).unwrap();
        self.write(writes);
        id
    }

    /// A 40 mm square plate of 10 mm that reaches `extent` from XY.
    fn plate(extent: ExtrudeExtent) -> Self {
        let mut part = Self::default();
        let sketch = part.draw(json!({"action":"create","plane":"xy","name":"Outline"}));
        part.draw(
            json!({"action":"rectangle","sketch":sketch,"anchor":"center",
            "xy_mm":[0,0],"width_mm":40,"height_mm":40}),
        );
        let plate = part.add(json!({"action":"extrude","name":"Plate","sketch":sketch,
            "mode":"new_body","depth_mm":10}));
        part.write(vec![Tx::Edit {
            step_id: plate,
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(extent)),
        }]);
        part
    }

    /// The same Part whose last hole is saved without a drill.
    fn with_old_hole(&self) -> Self {
        let mut writes = self.writes.clone();
        let Some(Tx::Create(step)) = writes.last_mut() else {
            panic!("the hole is the last step");
        };
        let ModelingOperation::Hole(hole) = &mut step.operation else {
            panic!("a hole");
        };
        hole.drill = None;
        let mut old = Self::default();
        old.write(writes);
        old
    }

    /// What an assistant reads about the step `made`: what is wrong with it, and that it changed
    /// nothing.
    fn reply(&self, made: Uuid) -> (Option<String>, Vec<String>) {
        let registry = modules::registry();
        let mut project = Project::new();
        let view = project.create_view(&registry).unwrap();
        let mut changes = ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut changes, "/Part".try_into().unwrap())
            .primary;
        for tx in &self.writes {
            changes.push(Change::new_transaction::<ModelingModule>(data, tx.clone()));
        }
        project.apply_changes(changes, &registry).unwrap();
        let view = Arc::new(project.create_view(&registry).unwrap());
        let cache = ModelCache::new(modules::kinds());
        let idle = without_effect(&cache, &view, data, &BTreeSet::from([made])).unwrap();
        (
            complaint(&view, data, &self.data.build(), made),
            idle.into_iter().map(|(_, message)| message).collect(),
        )
    }
}

/// The names of every face and edge.
fn names(model: &BuiltModel) -> Vec<String> {
    let faces = model.shape.faces().map(|f| Shape::from_face(&f));
    let edges = model.shape.edges().map(|e| Shape::from_edge(&e));
    let mut names: Vec<String> = faces
        .chain(edges)
        .map(|s| format!("{:?}", model.names.name_of(&s)))
        .collect();
    names.sort();
    names
}

#[test]
fn a_through_hole_goes_through_a_part_above_below_and_around_its_plane() {
    let extents = [
        ExtrudeExtent::Blind { depth: 10.0 },
        ExtrudeExtent::Blind { depth: -10.0 },
        ExtrudeExtent::Symmetric { depth: 10.0 },
        // Off its plane on either side.
        ExtrudeExtent::TwoSides {
            start: -5.0,
            end: 15.0,
        },
        ExtrudeExtent::TwoSides {
            start: 15.0,
            end: -5.0,
        },
    ];
    for extent in extents {
        let mut part = Part::plate(extent.clone());
        let hole = part.add(json!({"action":"through_hole","name":"Bores","plane":"xy",
            "centers_mm":[[-8,3],[9,-5]],"diameter_mm":4}));
        let model = part.data.build();
        assert!(model.errors.is_empty(), "{:?}", model.errors);
        let left = 40.0 * 40.0 * 10.0 - 2.0 * PI * 4.0 * 10.0;
        let volume = model.shape.volume();
        assert!((volume - left).abs() < 1e-3, "{extent:?}: {volume}");
        assert_eq!(part.reply(hole), (None, vec![]), "{extent:?}");

        let old = part.with_old_hole();
        assert_eq!(old.reply(hole), (None, vec![]), "{extent:?}");
        assert_eq!(names(&old.data.build()), names(&model), "{extent:?}");
    }
}

#[test]
fn a_through_hole_beside_the_part_is_reported() {
    let mut part = Part::plate(ExtrudeExtent::Blind { depth: 10.0 });
    let hole = part.add(json!({"action":"through_hole","name":"Bore","plane":"xy",
        "centers_mm":[[60,0]],"diameter_mm":4}));
    let (_, idle) = part.reply(hole);
    assert_eq!(
        idle,
        ["This hole removes nothing, since there is no material where it drills."]
    );
}
