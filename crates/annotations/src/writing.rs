use crate::{Annotations, AnnotationsChange, AnnotationsModule};
use project::fixed::{ANNOTATIONS, ANNOTATIONS_MODULE};
use project::{
    ApplyError, Change, ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView,
    ProjectViewError,
};

/// The annotations data of `document`, `None` before its first comment.
#[must_use]
pub fn annotations_id(view: &ProjectView, document: DocumentId) -> Option<DataId> {
    view.open_document(document)?
        .data()
        .iter()
        .copied()
        .find(|data| view.module_of(*data) == Some(ANNOTATIONS_MODULE))
}

/// The comments of `document`, `None` before the first one.
#[must_use]
pub fn annotations(view: &ProjectView, document: DocumentId) -> Option<&Annotations> {
    let id = annotations_id(view, document)?;
    Some(view.open_data_by_id::<AnnotationsModule>(id)?.persistent)
}

/// A planned change of comments, both parts written in entries scoped to `data`, so no tab's
/// Undo reaches them and they clear no tab's Redo.
#[derive(Debug)]
pub struct PlannedChange {
    /// The annotations data, which `ensure` creates when nothing the branch keeps does.
    pub data: DataId,
    /// Creates the annotations data, written in an entry of its own.
    pub ensure: Option<ChangeBuilder>,
    pub changes: ChangeBuilder,
}

/// Why a comment was not written.
#[derive(Debug, thiserror::Error)]
pub enum WriteCommentError {
    #[error("The document of the comment is not in the project.")]
    UnknownDocument,
    #[error("The comment is no longer there.")]
    UnknownThread,
    #[error("The comment is empty.")]
    Blank,
    #[error("The place of the comment holds a number that is not finite, so it was not saved.")]
    NotFinite,
    #[error(transparent)]
    View(#[from] ProjectViewError),
    #[error(transparent)]
    Apply(#[from] ApplyError),
}

/// Plans `change` of the comments of `document`.
///
/// # Errors
/// Returns an error when `document` is not in `view`, it lacks the thread `change` names, the
/// text is blank or the pin holds a number that is not finite.
pub fn plan_change(
    project: &Project,
    view: &ProjectView,
    document: DocumentId,
    change: AnnotationsChange,
) -> Result<PlannedChange, WriteCommentError> {
    view.open_document(document)
        .ok_or(WriteCommentError::UnknownDocument)?;
    let saved_in = annotations_id(view, document);
    let data = saved_in.unwrap_or_else(|| project.fixed_id(Some(document), ANNOTATIONS));
    // A thread needs the data also when the Undo of a merge takes back what made it.
    let adds = matches!(change, AnnotationsChange::AddThread { .. });
    if saved_in.is_some() && (!adds || project.keeps_data(data)) {
        return plan_change_in(view, data, change);
    }
    check(&change)?;
    if !adds {
        return Err(WriteCommentError::UnknownThread);
    }
    let mut ensure = ChangeBuilder::from(view);
    ensure.push(Change::EnsureData {
        id: data,
        module: ANNOTATIONS_MODULE,
        owner: Some(document),
        purpose: ANNOTATIONS.to_string(),
    });
    Ok(PlannedChange {
        ensure: Some(ensure),
        ..written(view, data, change)
    })
}

/// Plans `change` of the comments saved in the annotations `data`, which no document may own.
///
/// # Errors
/// Returns an error when `data` lacks the thread `change` names, the text is blank or the pin
/// holds a number that is not finite.
pub fn plan_change_in(
    view: &ProjectView,
    data: DataId,
    change: AnnotationsChange,
) -> Result<PlannedChange, WriteCommentError> {
    check(&change)?;
    let adds = matches!(change, AnnotationsChange::AddThread { .. });
    let comments = view.open_data_by_id::<AnnotationsModule>(data);
    if !adds && comments.is_none_or(|c| c.persistent.thread(change.thread()).is_none()) {
        return Err(WriteCommentError::UnknownThread);
    }
    Ok(written(view, data, change))
}

fn check(change: &AnnotationsChange) -> Result<(), WriteCommentError> {
    if change.text().is_some_and(|text| text.trim().is_empty()) {
        return Err(WriteCommentError::Blank);
    }
    if change.is_valid() {
        Ok(())
    } else {
        Err(WriteCommentError::NotFinite)
    }
}

fn written(view: &ProjectView, data: DataId, change: AnnotationsChange) -> PlannedChange {
    let mut changes = ChangeBuilder::from(view);
    changes.push(Change::new_transaction::<AnnotationsModule>(data, change));
    PlannedChange {
        data,
        ensure: None,
        changes,
    }
}

/// Writes `change` of the comments of `document`, outside every tab's undo.
///
/// # Errors
/// Returns an error when [`plan_change`] does, a module is not registered or the project takes
/// no change now.
pub fn write_change(
    project: &mut Project,
    reg: &ModuleRegistry,
    document: DocumentId,
    change: AnnotationsChange,
) -> Result<(), WriteCommentError> {
    let view = project.create_view(reg)?;
    let planned = plan_change(project, &view, document, change)?;
    if let Some(ensure) = planned.ensure {
        project.apply_changes_in(ensure, planned.data, reg)?;
    }
    project.apply_changes_in(planned.changes, planned.data, reg)?;
    Ok(())
}
