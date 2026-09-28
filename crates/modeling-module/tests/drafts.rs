use modeling_module::operation::fillet::{Fillet, FilletChange};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, Step};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionChange};
use modeling_module::ModelingModule;
use uuid::Uuid;

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    data: project::DataId,
}

impl Fixture {
    /// A project holding one committed sketch step.
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let mut doc = view.create_document(&mut cb, "/doc".try_into().unwrap());
        let data = doc.create_data::<ModelingModule>().id;
        project.apply_changes(cb, &reg).unwrap();
        let mut fixture = Self { reg, project, data };
        fixture.commit(|data, cb| {
            data.apply_persistent(
                ModelingTransaction::Create(Create {
                    id: Uuid::from_u128(1),
                    before: None,
                    name: "Sketch 1".into(),
                    operation: ModelingOperation::Sketch(Sketch::default()),
                }),
                cb,
            );
        });
        fixture
    }

    fn commit(
        &mut self,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn session(&mut self, change: SessionChange) {
        self.commit(|data, cb| data.apply_session(change, cb));
    }

    fn steps(&self) -> Vec<Step> {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.persistent.steps().to_vec()
    }

    fn draft(&self) -> Option<Draft> {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.session_data.draft.clone()
    }

    fn edit_radius(&mut self, id: Uuid, radius: f64) {
        self.session(SessionChange::EditDraft(ModelingTransaction::EditFillet {
            step_id: id,
            change: FilletChange::SetRadius(radius),
        }));
    }

    fn accept(&mut self) {
        let draft = self.draft().unwrap();
        let committed = self.steps().into_iter().find(|s| s.id == draft.step.id);
        let (transactions, session) = draft.accept(committed.as_ref(), Rollback::End);
        self.commit(|data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
            for change in session {
                data.apply_session(change, cb);
            }
        });
    }
}

fn new_fillet_draft(id: Uuid) -> Draft {
    Draft {
        step: Step {
            id,
            name: "Fillet 1".into(),
            operation: ModelingOperation::Fillet(Fillet::default()),
        },
        origin: DraftOrigin::New { before: None },
        preview: true,
    }
}

#[test]
fn cancelled_draft_leaves_history_untouched() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    let log_len = f.project.log_len();
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.edit_radius(id, 2.0);
    f.edit_radius(id, 3.0);
    f.session(SessionChange::CloseDraft);
    assert_eq!(f.steps().len(), 1);
    assert_eq!(f.project.log_len(), log_len, "a draft never writes the log");

    f.project.undo();
    assert!(
        f.steps().is_empty(),
        "undo after cancel removes the step before the draft"
    );
}

#[test]
fn accepted_draft_is_one_undo_entry() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.edit_radius(id, 2.0);
    f.edit_radius(id, 3.0);
    f.accept();
    let fillet = |radius| {
        ModelingOperation::Fillet(Fillet {
            radius,
            ..Fillet::default()
        })
    };
    assert_eq!(f.steps()[1].operation, fillet(3.0));

    let committed = f.steps()[1].clone();
    f.session(SessionChange::OpenDraft(Draft {
        step: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
    }));
    f.edit_radius(id, 4.0);
    f.edit_radius(id, 5.0);
    f.accept();
    assert_eq!(f.steps()[1].operation, fillet(5.0));

    f.project.undo();
    assert_eq!(
        f.steps()[1].operation,
        fillet(3.0),
        "one undo reverts the whole edit"
    );
    f.project.undo();
    assert_eq!(f.steps().len(), 1, "one undo removes the created step");
}
