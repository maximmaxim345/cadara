//! What a named view of a Part shows and cuts: the user's shown and hidden steps and parts and
//! the sections that cut (`docs/specs/named-views.md` section 2).

use crate::body::PartId;
use crate::persistent_data::PersistentData;
use crate::persistent_user_data::{PersistentUserData, UserChange};
use crate::section_view::{SectionChange, SectionView};
use crate::session_data::SessionData;
use crate::ModelingModule;
use render_setup::{section_copy_id, Recalled, ViewKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// As many sections as cut the view at once.
pub const CUTTING_SECTIONS: usize = 6;

/// The view state of a Part, in the types its user data uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartViewState {
    #[serde(default)]
    pub step_visibility: BTreeMap<Uuid, bool>,
    #[serde(default)]
    pub hidden_parts: BTreeSet<PartId>,
    #[serde(default)]
    pub sections: Vec<SectionView>,
}

impl PartViewState {
    /// What `user` shows and cuts, with the copies recalls of the `saved` states made stored as
    /// the sections they copy.
    #[must_use]
    pub fn of(user: &PersistentUserData, saved: &[(Uuid, serde_json::Value)]) -> Self {
        let saved = saved.iter().filter_map(|(view, state)| {
            let state: Self = serde_json::from_value(state.clone()).ok()?;
            Some((*view, state.sections))
        });
        Self {
            step_visibility: user.step_visibility.clone(),
            hidden_parts: user.hidden_parts.clone(),
            sections: stored_sections(&user.sections, saved),
        }
    }
}

/// The sections of `sections` that cut the view.
#[must_use]
pub fn shown_sections(sections: &[SectionView]) -> Vec<SectionView> {
    sections
        .iter()
        .filter(|s| s.shown)
        .take(CUTTING_SECTIONS)
        .cloned()
        .collect()
}

/// The sections of `sections` that cut the view, as a view stores them.
///
/// A copy a recall made of a section of one of the `saved` views, each with its sections, newest
/// first, takes that section's id and name back, so saving what a recall shows never stores a
/// copy of a copy.
#[must_use]
pub fn stored_sections(
    sections: &[SectionView],
    saved: impl Iterator<Item = (Uuid, Vec<SectionView>)>,
) -> Vec<SectionView> {
    let mut originals: BTreeMap<Uuid, (Uuid, String)> = BTreeMap::new();
    for (view, sections) in saved {
        for section in sections {
            originals
                .entry(section_copy_id(view, section.id))
                .or_insert((section.id, section.name));
        }
    }
    let shown = shown_sections(sections);
    let mut taken: BTreeSet<Uuid> = shown
        .iter()
        .map(|section| section.id)
        .filter(|id| !originals.contains_key(id))
        .collect();
    shown
        .into_iter()
        .map(|section| match originals.get(&section.id) {
            Some((original, name)) => {
                // Shown beside its original or another copy of it, it is a section of its own.
                let mut id = *original;
                while !taken.insert(id) {
                    id = section_copy_id(section.id, id);
                }
                SectionView {
                    id,
                    name: name.clone(),
                    ..section
                }
            }
            None => section,
        })
        .collect()
}

/// The section changes that show the copies of the `sections` of the view `view` named `name`
/// and hide every other section of `user`.
///
/// A copy is named after the view, followed by the section's own name in brackets when the
/// view cuts with several.
#[must_use]
pub fn recall_sections(
    user: &[SectionView],
    view: Uuid,
    name: &str,
    sections: Vec<SectionView>,
) -> Vec<SectionChange> {
    let several = sections.len() > 1;
    let copies: Vec<SectionView> = sections
        .into_iter()
        .map(|section| SectionView {
            id: section_copy_id(view, section.id),
            name: if several {
                format!("{name} ({})", section.name)
            } else {
                name.to_string()
            },
            shown: true,
            ..section
        })
        .collect();
    let hide = user
        .iter()
        .filter(|s| s.shown && !copies.iter().any(|copy| copy.id == s.id))
        .map(|s| SectionView {
            shown: false,
            ..s.clone()
        });
    let show = copies
        .iter()
        .filter(|copy| user.iter().all(|s| s != *copy))
        .cloned();
    hide.chain(show).map(SectionChange::Set).collect()
}

impl ViewKind for ModelingModule {
    fn view_state(
        _data: &PersistentData,
        user: &PersistentUserData,
        _session: &SessionData,
        saved: &[(Uuid, serde_json::Value)],
    ) -> serde_json::Value {
        serde_json::to_value(PartViewState::of(user, saved)).unwrap_or_default()
    }

    fn recall(
        user: &PersistentUserData,
        view: Uuid,
        name: &str,
        state: serde_json::Value,
    ) -> Result<Recalled<Self>, serde_json::Error> {
        let state: PartViewState = serde_json::from_value(state)?;
        let mut changes: Vec<UserChange> = user
            .step_visibility
            .keys()
            .filter(|id| !state.step_visibility.contains_key(id))
            .map(|id| UserChange::SetStepVisibility(*id, None))
            .collect();
        changes.extend(
            state
                .step_visibility
                .iter()
                .filter(|(id, shown)| user.step_visibility.get(id) != Some(shown))
                .map(|(id, shown)| UserChange::SetStepVisibility(*id, Some(*shown))),
        );
        changes.extend(
            user.hidden_parts
                .difference(&state.hidden_parts)
                .map(|part| UserChange::SetPartHidden(part.clone(), false)),
        );
        changes.extend(
            state
                .hidden_parts
                .difference(&user.hidden_parts)
                .map(|part| UserChange::SetPartHidden(part.clone(), true)),
        );
        changes.extend(
            recall_sections(&user.sections, view, name, state.sections)
                .into_iter()
                .map(UserChange::Section),
        );
        Ok(Recalled {
            user: changes,
            session: Vec::new(),
        })
    }
}
