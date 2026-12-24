//! Editing the part of an instance in place, inside the Assembly's tab.

use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::build::SourceError;
use assembly_module::AssemblyModule;
use uuid::Uuid;
use workspace::Read;

impl AssemblyWorkspace {
    /// Why the source of instance `id` can't be edited in place, `None` when it can.
    pub(crate) fn in_place_blocker(cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        let instance = Self::assembly(cx).instance(id)?;
        if let Some(reason) = Self::deleted_source(cx, id) {
            return Some(reason);
        }
        if instance.kept.is_some() {
            return Some("Follow changes first".into());
        }
        let source = instance.source;
        if cx.view.open_data_by_id::<AssemblyModule>(source).is_some() {
            return Some(format!(
                "Open {} to edit its parts in place",
                Self::source_name(cx, source)
            ));
        }
        Self::placed_part(cx, source)
            .is_none()
            .then(|| SourceError::Missing.to_string())
    }

    /// Asks the shell to edit the source of instance `id` in place, while no draft is open.
    pub(crate) fn edit_in_place(cx: &mut Cx<'_>, id: Uuid) {
        if Self::draft(&cx.read()).is_some() || Self::in_place_blocker(&cx.read(), id).is_some() {
            return;
        }
        Self::put_together(cx, "place parts");
        cx.request(workspace::Request::EditInPlace { instance: id });
    }
}
