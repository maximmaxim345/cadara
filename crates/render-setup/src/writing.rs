use crate::{NamedView, NotFinite, RenderSetup, RenderSetupChange, RenderSetupModule, ViewContent};
use project::fixed::{RENDER_SETUP, RENDER_SETUP_MODULE};
use project::{
    ApplyError, Change, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView,
    ProjectViewError,
};
use uuid::Uuid;

/// The render setup data of `document`, `None` before its first view.
#[must_use]
pub fn setup_id(view: &ProjectView, document: DocumentId) -> Option<DataId> {
    view.open_document(document)?
        .data()
        .iter()
        .copied()
        .find(|data| view.module_of(*data) == Some(RENDER_SETUP_MODULE))
}

/// The render setup of `document`, `None` before its first view.
#[must_use]
pub fn setup(view: &ProjectView, document: DocumentId) -> Option<&RenderSetup> {
    let id = setup_id(view, document)?;
    Some(view.open_data_by_id::<RenderSetupModule>(id)?.persistent)
}

/// A planned save of a view: the render setup's creation on the first view, applied outside
/// every tab's undo, then the view itself.
#[derive(Debug)]
pub struct PlannedSave {
    /// The render setup data, which `ensure` creates when nothing the branch keeps does.
    pub data: DataId,
    /// Creates the render setup, written in an entry scoped to `data`.
    pub ensure: Option<ChangeBuilder>,
    /// Adds the view, written in the entry the tab undoes.
    pub changes: ChangeBuilder,
    pub view: Uuid,
    pub name: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("The document to save the view in is not in the project.")]
    UnknownDocument,
    #[error(transparent)]
    NotFinite(#[from] NotFinite),
    #[error(transparent)]
    View(#[from] ProjectViewError),
    #[error(transparent)]
    Apply(#[from] ApplyError),
}

/// Plans saving `content` as a new view of `document` under the next default name.
///
/// # Errors
/// Returns an error when `document` is not in `view` or a number of `content` is not finite.
pub fn plan_save(
    project: &Project,
    view: &ProjectView,
    document: DocumentId,
    content: ViewContent,
) -> Result<PlannedSave, SaveError> {
    view.open_document(document)
        .ok_or(SaveError::UnknownDocument)?;
    if !content.is_finite() {
        return Err(NotFinite.into());
    }
    let existing = setup_id(view, document);
    let data = existing.unwrap_or_else(|| project.fixed_id(Some(document), RENDER_SETUP));
    // The view needs the data also when the Undo of a merge takes back what made it.
    let ensure = (existing.is_none() || !project.keeps_data(data)).then(|| {
        let mut cb = ChangeBuilder::from(view);
        cb.push(Change::EnsureData {
            id: data,
            module: RENDER_SETUP_MODULE,
            owner: Some(document),
            purpose: RENDER_SETUP.to_string(),
        });
        cb
    });
    let (number, name) = setup(view, document).map_or_else(
        || RenderSetup::default().next_name(),
        RenderSetup::next_name,
    );
    let id = Uuid::new_v4();
    let mut changes = ChangeBuilder::from(view);
    changes.push(Change::new_transaction::<RenderSetupModule>(
        data,
        RenderSetupChange::AddView {
            view: NamedView {
                id,
                name: name.clone(),
                content,
            },
            number,
        },
    ));
    Ok(PlannedSave {
        data,
        ensure,
        changes,
        view: id,
        name,
    })
}

/// Saves `content` as a new view of `document`, the view itself into the undo history of
/// `scope`, returning its id and name.
///
/// # Errors
/// Returns an error when `document` is not in the project, a number of `content` is not finite
/// or a module is not registered.
pub fn save_view(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    scope: DataId,
    content: ViewContent,
) -> Result<(Uuid, String), SaveError> {
    let view = project.create_view(reg)?;
    let planned = plan_save(project, &view, document, content)?;
    if let Some(ensure) = planned.ensure {
        project.apply_changes_in(ensure, planned.data, reg)?;
    }
    project.apply_changes_in(planned.changes, scope, reg)?;
    Ok((planned.view, planned.name))
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeViewError {
    #[error("The document has no view with this id.")]
    UnknownView,
    #[error(transparent)]
    NotFinite(#[from] NotFinite),
    #[error(transparent)]
    View(#[from] ProjectViewError),
    #[error(transparent)]
    Apply(#[from] ApplyError),
}

/// Plans `change` of a view of `document`.
///
/// # Errors
/// Returns an error when `document` has no view `change` names or a number of its content is not
/// finite.
pub fn plan_change(
    view: &ProjectView,
    document: DocumentId,
    change: RenderSetupChange,
) -> Result<ChangeBuilder, ChangeViewError> {
    let id = match &change {
        RenderSetupChange::AddView { view, .. } => view.id,
        RenderSetupChange::SetContent { id, .. }
        | RenderSetupChange::Rename { id, .. }
        | RenderSetupChange::Restore { id, .. }
        | RenderSetupChange::Delete(id) => *id,
    };
    if matches!(&change, RenderSetupChange::SetContent { content, .. } if !content.is_finite()) {
        return Err(NotFinite.into());
    }
    let data = setup_id(view, document)
        .filter(|data| {
            view.open_data_by_id::<RenderSetupModule>(*data)
                .is_some_and(|setup| setup.persistent.view(id).is_some())
        })
        .ok_or(ChangeViewError::UnknownView)?;
    let mut cb = ChangeBuilder::from(view);
    cb.push(Change::new_transaction::<RenderSetupModule>(data, change));
    Ok(cb)
}

/// Writes `change` of a view of `document` into the undo history of `scope`.
///
/// # Errors
/// Returns an error when `document` has no view `change` names, a number of its content is not
/// finite or a module is not registered.
pub fn change_view(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    scope: DataId,
    change: RenderSetupChange,
) -> Result<(), ChangeViewError> {
    let view = project.create_view(reg)?;
    let cb = plan_change(&view, document, change)?;
    project.apply_changes_in(cb, scope, reg)?;
    Ok(())
}
