//! What a named view of an Assembly shows and cuts: the hidden instances, the sections that cut
//! and the exploded view (`docs/specs/named-views.md` section 2).

use crate::assembly::Assembly;
use crate::explosion::{Exploded, Extent};
use crate::session::{AssemblySession, SessionChange};
use crate::user_data::{AssemblyUserData, UserChange};
use crate::AssemblyModule;
use modeling_module::section_view::SectionView;
use modeling_module::view_state::{recall_sections, stored_sections};
use render_setup::{Recalled, ViewKind};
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
    /// `None` when the parts show together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exploded: Option<ViewExploded>,
}

/// The exploded view a named view shows. It names the one in the assembly's data, so an edit of
/// that shows in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewExploded {
    pub explosion: Uuid,
    /// How far apart, as [`Extent::Amount`] counts it.
    pub amount: u16,
}

impl ViewExploded {
    /// What `exploded` shows of `assembly`, `None` when that is the parts together or an
    /// exploded view the Explode dialog has not added yet. The steps the dialog shows up to its
    /// open one count as all of them.
    fn of(assembly: &Assembly, exploded: Exploded) -> Option<Self> {
        assembly.explosion(exploded.explosion)?;
        let amount = exploded.extent.amount().unwrap_or(Extent::FULL);
        (amount > 0).then_some(Self {
            explosion: exploded.explosion,
            amount,
        })
    }

    #[must_use]
    pub fn shown(self) -> Exploded {
        Exploded {
            explosion: self.explosion,
            extent: Extent::Amount(self.amount.min(Extent::FULL)),
        }
    }
}

impl AssemblyViewState {
    /// What `user` and `session` show and cut of `assembly`, with the copies recalls of the
    /// `saved` states made stored as the sections they copy.
    #[must_use]
    pub fn of(
        assembly: &Assembly,
        user: &AssemblyUserData,
        session: &AssemblySession,
        saved: &[(Uuid, serde_json::Value)],
    ) -> Self {
        let saved = saved.iter().filter_map(|(view, state)| {
            let state: Self = serde_json::from_value(state.clone()).ok()?;
            Some((*view, state.sections))
        });
        Self {
            hidden: user.hidden.clone(),
            sections: stored_sections(&user.sections, saved),
            exploded: session
                .exploded
                .and_then(|exploded| ViewExploded::of(assembly, exploded)),
        }
    }
}

impl ViewKind for AssemblyModule {
    fn view_state(
        assembly: &Assembly,
        user: &AssemblyUserData,
        session: &AssemblySession,
        saved: &[(Uuid, serde_json::Value)],
    ) -> serde_json::Value {
        serde_json::to_value(AssemblyViewState::of(assembly, user, session, saved))
            .unwrap_or_default()
    }

    fn recall(
        user: &AssemblyUserData,
        view: Uuid,
        name: &str,
        state: serde_json::Value,
    ) -> Result<Recalled<Self>, serde_json::Error> {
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
        let exploded = state.exploded.map(ViewExploded::shown);
        Ok(Recalled {
            user: changes,
            session: vec![SessionChange::Explode(exploded)],
        })
    }
}
