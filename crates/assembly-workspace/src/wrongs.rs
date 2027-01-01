//! What failed or may be wrong in the assembly and in what it places, as its Export and 3D print
//! dialogs and its Parts rows say it.

use crate::{words, AssemblyWorkspace, ViewCx};
use project::DataId;
use std::collections::HashMap;
use uuid::Uuid;
use workspace_kit::export::left_out_lines;
use workspace_kit::wrongs::{name_in, wrong_inside, wrong_with, Doubt, Failure, Hidden, Wrong};

impl AssemblyWorkspace {
    /// What is wrong with the assembly and with those of its parts `holds` accepts.
    fn wrongs(&self, cx: &ViewCx<'_>, hidden: Hidden, holds: impl Fn(Uuid) -> bool) -> Vec<Wrong> {
        let built = self.built(cx);
        built.map_or_default(|built| wrong_with(cx.view, self.data, &built.model, hidden, holds))
    }

    /// What fails in the assembly `instance` places only in parts hidden inside it here.
    pub(crate) fn failures_hidden_in(&self, cx: &ViewCx<'_>, instance: Uuid) -> Vec<Failure> {
        let shown = self.wrongs(cx, Hidden::Picked, |id| id == instance);
        let all = self.wrongs(cx, Hidden::Told, |id| id == instance);
        let hidden = all.into_iter().filter(|wrong| !shown.contains(wrong));
        hidden
            .filter_map(|wrong| match wrong {
                Wrong::Failure(failure) => Some(failure),
                Wrong::Doubt(_) | Wrong::LeftOut(_) => None,
            })
            .collect()
    }

    /// What the file of the parts `written` accepts lacks or may have wrong, a line each, besides
    /// the parts that fail, which [`Self::failure_gaps`] says with their reasons. Only a file of
    /// `whole` parts holds how they stand to each other.
    pub(crate) fn wrong_gaps(
        &self,
        cx: &ViewCx<'_>,
        written: impl Fn(Uuid) -> bool,
        whole: bool,
    ) -> Vec<String> {
        let wrongs = self.wrongs(cx, Hidden::Picked, written).into_iter();
        let lines = wrongs.flat_map(|wrong| match wrong {
            Wrong::Failure(Failure::Step { .. } | Failure::Instance { .. }) => Vec::new(),
            Wrong::Doubt(Doubt::Steps { .. }) => wrong.lines(cx.view),
            _ if !whole => Vec::new(),
            Wrong::Failure(failure) => vec![self.failure_gap(cx, failure)],
            Wrong::Doubt(Doubt::Snap { assembly, joint }) if assembly == self.data => {
                vec![words::assembly_gap_snap(name_in(cx.view, assembly, joint))]
            }
            Wrong::Doubt(Doubt::Axis { assembly, pattern }) if assembly == self.data => {
                vec![words::assembly_gap_axis(name_in(
                    cx.view, assembly, pattern,
                ))]
            }
            Wrong::Doubt(_) => wrong.lines(cx.view),
            Wrong::LeftOut(left_out) => left_out_lines(&left_out),
        });
        lines.collect()
    }

    /// What `failure` does to the file, with why when it is one of this assembly's own.
    fn failure_gap(&self, cx: &ViewCx<'_>, failure: Failure) -> String {
        let own = |assembly: DataId, id: Uuid, why: Option<String>| {
            let why = why.filter(|_| assembly == self.data)?;
            Some((name_in(cx.view, assembly, id), why))
        };
        let gap = match failure {
            Failure::Joint { assembly, joint } => own(assembly, joint, self.joint_error(cx, joint))
                .map(|(joint, why)| words::assembly_gap_joint(joint, why)),
            Failure::Link { assembly, link } => own(assembly, link, self.link_error(cx, link))
                .map(|(link, why)| words::assembly_gap_joint(link, why)),
            Failure::Pattern { assembly, pattern } => {
                own(assembly, pattern, self.pattern_error(cx, pattern))
                    .map(|(pattern, why)| words::assembly_gap_pattern(pattern, why))
            }
            Failure::Positions { assembly, instance } => {
                let placed = Self::assembly(cx).instance(instance);
                let why = placed.and_then(|placed| self.position_failure(cx, placed));
                own(assembly, instance, why)
                    .map(|(part, why)| words::assembly_gap_positions(part, why))
            }
            Failure::Input { assembly, of } => own(assembly, of, self.input_error(cx, of))
                .map(|(name, why)| words::assembly_gap_input(name, why)),
            Failure::Step { .. } | Failure::Instance { .. } => None,
        };
        gap.unwrap_or_else(|| failure.text(cx.view))
    }

    fn input_error(&self, cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let built = self.built(cx)?;
        let mut errors = built.input_errors.iter();
        let (_, error) = errors.find(|(of, _)| *of == id)?;
        Some(error.to_string())
    }

    /// What is wrong inside what each row places, for [`Self::instance_error`] and
    /// [`Self::instance_warning`]. Worked out once for all rows, of which there may be thousands.
    pub(crate) fn wrongs_inside(&self, cx: &ViewCx<'_>) -> HashMap<Uuid, Inside> {
        let Some(built) = self.built(cx) else {
            return HashMap::new();
        };
        let inside = wrong_inside(cx.view, &built.model).into_iter();
        inside
            .map(|(instance, wrongs)| (instance, Inside::of(cx, wrongs)))
            .collect()
    }
}

/// What a row says of the assembly or part it places, a line each. The parts that fail in it are in
/// [`AssemblyWorkspace::failure_lines`].
#[derive(Default)]
pub struct Inside {
    /// The joints, links, patterns and formulas that fail.
    pub failed: Vec<String>,
    /// The steps, joints and patterns that may be wrong.
    pub doubted: Vec<String>,
}

impl Inside {
    fn of(cx: &ViewCx<'_>, wrongs: Vec<Wrong>) -> Self {
        let mut inside = Self::default();
        for wrong in wrongs {
            match wrong {
                Wrong::Failure(
                    failure @ (Failure::Joint { .. }
                    | Failure::Positions { .. }
                    | Failure::Link { .. }
                    | Failure::Pattern { .. }
                    | Failure::Input { .. }),
                ) => inside.failed.push(failure.text(cx.view)),
                Wrong::Doubt(doubt) => inside.doubted.push(doubt.text(cx.view)),
                // The row says the first two from elsewhere. Of a damaged file its part tells, and
                // the dialogs that write a file.
                Wrong::Failure(Failure::Step { .. } | Failure::Instance { .. })
                | Wrong::LeftOut(_) => {}
            }
        }
        inside
    }
}
