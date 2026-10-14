use assembly_module::assembly::AssemblyTransaction;
use assembly_module::build::SourceError;
use assembly_module::references::insertable;
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, DocumentId, ModuleRegistry, Project, ProjectView};

mod common;
use common::instance;

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
    documents: usize,
}

impl Fixture {
    fn new() -> Self {
        let mut reg = ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register_references::<AssemblyModule>();
        Self {
            reg,
            project: Project::new(),
            documents: 0,
        }
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&self.reg).unwrap()
    }

    /// A new document of kind `M` and its primary data.
    fn document<M: module::Module>(&mut self) -> (DocumentId, DataId) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        self.documents += 1;
        let path = format!("/doc{}", self.documents);
        let document = view.create_document::<M>(&mut cb, path.as_str().try_into().unwrap());
        let ids = (document.id, document.primary);
        self.project.apply_changes(cb, &self.reg).unwrap();
        ids
    }

    /// A new part inside `document`, beside its primary data.
    fn inline_part(&mut self, document: DocumentId) -> DataId {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        let data = view
            .open_document(document)
            .unwrap()
            .create_data::<ModelingModule>(&mut cb)
            .id;
        self.project.apply_changes(cb, &self.reg).unwrap();
        data
    }

    fn place(&mut self, host: DataId, id: u128, source: DataId) {
        let view = self.view();
        let assembly = view.open_data_by_id::<AssemblyModule>(host).unwrap();
        let mut cb = ChangeBuilder::from(&assembly);
        assembly.apply_persistent(
            AssemblyTransaction::AddInstance(instance(id, source, 0.0, false)),
            &mut cb,
        );
        self.project.apply_changes(cb, &self.reg).unwrap();
    }
}

#[test]
fn part_and_assembly_documents_can_be_placed() {
    let mut f = Fixture::new();
    let leg = f.document::<ModelingModule>().1;
    let (table, drawer) = (
        f.document::<AssemblyModule>().1,
        f.document::<AssemblyModule>().1,
    );
    let view = f.view();
    assert_eq!(insertable(&view, table, leg), Ok(()));
    assert_eq!(insertable(&view, table, drawer), Ok(()));
}

#[test]
fn an_assembly_using_the_host_closes_a_loop() {
    let mut f = Fixture::new();
    let (table, room) = (
        f.document::<AssemblyModule>().1,
        f.document::<AssemblyModule>().1,
    );
    f.place(room, 1, table);
    let view = f.view();
    assert_eq!(insertable(&view, table, room), Err(SourceError::Loop));
    assert_eq!(insertable(&view, table, table), Err(SourceError::Loop));
}

#[test]
fn inline_parts_are_placed_only_in_their_own_assembly() {
    let mut f = Fixture::new();
    let (table_document, table) = f.document::<AssemblyModule>();
    let chair = f.document::<AssemblyModule>().1;
    let leg = f.inline_part(table_document);
    let view = f.view();
    assert_eq!(insertable(&view, table, leg), Ok(()));
    assert_eq!(
        insertable(&view, chair, leg),
        Err(SourceError::NotInsertable)
    );
}
