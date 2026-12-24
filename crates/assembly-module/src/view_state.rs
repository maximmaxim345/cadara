//! What a named view of an Assembly shows and cuts: the hidden instances and the sections that
//! cut (`docs/specs/named-views.md` section 2).

use crate::user_data::{AssemblyUserData, UserChange};
use crate::AssemblyModule;
use modeling_module::section_view::SectionView;
use modeling_module::view_state::{recall_sections, stored_sections};
use render_setup::ViewKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The view state of an Assembly, in the types its user data uses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssemblyViewState {
    #[serde(default)]
    pub hidden: BTreeSet<Uuid>,
    #[serde(default)]
    pub sections: Vec<SectionView>,
}

impl AssemblyViewState {
    /// What `user` shows and cuts, with the copies recalls of the `saved` states made stored as
    /// the sections they copy.
    #[must_use]
    pub fn of(user: &AssemblyUserData, saved: &[(Uuid, serde_json::Value)]) -> Self {
        let saved = saved.iter().filter_map(|(view, state)| {
            let state: Self = serde_json::from_value(state.clone()).ok()?;
            Some((*view, state.sections))
        });
        Self {
            hidden: user.hidden.clone(),
            sections: stored_sections(&user.sections, saved),
        }
    }
}

impl ViewKind for AssemblyModule {
    fn view_state(
        user: &AssemblyUserData,
        saved: &[(Uuid, serde_json::Value)],
    ) -> serde_json::Value {
        serde_json::to_value(AssemblyViewState::of(user, saved)).unwrap_or_default()
    }

    fn recall(
        user: &AssemblyUserData,
        view: Uuid,
        name: &str,
        state: serde_json::Value,
    ) -> Result<Vec<UserChange>, serde_json::Error> {
        let state: AssemblyViewState = serde_json::from_value(state)?;
        let mut changes: Vec<UserChange> = user
            .hidden
            .difference(&state.hidden)
            .map(|id| UserChange::SetHidden(*id, false))
            .collect();
        changes.extend(
            state
                .hidden
                .difference(&user.hidden)
                .map(|id| UserChange::SetHidden(*id, true)),
        );
        changes.extend(
            recall_sections(&user.sections, view, name, state.sections)
                .into_iter()
                .map(UserChange::Section),
        );
        Ok(changes)
    }
}
