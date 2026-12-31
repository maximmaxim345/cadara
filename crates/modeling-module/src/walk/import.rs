use super::{body_is_empty, WalkState};
use crate::body::{FileColor, Given};
use crate::operation::import::names::{BodyNames, FileName};
use crate::operation::import::{self, Damage, Import, ImportNames};
use crate::step_error::{ImportError, LeftOut, StepWarning};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Compound, OperationError, Shape};
use occara::step::{StepSolid, StepTree, TreeContent};
use std::collections::BTreeSet;
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_import(&mut self, step: Uuid, import: &Import) {
        let Some(attachment) = self.sources.attachment(import.attachment) else {
            self.fail(step, ImportError::MissingFile);
            return;
        };
        let contents = import.contents(&attachment);
        let solids = match import::solids(&contents, import.part.as_ref()) {
            Ok(solids) => solids,
            Err(error) => {
                if matches!(
                    error,
                    ImportError::Numbers
                        | ImportError::Damaged
                        | ImportError::TooSlow
                        | ImportError::NoMemory
                ) {
                    self.names.note_damaged(step, BTreeSet::new());
                }
                self.fail(step, error);
                return;
            }
        };
        let names = match self.import_names(import, &solids) {
            Ok(names) => names,
            Err(error) => {
                self.fail(step, error);
                return;
            }
        };
        if solids.iter().any(StepSolid::is_damaged) {
            let brought_in = (names.iter().zip(&solids)).filter(|(_, solid)| !solid.is_damaged());
            let bodies = brought_in.filter_map(|(names, _)| Some(names.identity()?.body));
            self.names.note_damaged(step, bodies.collect());
        }
        let tree = contents.as_ref().as_ref().ok();
        let left_out = tree.map_or_default(|tree| left_out(import, tree, &solids));
        for (message, only_here) in tree.map_or_default(|tree| warnings(import, tree, &left_out)) {
            self.warnings.push(StepWarning {
                step,
                message,
                accept: vec![],
                pick_again: None,
                only_here,
            });
        }
        self.left_out
            .extend(Some(left_out).filter(|left_out| !left_out.is_empty()));
        let whole = (names.iter().zip(&solids)).filter(|(_, solid)| !solid.is_damaged());
        // Meshing writes into shapes, so every walk gets its own copy of the cached ones.
        let Ok(copies) = whole
            .map(|(names, solid)| Ok((names, solid, solid.shape.deep_copy()?)))
            .collect::<Result<Vec<_>, OperationError>>()
        else {
            self.fail(step, ImportError::Kernel);
            return;
        };
        let mut compound = Compound::builder();
        if !body_is_empty(&self.body) {
            compound.add(&self.body);
        }
        for (names, solid, shape) in copies {
            name_solid(&mut self.names, step, names, &shape);
            if let Some(first) = names.faces.iter().next() {
                let face = |name| imported(step, SubshapeKind::Face, name);
                let given = Given {
                    label: solid.name.clone(),
                    color: solid.color.map(|color| FileColor {
                        color,
                        file: import.file_name.clone(),
                    }),
                };
                self.bodies.give(face(first), given);
                if let Some(seed) = names.seed {
                    self.bodies.identify(face(first), face(seed));
                }
            }
            compound.add(&shape);
        }
        self.body = compound.build();
    }

    /// The names of `solids`, by position until the file of `import` was replaced.
    fn import_names(
        &self,
        import: &Import,
        solids: &import::Solids,
    ) -> Result<Vec<BodyNames>, ImportError> {
        let shapes = || solids.iter().map(|solid| &solid.shape);
        let Some(id) = import.names else {
            let names = ImportNames::by_position(shapes());
            return Ok(names.of(shapes()).ok_or(ImportError::Names)?.to_vec());
        };
        let file = self
            .sources
            .attachment(id)
            .ok_or(ImportError::MissingFile)?;
        let saved = ImportNames::saved_in(&file);
        let names = saved.as_ref().as_ref().and_then(|names| names.of(shapes()));
        Ok(names.ok_or(ImportError::Names)?.to_vec())
    }
}

/// What `import` reads wrong of its file or lacks, `left_out` of it, each with
/// [`StepWarning::only_here`].
fn warnings(import: &Import, tree: &StepTree, left_out: &LeftOut) -> Vec<(String, bool)> {
    let mut messages = Vec::new();
    if tree.distorts && !import.placed_as_written {
        let wrong = "The file mirrors or scales parts and they came in wrong. Use Replace file\u{2026} with the same file to correct them.";
        messages.push((wrong.to_owned(), false));
    }
    let product = import.part.as_ref().map(|part| part.of(tree));
    let skipped = product.map_or(tree.flat.skipped, |product| {
        match product.map(|product| &product.content) {
            Some(TreeContent::Part { skipped, .. }) => *skipped,
            _ => 0,
        }
    });
    if skipped > 0 {
        let left_out = format!("Shells or faces outside of solids were left out: {skipped}.");
        messages.push((left_out, true));
    }
    // The Assembly an imported part comes with notes the files it lacks.
    if import.part.is_none() && !tree.missing_files.is_empty() {
        let elsewhere = tree.missing_files.join(", ");
        messages.push((
            format!("Parts in other files were left out: {elsewhere}."),
            true,
        ));
    }
    let damages = import::damages(&left_out.damaged, &left_out.misplaced);
    messages.extend(damages.into_iter().map(|damage| (damage, true)));
    messages
}

/// What `import` lacks of its file, `solids` being those it brings in. A step of one part doesn't
/// use where the file places it.
fn left_out(import: &Import, tree: &StepTree, solids: &import::Solids) -> LeftOut {
    let whole = |names: &Vec<String>| match import.part {
        None => names.clone(),
        Some(_) => Vec::new(),
    };
    LeftOut {
        file: import.file_name.clone(),
        damaged: Damage::of(solids, &whole(&tree.unmade)),
        misplaced: whole(&tree.misplaced),
        other_files: whole(&tree.missing_files),
    }
}

const fn imported(step: Uuid, kind: SubshapeKind, name: FileName) -> TopoName {
    TopoName {
        step,
        kind,
        tag: NameTag::Imported {
            body: name.body,
            index: name.index,
        },
        parents: vec![],
    }
}

/// Names every face, edge and vertex of `solid`.
fn name_solid(names: &mut NameRegistry, step: Uuid, body: &BodyNames, solid: &Shape) {
    let faces = solid.faces().map(|f| Shape::from_face(&f));
    let edges = solid.edges().map(|e| Shape::from_edge(&e));
    let vertices = solid.vertices().map(|v| Shape::from_vertex(&v));
    for (name, face) in body.faces.iter().zip(faces) {
        names.insert(imported(step, SubshapeKind::Face, name), face);
    }
    for (name, edge) in body.edges.iter().zip(edges) {
        names.insert(imported(step, SubshapeKind::Edge, name), edge);
    }
    for (name, vertex) in body.vertices.iter().zip(vertices) {
        names.insert(imported(step, SubshapeKind::Vertex, name), vertex);
    }
}
