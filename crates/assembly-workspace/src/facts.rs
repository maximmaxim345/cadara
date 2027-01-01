//! What a guided lesson can ask about the assembly.

use crate::{AssemblyWorkspace, ViewCx};
use assembly_module::build::SourceError;
use assembly_module::joint::Joint;
use assembly_module::session::{DraftItem, DraftOrigin};
use std::collections::BTreeSet;
use uuid::Uuid;
use workspace::Facts;

impl AssemblyWorkspace {
    /// The assembly as it is stored, without the item in an open dialog and what fails to build.
    pub(crate) fn lesson_facts(&self, cx: &ViewCx<'_>) -> Facts {
        let assembly = Self::assembly(cx);
        let dialog = Self::draft(cx).map(|open| match (&open.draft.item, &open.draft.origin) {
            (DraftItem::Joint(_), _) => "Joint",
            (DraftItem::Instance(_), DraftOrigin::New(())) => "Insert",
            (DraftItem::Instance(_), _) => "Move",
            (DraftItem::Pattern(_), _) => "Pattern",
            (DraftItem::Explosion(_), _) => "Explode",
            (DraftItem::MotionLink(_), _) => "Motion link",
        });
        let built = self.built(cx);
        let failed = |id| {
            built.as_ref().is_some_and(|built| {
                built.joint_errors.iter().any(|(joint, _)| *joint == id)
                    || built.instance_errors.iter().any(|(part, _)| *part == id)
            })
        };
        let gone = built.as_ref().and_then(|built| {
            let mut errors = built.instance_errors.iter();
            errors.find(|(_, error)| *error == SourceError::Missing)
        });
        let placed = assembly.instances().iter().filter(|part| !failed(part.id));
        let (turning, stiff): (Vec<&Joint>, Vec<&Joint>) = assembly
            .joints()
            .iter()
            .filter(|joint| !failed(joint.id))
            .partition(|joint| joint.kind.turns());
        #[allow(clippy::cast_possible_truncation)]
        let thousandths = |joint: &&Joint| (joint.angle_deg * 1000.0).round() as i64;
        Facts {
            started: !assembly.instances().is_empty() || dialog.is_some(),
            dialog,
            deselected: self.deselected_actions(cx),
            offered: self
                .suggestion_bar(cx)
                .map_or_default(|bar| bar.labels().map(str::to_owned).collect()),
            placed: assembly.instances().len(),
            instances: placed.count(),
            joined: most_joined(turning.iter().chain(&stiff).copied()),
            gone: gone.map(|(id, _)| Self::instance_name(cx, *id)),
            stiff_joint: stiff.first().map(|joint| joint.name.clone()),
            turn: turning.first().map(thousandths),
            ..Facts::default()
        }
    }

    /// The labels of the actions the bar offers once nothing is selected, empty while nothing is.
    fn deselected_actions(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let selected = self.selected_joint(cx).is_some()
            || Self::selected_instance(cx).is_some()
            || Self::several_selected(cx);
        if !selected || !self.bar_shown(cx) {
            return Vec::new();
        }
        let offered = Self::empty_suggestions(cx).into_iter();
        offered.map(|suggestion| suggestion.label).collect()
    }
}

/// How many parts the largest group that `joints` hold together has, 0 without a joint.
fn most_joined<'a>(joints: impl Iterator<Item = &'a Joint>) -> usize {
    let mut groups: Vec<BTreeSet<Uuid>> = Vec::new();
    for joint in joints {
        let snaps = [&joint.first, &joint.second];
        let mut group: BTreeSet<Uuid> = snaps.into_iter().flatten().map(|s| s.instance).collect();
        groups.retain(|other| {
            let apart = other.is_disjoint(&group);
            if !apart {
                group.extend(other);
            }
            apart
        });
        groups.push(group);
    }
    groups.iter().map(BTreeSet::len).max().unwrap_or(0)
}
