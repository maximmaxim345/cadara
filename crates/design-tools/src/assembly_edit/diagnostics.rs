//! Evidence kept inside the desktop. Reports name only the direct placement or joint.
use super::{
    Arc, Assembly, AssemblyModule, BuiltAssembly, DataId, Error, JointError, ModelCache,
    ProjectView, Uuid,
};
use assembly_module::{build::SourceError, host_of, motion_link::LinkError, pattern::PatternError};
use modeling_module::step_error::InputError;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Failures {
    joints: Vec<(Uuid, Option<usize>, JointError)>,
    positions: Vec<(Vec<Uuid>, Uuid, Position)>,
    omitted: Vec<(Vec<Uuid>, Uuid, Omission)>,
}

#[derive(PartialEq)]
enum Omission {
    /// What a placement of this data lacks.
    Source(Option<DataId>, SourceError),
    Pattern(PatternError),
    Input(InputError),
}

#[derive(Default, PartialEq)]
struct Position {
    joint: Option<JointError>,
    link: Option<LinkError>,
}

/// Whether an Assembly in `view` models the part `data`, and none did in `other`. It starts
/// without a body, which breaks nothing.
#[must_use]
pub fn is_new_part(view: &ProjectView, other: &ProjectView, data: DataId) -> bool {
    host_of(view, data).is_some() && host_of(other, data).is_none()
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

    /// Leaves out the placements without a body in `view` of a part that is new since `other`.
    #[must_use]
    pub fn without_new_parts(mut self, view: &ProjectView, other: &ProjectView) -> Self {
        self.omitted.retain(|(_, _, why)| {
            !matches!(why, Omission::Source(Some(source), SourceError::Empty)
                if is_new_part(view, other, *source))
        });
        self
    }

    pub fn placements(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.positions.iter().map(|(path, _, _)| path[0])
    }

    /// Placements with missing sources, missing copies or a missing input
    /// that left the previous number in use.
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

    fn record_positions(
        &mut self,
        parent: &BuiltAssembly,
        placement: Uuid,
        inner: &BuiltAssembly,
        path: &[Uuid],
    ) {
        // A rigid source can already have broken constraints. A flexible
        // placement can add its own or move a joint off its requested pose.
        // Report each failure once, whichever combination the builder records.
        let mut positions = BTreeMap::<Uuid, Position>::new();
        for (id, error) in &inner.joint_errors {
            positions.entry(*id).or_default().joint = Some(error.clone());
        }
        for (id, error) in &inner.link_errors {
            positions.entry(*id).or_default().link = Some(error.clone());
        }
        for (placed, id) in &parent.position_failures {
            if placed.as_slice() == [placement] {
                positions.entry(*id).or_default();
            }
        }
        self.positions.extend(
            positions
                .into_iter()
                .map(|(id, why)| (path.to_vec(), id, why)),
        );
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
            let mut parts = built.model.occurrences.iter();
            let data = parts
                .find(|part| part.id == placement)
                .map(|part| part.data);
            let placed = data.and_then(|data| view.open_data_by_id::<AssemblyModule>(data));
            let source = |id| Some(placed.as_ref()?.persistent.instance(id)?.source);
            // Empty sources can disappear without a propagated build failure.
            // Keep the full path private so swapping one failure for another
            // under the same placement still invalidates an edit.
            for &(id, error) in &inner.instance_errors {
                if matches!(error, SourceError::Empty | SourceError::Fails) {
                    self.omitted
                        .push((path.clone(), id, Omission::Source(source(id), error)));
                }
            }
            // The originals can still build when the pattern places no copies.
            for &(id, error) in &inner.pattern_errors {
                self.omitted
                    .push((path.clone(), id, Omission::Pattern(error)));
            }
            // A failed expression keeps the last value, even a pattern count.
            for (id, error) in &inner.input_errors {
                self.omitted
                    .push((path.clone(), *id, Omission::Input(error.clone())));
            }
            self.record_positions(built, placement, inner, path);
            self.collect_nested(cache, view, inner, path)?;
            path.pop();
            Ok(())
        })
    }
}
