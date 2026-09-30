use super::{body_is_empty, WalkState, REF_TOLERANCE};
use crate::built_model::RepairTransactionHint;
use crate::operation::shell::Shell;
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use occara::shape::{Face, Shape, ShapeHistory};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_shell(&mut self, step: Uuid, shell: &Shell) {
        if shell.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, "A shell has no body to hollow.");
            return;
        }
        let mut unresolved = false;
        let mut chosen: Vec<Face> = Vec::new();
        for r in &shell.faces {
            let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
            let live: Vec<Face> = resolved.iter().filter_map(|s| s.as_face()).collect();
            // Resolved shapes of any other kind count as unresolved.
            if live.is_empty() || live.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            chosen.extend(live);
        }
        if unresolved {
            self.fail_repairable(
                step,
                "A shell reference could not be resolved after rebuilding.",
                RepairTransactionHint::ShellFaces,
            );
        }
        if chosen.is_empty() {
            return;
        }
        let picked: Vec<&Face> = chosen.iter().collect();
        let hollow = |thickness: f64| {
            let mut builder = self.body.shell();
            builder.faces_to_remove(&picked).offset(thickness);
            let result = builder.build().ok()?;
            // OCCT falls back to a zero offset without an error when it cannot offset, keeping the face count.
            (result.faces().count() != self.body.faces().count()).then_some((builder, result))
        };
        let Some((builder, result)) = hollow(shell.thickness) else {
            // Thin walls that do build mean the thickness is the input to change.
            let message = if hollow(shell.thickness / 10.0).is_some() {
                "The walls are too thick for this body. Try a smaller thickness."
            } else {
                "The shell failed for this body. Try a smaller thickness or other faces."
            };
            self.fail(step, message);
            return;
        };
        // Capture source face names before the remap.
        let sources: Vec<(Shape, Option<TopoName>)> = self
            .body
            .faces()
            .map(|f| {
                let sub = Shape::from_face(&f);
                let name = self.names.name_of(&sub).cloned();
                (sub, name)
            })
            .collect();
        // Removed faces are reported as modified into the opening rim, so
        // the history remap carries their names onto the rim faces.
        self.names.apply_history(&builder, &result);
        // Kept faces generate their inner offset counterpart.
        for (face, name) in &sources {
            let parents: Vec<TopoName> = name.clone().into_iter().collect();
            for generated in builder.generated(face) {
                if generated.as_face().is_some() {
                    self.names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::ShellInnerFace,
                            parents: parents.clone(),
                        },
                        generated,
                    );
                }
            }
        }
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }
}
