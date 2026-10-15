//! The edited document: its steps, session state and committing changes to it.

use crate::App;
use modeling_module::operation::sketch::Sketch;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::SessionChange;
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;

impl App {
    /// Commits one persistent transaction and refreshes the project view.
    pub(crate) fn commit_tx(&mut self, tx: ModelingTransaction) {
        self.commit(|data, cb| {
            data.apply_persistent(tx, cb);
        });
    }

    /// Commits one batch of recorded changes and refreshes the project view.
    pub(crate) fn commit(
        &mut self,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project
            .apply_changes_in(cb, self.doc.data_uuid, &self.reg)
            .unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// Commits one session change through the normal pipeline.
    pub(crate) fn commit_session(&mut self, change: SessionChange) {
        self.commit(|data, cb| {
            data.apply_session(change, cb);
        });
    }

    /// The session state as seen by the current project view.
    pub(crate) fn session(&self) -> &modeling_module::session_data::SessionData {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .session_data
    }

    /// Steps of the model, cloned from the project view.
    pub(crate) fn steps(&self) -> Vec<modeling_module::persistent_data::Step> {
        self.project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap()
            .persistent
            .steps()
            .to_vec()
    }

    /// `<label> N`, numbered past every step already named `<label> N` so a
    /// new step never repeats a live name.
    pub(crate) fn next_step_name(&self, label: &str) -> String {
        let last = self
            .steps()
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
    pub(crate) fn active_sketch(&self) -> Option<(Uuid, Sketch)> {
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
            .unwrap();
        let step_id = data.session_data.active_sketch?;
        let sketch = data
            .session_data
            .step(data.persistent.steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => Some(sk.clone()),
                _ => None,
            })?;
        Some((step_id, self.shown_sketch(step_id, sketch)))
    }

    /// Left floating panel: the feature tree with its inline controls.
    /// The document's name, shown on its tab and title box.
    pub(crate) fn document_name(&self) -> String {
        self.project_view
            .open_document(self.doc.document_id)
            .map_or_else(|| "Untitled".into(), |d| d.name().into_owned())
    }
}
