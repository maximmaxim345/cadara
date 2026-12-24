use super::{body_is_empty, WalkState};
use crate::operation::import::{self, Import};
use crate::step_error::{ImportError, StepWarning};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Compound, Shape};
use occara::step::StepTree;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_import(&mut self, step: Uuid, import: &Import) {
        let Some(attachment) = self.sources.attachment(import.attachment) else {
            self.fail(step, ImportError::MissingFile);
            return;
        };
        let contents = import.contents(&attachment);
        let tree = match import::solids_of(&contents) {
            Ok(tree) => tree,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        let model = &tree.flat;
        for message in warnings(import, tree) {
            self.warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: None,
            });
        }
        // Meshing writes into shapes, so every walk gets its own copy of the cached ones.
        let Ok(copies) = model
            .solids
            .iter()
            .map(|solid| solid.shape.deep_copy())
            .collect::<Result<Vec<_>, _>>()
        else {
            self.fail(step, ImportError::Kernel);
            return;
        };
        let mut compound = Compound::builder();
        if !body_is_empty(&self.body) {
            compound.add(&self.body);
        }
        for ((body, solid), shape) in (0..).zip(&model.solids).zip(copies) {
            name_solid(&mut self.names, step, body, &shape);
            if let Some(label) = &solid.name {
                self.bodies
                    .label(imported(step, SubshapeKind::Face, body, 0), label.clone());
            }
            compound.add(&shape);
        }
        self.body = compound.build();
    }
}

/// What `import` lacks of its file or reads wrong.
fn warnings(import: &Import, tree: &StepTree) -> Vec<String> {
    let mut messages = Vec::new();
    if tree.distorts && !import.placed_as_written {
        messages.push(
            "The file mirrors or scales parts and they came in wrong. Import the file again to correct them."
                .to_owned(),
        );
    }
    if tree.flat.skipped > 0 {
        messages.push(format!(
            "Shells or faces outside of solids were left out: {}.",
            tree.flat.skipped
        ));
    }
    if !tree.missing_files.is_empty() {
        messages.push(format!(
            "Parts in other files were left out: {}.",
            tree.missing_files.join(", ")
        ));
    }
    messages
}

const fn imported(step: Uuid, kind: SubshapeKind, body: u32, index: u32) -> TopoName {
    TopoName {
        step,
        kind,
        tag: NameTag::Imported { body, index },
        parents: vec![],
    }
}

/// Names every face, edge and vertex of `solid` by its position in it.
fn name_solid(names: &mut NameRegistry, step: Uuid, body: u32, solid: &Shape) {
    let faces = solid.faces().map(|f| Shape::from_face(&f));
    let edges = solid.edges().map(|e| Shape::from_edge(&e));
    let vertices = solid.vertices().map(|v| Shape::from_vertex(&v));
    for (index, face) in (0..).zip(faces) {
        names.insert(imported(step, SubshapeKind::Face, body, index), face);
    }
    for (index, edge) in (0..).zip(edges) {
        names.insert(imported(step, SubshapeKind::Edge, body, index), edge);
    }
    for (index, vertex) in (0..).zip(vertices) {
        names.insert(imported(step, SubshapeKind::Vertex, body, index), vertex);
    }
}
