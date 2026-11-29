use super::{body_is_empty, WalkState};
use crate::operation::shell::Shell;
use crate::step_error::ShellError;
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use occara::shape::{Face, Shape, ShapeHistory};
use uuid::Uuid;

impl WalkState<'_> {
    pub(super) fn apply_shell(&mut self, step: Uuid, shell: &Shell) {
        if shell.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, ShellError::NoBody);
            return;
        }
        let (chosen, unresolved) = self.names.resolve_each(&shell.faces, Shape::as_face);
        if unresolved {
            self.fail(step, ShellError::MissingFace);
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
            let error = if hollow(shell.thickness / 10.0).is_some() {
                ShellError::TooThick
            } else if picked.iter().any(|face| face.has_holes()) {
                // The kernel builds no wall around a blind hole or boss in an opened face.
                ShellError::FaceWithHoles
            } else if picked.iter().any(|face| {
                Shape::from_face(face)
                    .edges()
                    .any(|edge| self.body.is_smooth_edge(&edge))
            }) {
                // The kernel offsets no face tangent to an opened one.
                ShellError::SmoothOpening
            } else {
                ShellError::Kernel
            };
            self.fail(step, error);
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
        let mut offsets: Vec<(Face, Face)> = Vec::new();
        for (face, name) in &sources {
            let parents: Vec<TopoName> = name.clone().into_iter().collect();
            for generated in builder.generated(face) {
                if let (Some(inner), Some(kept)) = (generated.as_face(), face.as_face()) {
                    offsets.push((inner, kept));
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
        self.preview_offset(step, &offsets, shell.thickness.abs());
        self.body = result;
    }
}
