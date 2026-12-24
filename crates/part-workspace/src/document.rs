//! The edited document: its steps, session state and committing changes to it.

use crate::{Cx, PartWorkspace, ViewCx};

use modeling_module::operation::sketch::Sketch;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use modeling_module::ModelingModule;
use uuid::Uuid;

impl PartWorkspace {
    /// Commits one persistent transaction and refreshes the project view.
    pub(crate) fn commit_tx(cx: &mut Cx<'_>, tx: ModelingTransaction) {
        Self::commit(cx, |data, cb| {
            data.apply_persistent(tx, cb);
        });
    }

    /// Commits one batch of recorded changes and refreshes the project view.
    pub(crate) fn commit(
        cx: &mut Cx<'_>,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        cx.commit(cb);
    }

    /// The step dialog's tool over the part and its session.
    pub(crate) fn tool<'v>(cx: &ViewCx<'v>) -> modeling_module::tool::StepTool<'v> {
        modeling_module::tool::StepTool::new(Self::persistent(cx), Self::session(cx))
            .with_units(Self::units(cx))
    }

    /// Commits what the step dialog's tool writes as one change batch.
    pub(crate) fn commit_writes(cx: &mut Cx<'_>, writes: modeling_module::tool::Writes) {
        if !writes.is_empty() {
            Self::commit(cx, |data, cb| {
                modeling_module::tool::record(writes, data, cb);
            });
        }
    }

    /// Commits one session change through the normal pipeline.
    pub(crate) fn commit_session(cx: &mut Cx<'_>, change: SessionChange) {
        // Sketch mode edits, so History never enters it whoever asks.
        if matches!(change, SessionChange::EnterSketch(_)) && cx.refuses(false) {
            return;
        }
        Self::commit(cx, |data, cb| {
            data.apply_session(change, cb);
        });
    }

    /// The session state as seen by the current project view.
    pub(crate) fn session<'v>(cx: &ViewCx<'v>) -> &'v modeling_module::session_data::SessionData {
        cx.view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .session_data
    }

    /// What this user saved of the document: camera, sections and visibility.
    pub(crate) fn user<'v>(
        cx: &ViewCx<'v>,
    ) -> &'v modeling_module::persistent_user_data::PersistentUserData {
        cx.view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .persistent_user
    }

    /// Steps of the model, cloned from the project view.
    pub(crate) fn steps(cx: &ViewCx<'_>) -> Vec<modeling_module::persistent_data::Step> {
        cx.view
            .open_data_by_id::<ModelingModule>(cx.data)
            .unwrap()
            .persistent
            .steps()
            .to_vec()
    }

    /// `<label> N`, numbered past every step already named `<label> N` so a
    /// new step never repeats a live name.
    pub(crate) fn next_step_name(cx: &ViewCx<'_>, label: &str) -> String {
        let last = Self::steps(cx)
            .iter()
            .filter_map(|s| {
                s.name
                    .strip_prefix(label)?
                    .strip_prefix(' ')?
                    .parse::<u32>()
                    .ok()
            })
            .max()
            .unwrap_or(0);
        format!("{label} {}", last + 1)
    }

    /// The sketch currently being edited, cloned from the project view, with
    /// projected edges resolved.
    pub(crate) fn active_sketch(cx: &ViewCx<'_>) -> Option<(Uuid, Sketch)> {
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data).unwrap();
        let step_id = data.session_data.active_sketch?;
        let sketch = data
            .session_data
            .step(data.persistent.steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => Some(sk.clone()),
                _ => None,
            })?;
        Some((step_id, Self::shown_sketch(cx, step_id, sketch)))
    }

    /// The part's name: its document's, or the inline part's.
    pub(crate) fn document_name(cx: &ViewCx<'_>) -> String {
        if let Some((_, name)) = workspace_kit::documents::inline_host(cx.view, cx.data) {
            return name;
        }
        cx.view
            .open_document(cx.document)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }
}
