//! How the cache builds an assembly: placing the built models of its sources,
//! and the instances and joints it reports besides its model.

use crate::inputs::Inputs;
use crate::{Built, ModelCache, Shown};
use assembly_module::assembly::Assembly;
use assembly_module::build::{BuiltAssembly, SourceError, Sources, WrittenAssembly};
use assembly_module::session::ShownSession;
use assembly_module::AssemblyModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::transfer::{Reader, Writer};
use project::{DataId, ProjectView, TrackedProjectView};
use std::sync::Arc;

pub fn build(
    cache: &ModelCache,
    tracked: &TrackedProjectView,
    data: DataId,
    shown: bool,
    inputs: &Inputs,
) -> Option<Built> {
    let assembly = tracked.open_data_by_id::<AssemblyModule>(data)?;
    let session = if shown {
        session(tracked.untracked(), data)
    } else {
        None
    };
    let persistent = assembly.persistent();
    let assembly = cache.with_sources_started(tracked.untracked(), data, persistent, || {
        persistent.build_shown(session, inputs)
    });
    cache.prepare(&assembly.model);
    Some(Ok(shown_of(assembly)))
}

fn shown_of(assembly: BuiltAssembly) -> Shown {
    Shown::with(Arc::clone(&assembly.model), Arc::new(assembly))
}

/// What a shown build of the assembly reads of its session.
pub fn session(view: &ProjectView, data: DataId) -> Option<ShownSession<'_>> {
    Some(
        view.open_data_by_id::<AssemblyModule>(data)?
            .session_data
            .shown(),
    )
}

pub fn plain_session(view: &ProjectView, data: DataId) -> Option<bool> {
    let session = view.open_data_by_id::<AssemblyModule>(data)?.session_data;
    Some(
        session.draft.is_none()
            && session.drag.is_none()
            && session.animated.is_empty()
            && session.hidden.is_empty(),
    )
}

/// Reads the persistent data of the assembly, or its session data for `session`, through `view`.
pub fn read(view: &TrackedProjectView, data: DataId, session: bool) -> bool {
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
        return false;
    };
    if session {
        let _ = assembly.session_data();
    } else {
        let _ = assembly.persistent();
    }
    true
}

pub fn empty(view: &ProjectView, data: DataId) -> Option<Shown> {
    struct Nothing;
    impl Sources for Nothing {
        fn built(
            &self,
            _data: DataId,
            _overrides: &ParameterOverrides,
        ) -> Result<Arc<BuiltModel>, SourceError> {
            Err(SourceError::Missing)
        }
    }
    view.open_data_by_id::<AssemblyModule>(data)?;
    Some(shown_of(Assembly::default().build_shown(None, &Nothing)))
}

/// The assembly `shown` holds as the worker sends it, `None` when it holds none.
pub fn write(shown: &Shown, writer: &mut Writer) -> Option<WrittenAssembly> {
    Some(shown.output::<BuiltAssembly>()?.write(writer))
}

pub fn read_written(written: WrittenAssembly, reader: &Reader) -> Option<Shown> {
    Some(shown_of(written.read(reader)?))
}
