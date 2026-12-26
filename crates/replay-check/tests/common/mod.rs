//! What tests of project views share.

use annotations::AnnotationsModule;
use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use modeling_module::ModelingModule;
use module::Module;
use project::ProjectView;
use render_setup::RenderSetupModule;
use std::collections::BTreeMap;

/// The persistent and user data of every data of module `M` in `view`, by id.
fn data_of<M: Module>(
    view: &ProjectView,
) -> BTreeMap<project::DataId, (&M::PersistentData, &M::PersistentUserData)> {
    view.open_data_by_type::<M>()
        .map(|data| (data.id, (data.persistent, data.persistent_user)))
        .collect()
}

/// Whether `a` and `b` hold the same folders, documents and data.
pub fn same(a: &ProjectView, b: &ProjectView) -> bool {
    let documents = |view: &ProjectView| -> BTreeMap<_, _> {
        view.documents()
            .map(|d| (d.id, (d.path().cloned(), d.primary(), d.data().to_vec())))
            .collect()
    };
    let only_known_modules = |view: &ProjectView| {
        view.documents().all(|d| {
            d.data().iter().all(|id| {
                view.open_data_by_id::<ModelingModule>(*id).is_some()
                    || view.open_data_by_id::<AssemblyModule>(*id).is_some()
                    || view.open_data_by_id::<DrawingModule>(*id).is_some()
                    || view.open_data_by_id::<RenderSetupModule>(*id).is_some()
                    || view.open_data_by_id::<AnnotationsModule>(*id).is_some()
            })
        })
    };
    assert!(
        only_known_modules(a) && only_known_modules(b),
        "every data is a part, an assembly, a drawing, a render setup or comments"
    );
    a.folders() == b.folders()
        && documents(a) == documents(b)
        && data_of::<ModelingModule>(a) == data_of::<ModelingModule>(b)
        && data_of::<AssemblyModule>(a) == data_of::<AssemblyModule>(b)
        && data_of::<DrawingModule>(a) == data_of::<DrawingModule>(b)
        && data_of::<RenderSetupModule>(a) == data_of::<RenderSetupModule>(b)
        && data_of::<AnnotationsModule>(a) == data_of::<AnnotationsModule>(b)
}
