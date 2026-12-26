//! Two people moving the joints of one flexible instance.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::flexible::Position;
use assembly_module::number::Number;
use assembly_module::session::{AssemblyDraft, DraftItem, DraftOrigin, ItemDraft};
use assembly_module::AssemblyModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, UserId};
use uuid::Uuid;

mod common;
use common::{data_id, instance};

const CABINET: Uuid = Uuid::from_u128(1);
const LEFT: Uuid = Uuid::from_u128(10);
const RIGHT: Uuid = Uuid::from_u128(11);

struct People {
    reg: ModuleRegistry,
    kitchen: DataId,
    a: Project,
    b: Project,
}

const fn edit(change: InstanceChange) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: CABINET,
        change,
    }
}

const fn open(door: Uuid, angle: f64) -> AssemblyTransaction {
    edit(InstanceChange::SetPosition(Position {
        path: Vec::new(),
        joint: door,
        number: Number::Angle,
        value: Some(angle),
    }))
}

const FLEXIBLE: AssemblyTransaction = edit(InstanceChange::SetFlexible(true));
const RIGID: AssemblyTransaction = edit(InstanceChange::SetFlexible(false));

fn change(project: &mut Project, reg: &ModuleRegistry, data: DataId, tx: AssemblyTransaction) {
    let mut cb = ChangeBuilder::from(&*project);
    let view = project.create_view(reg).unwrap();
    view.open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .apply_persistent(tx, &mut cb);
    project.apply_changes(cb, reg).unwrap();
}

impl People {
    /// Two people with a kitchen that places a cabinet with a left and a right door.
    fn new() -> Self {
        let mut reg = ModuleRegistry::new();
        reg.register::<AssemblyModule>();
        let mut a = Project::new();
        let mut cb = ChangeBuilder::from(&a);
        let view = a.create_view(&reg).unwrap();
        let document = view.create_document::<AssemblyModule>(&mut cb, "/k".try_into().unwrap());
        let document = *document;
        a.apply_changes(cb, &reg).unwrap();
        let view = a.create_view(&reg).unwrap();
        let kitchen = view.open_document(document).unwrap().primary();
        let placed = instance(1, data_id(), 0.0, true);
        change(
            &mut a,
            &reg,
            kitchen,
            AssemblyTransaction::AddInstance(placed),
        );
        a.reset_session();
        let b = a.fork_replica(UserId::new());
        Self { reg, kitchen, a, b }
    }

    fn a(&mut self, tx: AssemblyTransaction) {
        change(&mut self.a, &self.reg, self.kitchen, tx);
    }

    fn b(&mut self, tx: AssemblyTransaction) {
        change(&mut self.b, &self.reg, self.kitchen, tx);
    }

    fn sync(&mut self) {
        self.a.merge_remote(&self.b, &self.reg).unwrap();
        self.b.merge_remote(&self.a, &self.reg).unwrap();
        assert_eq!(self.kitchen(&self.a), self.kitchen(&self.b));
    }

    fn kitchen(&self, project: &Project) -> Assembly {
        let view = project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.kitchen);
        data.unwrap().persistent.clone()
    }

    /// How far the left and the right door are open, `None` while the cabinet is rigid.
    fn doors(&self) -> Option<[Option<f64>; 2]> {
        doors(&self.kitchen(&self.a))
    }
}

fn doors(kitchen: &Assembly) -> Option<[Option<f64>; 2]> {
    let flexible = kitchen.instance(CABINET)?.flexible.as_ref()?;
    Some([LEFT, RIGHT].map(|door| flexible.get(&[], door, Number::Angle)))
}

#[test]
fn two_doors_opened_at_once_both_stay_open() {
    let mut p = People::new();
    p.a(FLEXIBLE);
    p.sync();
    p.a(open(LEFT, 90.0));
    p.b(open(RIGHT, 45.0));
    p.sync();
    assert_eq!(p.doors(), Some([Some(90.0), Some(45.0)]));
}

#[test]
fn undo_shuts_only_the_door_its_person_opened() {
    let mut p = People::new();
    p.a(FLEXIBLE);
    p.sync();
    p.a(open(LEFT, 90.0));
    // Only B takes in the changes, since that ends the undo steps of who does.
    p.b.merge_remote(&p.a, &p.reg).unwrap();
    p.b(open(RIGHT, 45.0));
    assert_eq!(doors(&p.kitchen(&p.b)), Some([Some(90.0), Some(45.0)]));
    p.a.undo();
    p.sync();
    assert_eq!(p.doors(), Some([None, Some(45.0)]));
}

#[test]
fn an_open_dialog_stores_only_the_door_it_moved() {
    let mut p = People::new();
    p.a(FLEXIBLE);
    p.sync();
    let kitchen = p.kitchen(&p.a);
    let mut draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Instance(kitchen.instances()[0].clone()),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: true,
    };
    for typed in [9.0, 90.0] {
        draft.draft.edit(open(LEFT, typed));
    }
    p.b(open(RIGHT, 45.0));
    p.sync();
    let (rebased, _) = draft.clone().rebased(&p.kitchen(&p.a), None);
    assert_eq!(rebased.accept(&p.kitchen(&p.a), None), [open(LEFT, 90.0)]);
    let accepted = draft.accept(&p.kitchen(&p.a), None);
    assert_eq!(accepted, [open(LEFT, 90.0)]);
    for tx in accepted {
        p.a(tx);
    }
    p.sync();
    assert_eq!(p.doors(), Some([Some(90.0), Some(45.0)]));

    // A cabinet someone made rigid meanwhile stays rigid.
    p.b(RIGID);
    p.sync();
    for tx in draft.accept(&p.kitchen(&p.a), None) {
        p.a(tx);
    }
    p.sync();
    assert_eq!(p.doors(), None);
}

#[test]
fn making_a_cabinet_flexible_twice_keeps_what_was_moved_between() {
    let mut p = People::new();
    p.a(FLEXIBLE);
    p.a(open(LEFT, 90.0));
    p.a.reset_session();
    p.b(FLEXIBLE);
    p.sync();
    p.b(FLEXIBLE);
    p.sync();
    assert_eq!(p.doors(), Some([Some(90.0), None]));
}
