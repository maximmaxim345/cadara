use crate::{KindState, KindView, NamedView, RenderSetupChange, RenderSetupModule};
use module::{DataSection, Module};
use project::{LogPayload, Project};
use uuid::Uuid;

/// The user changes a module of a kind writes to its own user data.
pub type UserArgs<M> = <<M as Module>::PersistentUserData as DataSection>::Args;

/// The changes a module of a kind writes to its own session.
pub type SessionArgs<M> = <<M as Module>::SessionData as DataSection>::Args;

/// The changes that make a user see what a view shows, none of them seen by anyone else.
#[derive(Debug, Clone)]
pub struct Recalled<M: Module> {
    pub user: Vec<UserArgs<M>>,
    /// What the kind keeps for the session only.
    pub session: Vec<SessionArgs<M>>,
}

/// A module of a document kind whose views save and recall what shows and cuts.
///
/// The render setup knows no kind: the module of a document's primary data writes the state of
/// its views from its data, the user's own data and the session, and applies it back on a recall.
pub trait ViewKind: Module {
    /// What shows and what cuts in `user` and `session` of a document holding `data`, as this
    /// module's own JSON.
    ///
    /// `saved` holds the states the views of the project were ever saved with, each with its
    /// view's id. What a recall of one put into `user` as a copy is stored as what it copies,
    /// so a view saved from a recalled one holds no copies.
    fn view_state(
        data: &Self::PersistentData,
        user: &Self::PersistentUserData,
        session: &Self::SessionData,
        saved: &[(Uuid, serde_json::Value)],
    ) -> serde_json::Value;

    /// The changes that make `user` show `state` of the view `view` named `name`, which this
    /// version of the module wrote or migrated.
    ///
    /// # Errors
    /// Returns an error when `state` does not read as this module's view state.
    fn recall(
        user: &Self::PersistentUserData,
        view: Uuid,
        name: &str,
        state: serde_json::Value,
    ) -> Result<Recalled<Self>, serde_json::Error>;

    /// Upgrades `state`, written at version `from`, by one version.
    fn migrate_view_state(_from_version: u32, _state: &mut serde_json::Value) {}
}

/// Why a view does not recall in a document of a kind.
#[derive(Debug, thiserror::Error)]
pub enum RecallError {
    #[error("The view was saved in a document of another kind.")]
    OtherKind,
    #[error("The view was saved by a newer Hinagata. Update Hinagata to recall it.")]
    Newer,
    #[error("The view could not be read: {0}.")]
    Unreadable(#[from] serde_json::Error),
}

/// A number of a view is infinite or not a number, which a saved file can not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("The view holds a number that is not finite, so it was not saved.")]
pub struct NotFinite;

/// What shows and cuts in `user` and `session` of a document of `project` holding `data`, in the
/// terms of `M`, to save in a view.
///
/// # Errors
/// Returns an error when a number of the state is not finite.
pub fn kind_view<M: ViewKind>(
    project: &Project,
    data: &M::PersistentData,
    user: &M::PersistentUserData,
    session: &M::SessionData,
) -> Result<KindView, NotFinite> {
    let state = M::view_state(data, user, session, &saved_states::<M>(project));
    // JSON writes a number that is not finite as `null`, which does not read back.
    M::recall(user, Uuid::nil(), "", state.clone()).map_err(|_| NotFinite)?;
    Ok(KindView {
        module: M::uuid(),
        version: M::version(),
        state: KindState(state),
    })
}

/// The states of kind `M` the views of `project` were ever saved with, newest first, each with
/// its view's id: a user can still show the copies of a state an update replaced since.
fn saved_states<M: ViewKind>(project: &Project) -> Vec<(Uuid, serde_json::Value)> {
    let changes = project.log().iter().rev().flat_map(|entry| {
        let changes = match entry.payload() {
            LogPayload::Changes(changes) => changes.as_slice(),
            _ => &[],
        };
        changes.iter().rev()
    });
    changes
        .filter_map(|change| {
            let (view, content) = match change.transaction::<RenderSetupModule>()?.1 {
                RenderSetupChange::AddView { view, .. } => (view.id, &view.content),
                RenderSetupChange::SetContent { id, content } => (*id, content),
                _ => return None,
            };
            Some((view, readable_state::<M>(&content.shown).ok()?))
        })
        .collect()
}

/// The state of `shown`, migrated to this version of `M`.
fn readable_state<M: ViewKind>(shown: &KindView) -> Result<serde_json::Value, RecallError> {
    if shown.module != M::uuid() {
        return Err(RecallError::OtherKind);
    }
    if shown.version > M::version() {
        return Err(RecallError::Newer);
    }
    let mut state = shown.state.0.clone();
    for from in shown.version..M::version() {
        M::migrate_view_state(from, &mut state);
    }
    Ok(state)
}

/// The changes that make `user` show what `view` shows, migrating its state first.
///
/// # Errors
/// Returns an error when another kind or a newer version of `M` wrote the view, or its state
/// does not read.
pub fn recall_changes<M: ViewKind>(
    user: &M::PersistentUserData,
    view: &NamedView,
) -> Result<Recalled<M>, RecallError> {
    let state = readable_state::<M>(&view.content.shown)?;
    Ok(M::recall(user, view.id, &view.name, state)?)
}

/// The id a copy of the section `section` of the view `view` takes among the user's sections.
#[must_use]
pub fn section_copy_id(view: Uuid, section: Uuid) -> Uuid {
    Uuid::new_v5(&view, section.as_bytes())
}
