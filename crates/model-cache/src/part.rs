//! How the cache builds a part: through the walk cache of the part, up to
//! an open draft, and with the parameter overrides of an instance.

use crate::inputs::Inputs;
use crate::{Build, Built, ModelCache, Shown};
use assembly_module::build::SourceError;
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::PersistentData;
use modeling_module::session_data::{Rollback, ShownSession};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView, TrackedProjectView};
use std::sync::Arc;

pub fn build(
    cache: &ModelCache,
    tracked: &TrackedProjectView,
    data: DataId,
    build: Build,
    overrides: &ParameterOverrides,
    inputs: &Inputs,
) -> Option<Built> {
    let part = tracked.open_data_by_id::<ModelingModule>(data)?;
    let session = if build == Build::Shown {
        session(tracked.untracked(), data)
    } else {
        None
    };
    let overridden =
        matches!(build, Build::Overridden(_)).then(|| part.persistent().overridden(overrides));
    let persistent = overridden.as_ref().unwrap_or_else(|| part.persistent());
    let walk = cache.walk_of(data);
    // A walk of another view running on the cache keeps this one from it instead of waiting.
    // An overridden build walks aside, so the part's own walk keeps its own values.
    let walking = if overridden.is_some() {
        None
    } else {
        walk.try_walk()
    };
    let model = if build == Build::BeforeDraft {
        let Some(before) = crate::before_draft(tracked.untracked(), data) else {
            return Some(Err(SourceError::Missing));
        };
        persistent.build_before_draft(before, inputs, walking.as_ref())
    } else {
        match (session, &walking) {
            (Some(session), Some(walking)) => {
                persistent.build_shown_cached(session, inputs, walking)
            }
            (Some(session), None) => persistent.build_shown(session, inputs),
            (_, Some(walking)) => persistent.build_cached(inputs, walking),
            (_, None) => persistent.build_with(inputs),
        }
    };
    inputs.walked();
    cache.prepare(&model);
    drop(walking);
    Some(Ok(Shown::new(Arc::new(model))))
}

/// What a shown build of the part reads of its session.
pub fn session(view: &ProjectView, data: DataId) -> Option<ShownSession<'_>> {
    Some(
        view.open_data_by_id::<ModelingModule>(data)?
            .session_data
            .shown(),
    )
}

pub fn plain_session(view: &ProjectView, data: DataId) -> Option<bool> {
    let session = view.open_data_by_id::<ModelingModule>(data)?.session_data;
    Some(
        session.draft.is_none()
            && session.rollback == Rollback::End
            && session.hidden_parts.is_empty(),
    )
}

/// Reads the persistent data of the part, or its session data for `session`, through `view`.
pub fn read(view: &TrackedProjectView, data: DataId, session: bool) -> bool {
    let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
        return false;
    };
    if session {
        let _ = part.session_data();
    } else {
        let _ = part.persistent();
    }
    true
}

pub fn empty(view: &ProjectView, data: DataId) -> Option<Shown> {
    view.open_data_by_id::<ModelingModule>(data)?;
    Some(Shown::new(Arc::new(PersistentData::default().build())))
}
