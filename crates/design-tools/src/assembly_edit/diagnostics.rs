//! Evidence kept inside the desktop. Reports name only the direct placement or joint.
use super::{Arc, Assembly, BuiltAssembly, Error, JointError, ModelCache, ProjectView, Uuid};
use assembly_module::{build::SourceError, motion_link::LinkError};

#[derive(Default)]
pub struct Failures {
    joints: Vec<(Uuid, Option<usize>, JointError)>,
    positions: Vec<Position>,
    omitted: Vec<(Vec<Uuid>, Uuid, SourceError)>,
}

#[derive(PartialEq)]
struct Position {
    path: Vec<Uuid>,
    failed: Uuid,
    joint: Option<JointError>,
    link: Option<LinkError>,
}

impl Failures {
    /// Collect the problems that already exist in this assembly and its placements.
    ///
    /// # Errors
    /// Returns an error if a nested assembly cannot be built.
    pub fn collect(
        cache: &ModelCache,
        view: &Arc<ProjectView>,
        assembly: &Assembly,
        built: &BuiltAssembly,
    ) -> Result<Self, Error> {
        let mut failures = Self::default();
        for (id, error) in &built.joint_errors {
            failures.record_joint(assembly, built, *id, error);
        }
        failures.collect_nested(cache, view, built, &mut Vec::new())?;
        Ok(failures)
    }

    pub fn placements(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.positions.iter().map(|p| p.path[0])
    }

    pub fn omitted_placements(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.omitted.iter().map(|(path, _, _)| path[0])
    }

    /// Compare the result of a proposed edit with the original build.
    ///
    /// # Errors
    /// Reports the first new joint, placement or motion failure.
    pub fn check(&self, before: &Self) -> Result<(), Error> {
        if let Some((_, _, error)) = self.joints.iter().find(|e| !before.joints.contains(e)) {
            return Err(super::joint_error(error));
        }
        if super::new(&before.omitted, &self.omitted) {
            return Err(super::problem(texts::untranslated(
                "A nested placement is incomplete. Inspect the source assembly.",
            )));
        }
        if super::new(&before.positions, &self.positions) {
            return Err(super::problem(texts::untranslated(
                "A position or link cannot hold. Inspect the motion ratios and joint limits.",
            )));
        }
        Ok(())
    }

    // Solving stops on the first missing snap. Record the sides independently so
    // losing the other one is a new error and restoring either is a partial repair.
    fn record_joint(
        &mut self,
        assembly: &Assembly,
        built: &BuiltAssembly,
        id: Uuid,
        error: &JointError,
    ) {
        let joint = assembly
            .joint(id)
            .filter(|_| matches!(error, JointError::MissingPart | JointError::Snap(_)));
        let count = self.joints.len();
        if let Some(joint) = joint {
            for (side, snap) in [&joint.first, &joint.second].into_iter().enumerate() {
                let Some(snap) = snap else { continue };
                let frame = built
                    .model
                    .occurrences
                    .iter()
                    .find(|o| o.id == snap.instance)
                    .ok_or(JointError::MissingPart)
                    .and_then(|part| snap.frame_on(part).map_err(JointError::from));
                if let Err(why) = frame {
                    self.joints.push((id, Some(side), why));
                }
            }
        }
        if self.joints.len() == count {
            self.joints.push((id, None, error.clone()));
        }
    }

    fn collect_nested(
        &mut self,
        cache: &ModelCache,
        view: &Arc<ProjectView>,
        built: &BuiltAssembly,
        path: &mut Vec<Uuid>,
    ) -> Result<(), Error> {
        // The builder attributes only new failures to flexible placements.
        // Visit each source as placed, including rigid ones, and count a failure
        // once where it occurs, ignoring copies propagated up a flexible chain.
        super::each_subassembly(cache, view, built, |placement, inner| {
            path.push(placement);
            // Empty sources can disappear without a propagated build failure.
            // Keep the full path private so swapping one failure for another
            // under the same placement still invalidates an edit.
            for &(id, error) in &inner.instance_errors {
                if matches!(error, SourceError::Empty | SourceError::Fails) {
                    self.omitted.push((path.clone(), id, error));
                }
            }
            for (_, failed) in built
                .position_failures
                .iter()
                .filter(|(p, _)| p.as_slice() == [placement])
            {
                let joint = inner.joint_errors.iter().find(|(id, _)| id == failed);
                let link = inner.link_errors.iter().find(|(id, _)| id == failed);
                self.positions.push(Position {
                    path: path.clone(),
                    failed: *failed,
                    joint: joint.map(|(_, why)| why.clone()),
                    link: link.map(|(_, why)| why.clone()),
                });
            }
            self.collect_nested(cache, view, inner, path)?;
            path.pop();
            Ok(())
        })
    }
}
