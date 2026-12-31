//! How the cache builds a part: through the walk cache of the part, up to
//! an open draft, and with the parameter overrides of an instance.

use crate::inputs::{Chain, Inputs};
use crate::kind::{Kind, KindBuild};
use crate::{Build, ModelCache, OthersDraft, Shown};
use assembly_module::build::SourceError;
use assembly_module::AssemblyModule;
use modeling_module::persistent_data::{BuiltModel, PersistentData, WALKED};
use modeling_module::session_data::{BeforeDraft, Rollback, ShownSession, Splice};
use modeling_module::ModelingModule;
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// The kind of Part documents, whose data the modeling module holds.
#[derive(Debug, Clone, Copy, Default)]
pub struct PartKind;

impl Kind for PartKind {
    fn module(&self) -> ModuleId {
        ModuleId::from_module::<ModelingModule>()
    }

    fn build(&self, cx: &KindBuild<'_>) -> Result<Shown, SourceError> {
        let (cache, data, inputs) = (cx.cache, cx.data, cx.inputs);
        let part = cx
            .view
            .open_data_by_id::<ModelingModule>(data)
            .ok_or(SourceError::Missing)?;
        let mut session = if cx.shown() {
            session(cx.view.untracked(), data)
        } else {
            None
        };
        if let Some(session) = session.as_mut().filter(|_| cx.build == Build::RolledBack) {
            session.draft = None;
        }
        let placed;
        let overrides = match cx.build {
            Build::InPlace { host, instance, .. } => {
                placed = cx
                    .view
                    .open_data_by_id::<AssemblyModule>(host)
                    .and_then(|assembly| {
                        Some(assembly.persistent().instance(instance)?.overrides.clone())
                    })
                    .ok_or(SourceError::Missing)?;
                &placed
            }
            _ => cx.with.overrides,
        };
        let overridden = matches!(
            cx.build,
            Build::Overridden(_) | Build::DraftedOverridden(_) | Build::InPlace { .. }
        )
        .then(|| part.persistent_part(WALKED).overridden(overrides));
        let persistent = overridden
            .as_ref()
            .unwrap_or_else(|| part.persistent_part(WALKED));
        let walk = cache.walk_of(data);
        let others = match cx.build {
            Build::Others(id) => {
                let draft = OthersDraft::of(cx.view.untracked(), data, id);
                let Some(OthersDraft::Part(draft)) = draft else {
                    return Err(SourceError::Missing);
                };
                Some(draft)
            }
            _ => None,
        };
        // A walk already running on the cache keeps its steps there, and this one goes beside it.
        // An overridden build and one of somebody else's draft walk aside, so the part's own walk
        // keeps its own values and steps.
        let walking = if overridden.is_some() || others.is_some() {
            None
        } else {
            let lent = cache.lent_walks(data);
            let walking = walk.join().borrowing(lent);
            Some(if cx.build == Build::Between {
                walking.bare()
            } else {
                walking
            })
        };
        let drafted = cx
            .build
            .drafted()
            .then(|| self::session(cx.view.untracked(), data)?.draft)
            .flatten();
        let model = if let Some(draft) = others {
            let session = ShownSession {
                draft: Some(draft.shown()),
                rollback: Rollback::End,
                hidden_parts: &BTreeSet::new(),
                handle_drag: false,
            };
            persistent.build_shown_cached(session, inputs, &walk.beside())
        } else if let Some(draft) = drafted {
            persistent.build_drafted(draft, inputs, walking.as_ref())
        } else if cx.build.before_draft() {
            let before =
                crate::before_draft(cx.view.untracked(), data).ok_or(SourceError::Missing)?;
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
        if cx.build != Build::Between {
            cx.prepare(&model);
        }
        drop(walking);
        Ok(Shown::new(Arc::new(model)))
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        let session = view.open_data_by_id::<ModelingModule>(data)?.session_data;
        Some(
            session.draft.is_none()
                && session.rollback == Rollback::End
                && session.hidden_parts.is_empty(),
        )
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        session(built, data) == session(view, data)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
            if session {
                let _ = part.session_data();
            } else {
                let _ = part.persistent_part(WALKED);
            }
        }
    }

    fn empty(&self) -> Shown {
        Shown::new(Arc::new(PersistentData::default().build()))
    }
}

impl ModelCache {
    /// The part `data` of `view` as it stands before its step `step`, on the steps its last build
    /// here walked alike. Keeps nothing, so call it right after [`Self::built`] of the part.
    #[must_use]
    pub fn before_step(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        step: Uuid,
    ) -> Option<BuiltModel> {
        let part = view.open_data_by_id::<ModelingModule>(data)?;
        let (tracked, _) = TrackedProjectView::new(Arc::clone(view));
        let chain = Chain::default();
        let inputs = Inputs::new(self, data, None, false, view, &tracked, &chain);
        let before = BeforeDraft {
            step,
            splice: Splice::Replace,
            hidden_parts: &BTreeSet::new(),
        };
        let walk = self.walk_of(data);
        let walking = walk.beside();
        Some(
            part.persistent
                .build_before_draft(before, &inputs, Some(&walking)),
        )
    }
}

/// What a shown build of the part reads of its session, which leaves out a draft's undo history.
fn session(view: &ProjectView, data: DataId) -> Option<ShownSession<'_>> {
    Some(
        view.open_data_by_id::<ModelingModule>(data)?
            .session_data
            .shown(),
    )
}
