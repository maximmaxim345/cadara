//! How the cache builds an assembly: placing the built models of its sources,
//! and the instances and joints it reports besides its model.

use crate::kind::{Kind, KindBuild};
use crate::{Build, OthersDraft, Shown};
use assembly_module::assembly::Assembly;
use assembly_module::build::{BuiltAssembly, SourceError, Sources, WrittenAssembly};
use assembly_module::flexible::PlacedWith;
use assembly_module::session::ShownSession;
use assembly_module::AssemblyModule;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{Reader, Writer};
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::sync::Arc;

/// The kind of Assembly documents, whose data the assembly module holds.
/// Its build keeps the [`BuiltAssembly`] in [`Shown::output`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AssemblyKind;

impl Kind for AssemblyKind {
    fn module(&self) -> ModuleId {
        ModuleId::from_module::<AssemblyModule>()
    }

    fn build(&self, cx: &KindBuild<'_>) -> Result<Shown, SourceError> {
        let assembly = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .ok_or(SourceError::Missing)?;
        let persistent = assembly.persistent();
        if let Build::Others(id) = cx.build {
            let draft = OthersDraft::of(cx.view.untracked(), cx.data, id);
            let Some(OthersDraft::Assembly(draft)) = draft else {
                return Err(SourceError::Missing);
            };
            return Ok(shown_of(persistent.build_others(draft, cx.inputs)));
        }
        let mut session = if cx.shown() {
            session(cx.view.untracked(), cx.data)
        } else {
            None
        };
        let hidden;
        let hidden_inside;
        match (session.as_mut(), cx.hosted_way()) {
            (Some(shown), Some([instance])) => {
                hidden = shown.hidden.iter().copied().chain([*instance]).collect();
                shown.hidden = &hidden;
            }
            (Some(shown), Some(way)) => {
                let inside = shown.hidden_inside.iter().cloned();
                hidden_inside = inside.chain([way.to_vec()]).collect();
                shown.hidden_inside = &hidden_inside;
            }
            _ => {}
        }
        let persistent = assembly.persistent();
        let flexed = cx.with.flexible.map(|flexible| persistent.flexed(flexible));
        let assembly = cx.cache.with_sources_started(
            cx.view.untracked(),
            cx.data,
            flexed.as_deref().unwrap_or(persistent),
            cx.build.showing(),
            || {
                cx.with.flexible.map_or_else(
                    || persistent.build_shown(session, cx.inputs),
                    |flexible| persistent.build_flexed(flexible, session, cx.inputs),
                )
            },
        );
        Ok(shown_of(assembly))
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        let session = view.open_data_by_id::<AssemblyModule>(data)?.session_data;
        Some(
            session.draft.is_none()
                && session.drag.is_empty()
                && session.animated.is_empty()
                && session.hidden.is_empty()
                && session.hidden_inside.is_empty()
                && session.exploded.is_none(),
        )
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        session(built, data) == session(view, data)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) {
            if session {
                let _ = assembly.session_data();
            } else {
                let _ = assembly.persistent();
            }
        }
    }

    fn empty(&self) -> Shown {
        struct Nothing;
        impl Sources for Nothing {
            fn built(
                &self,
                _data: DataId,
                _with: PlacedWith<'_>,
            ) -> Result<Arc<BuiltModel>, SourceError> {
                Err(SourceError::Missing)
            }
        }
        shown_of(Assembly::default().build_shown(None, &Nothing))
    }

    fn write(&self, shown: &Shown, writer: &mut Writer) -> serde_json::Value {
        let assembly = shown
            .output::<BuiltAssembly>()
            .expect("an assembly's build keeps its assembly");
        serde_json::to_value(assembly.write(writer)).expect("a written assembly serializes to JSON")
    }

    fn read_written(&self, written: serde_json::Value, reader: &Reader) -> Option<Shown> {
        let written: WrittenAssembly = serde_json::from_value(written).ok()?;
        Some(shown_of(written.read(reader)?))
    }
}

fn shown_of(assembly: BuiltAssembly) -> Shown {
    Shown::with(Arc::clone(&assembly.model), Arc::new(assembly))
}

/// What a shown build of the assembly reads of its session, which leaves out a draft's undo history.
fn session(view: &ProjectView, data: DataId) -> Option<ShownSession<'_>> {
    Some(
        view.open_data_by_id::<AssemblyModule>(data)?
            .session_data
            .shown(),
    )
}
