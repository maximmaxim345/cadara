use super::{body_is_empty, WalkState};
use crate::body::{FileColor, Given};
use crate::operation::import::{self, FilePart, Import};
use crate::step_error::{ImportError, StepWarning};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom::Transformation;
use occara::shape::{Compound, Shape};
use occara::step::{StepSolid, StepTree, TreeContent};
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
        let solids = match &import.part {
            None => file_solids(tree),
            Some(part) => match part_solids(tree, part) {
                Ok(solids) => solids,
                Err(error) => {
                    self.fail(step, error);
                    return;
                }
            },
        };
        for message in warnings(import, tree) {
            self.warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: None,
            });
        }
        // Meshing writes into shapes, so every walk gets its own copy of the cached ones.
        let Ok(copies) = solids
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
        for ((body, solid), shape) in (0..).zip(solids).zip(copies) {
            name_solid(&mut self.names, step, body, &shape);
            let given = Given {
                label: solid.name,
                color: solid.color.map(|color| FileColor {
                    color,
                    file: import.file_name.clone(),
                }),
            };
            self.bodies
                .give(imported(step, SubshapeKind::Face, body, 0), given);
            compound.add(&shape);
        }
        self.body = compound.build();
    }
}

/// Every solid of a file where the file places it.
fn file_solids(tree: &StepTree) -> Vec<StepSolid> {
    tree.flat.solids.clone()
}

/// The solids of `part` where the part has them.
fn part_solids(tree: &StepTree, part: &FilePart) -> Result<Vec<StepSolid>, ImportError> {
    let product = part.of(tree).ok_or(ImportError::MissingPart)?;
    let TreeContent::Part { solids, .. } = &product.content else {
        return Err(ImportError::MissingPart);
    };
    if solids.is_empty() {
        return Err(ImportError::NoSolids);
    }
    solids
        .iter()
        .map(|solid| {
            let shape = if part.scale.is_one() {
                solid.shape.clone()
            } else {
                let scaling = Transformation::scaling(part.scale.factor());
                solid
                    .shape
                    .transform_op(&scaling)
                    .shape()
                    .map_err(|_| ImportError::Kernel)?
            };
            Ok(StepSolid {
                shape,
                name: product.name.clone(),
                color: solid.color,
            })
        })
        .collect()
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
    let product = import.part.as_ref().map(|part| part.of(tree));
    let skipped = product.map_or(tree.flat.skipped, |product| {
        match product.map(|product| &product.content) {
            Some(TreeContent::Part { skipped, .. }) => *skipped,
            _ => 0,
        }
    });
    if skipped > 0 {
        messages.push(format!(
            "Shells or faces outside of solids were left out: {skipped}."
        ));
    }
    // The Assembly an imported part comes with notes the files it lacks.
    if import.part.is_none() && !tree.missing_files.is_empty() {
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
