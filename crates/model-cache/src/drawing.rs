//! How the cache builds a drawing: as nothing. A drawing has no shape of its own, and the lines
//! of its views come from [`crate::ModelCache::view_lines`] of what they show.

use crate::kind::{Kind, KindBuild};
use crate::Shown;
use assembly_module::build::SourceError;
use drawing_module::DrawingModule;
use modeling_module::persistent_data::PersistentData;
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::sync::Arc;

/// The kind of Drawing documents, whose data the drawing module holds.
#[derive(Debug, Clone, Copy, Default)]
pub struct DrawingKind;

impl Kind for DrawingKind {
    fn module(&self) -> ModuleId {
        ModuleId::from_module::<DrawingModule>()
    }

    fn build(&self, cx: &KindBuild<'_>) -> Result<Shown, SourceError> {
        cx.view.module_of(cx.data).ok_or(SourceError::Missing)?;
        Ok(self.empty())
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        view.module_of(data).map(|_| true)
    }

    fn same_session(&self, _built: &ProjectView, _view: &ProjectView, _data: DataId) -> bool {
        true
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, _session: bool) {
        let _ = view.module_of(data);
    }

    fn empty(&self) -> Shown {
        Shown::new(Arc::new(PersistentData::default().build()))
    }
}
