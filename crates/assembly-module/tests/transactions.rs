use assembly_module::persistent_data::{AssemblyTransaction, PersistentData};
use module::DataSection;
use uuid::Uuid;

fn document() -> project::DocumentId {
    let project = project::Project::new();
    let reg = project::ModuleRegistry::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.create_document(&mut cb, "/part".try_into().unwrap())
        .id
}

#[test]
fn place_adds_an_instance_at_the_origin() {
    let mut data = PersistentData::default();
    let id = Uuid::new_v4();
    data.apply(AssemblyTransaction::Place {
        id,
        document: document(),
    });
    assert_eq!(data.instances.len(), 1);
    assert_eq!(data.instances[0].offset, [0.0; 3]);
}

#[test]
fn set_offset_moves_only_the_addressed_instance() {
    let mut data = PersistentData::default();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let doc = document();
    data.apply(AssemblyTransaction::Place {
        id: a,
        document: doc,
    });
    data.apply(AssemblyTransaction::Place {
        id: b,
        document: doc,
    });
    data.apply(AssemblyTransaction::SetOffset {
        id: b,
        offset: [2.0, 0.0, 1.0],
    });
    assert_eq!(data.instances[0].offset, [0.0; 3]);
    assert_eq!(data.instances[1].offset, [2.0, 0.0, 1.0]);
}

#[test]
fn remove_deletes_the_instance() {
    let mut data = PersistentData::default();
    let id = Uuid::new_v4();
    data.apply(AssemblyTransaction::Place {
        id,
        document: document(),
    });
    data.apply(AssemblyTransaction::Remove { id });
    assert!(data.instances.is_empty());
}

use assembly_module::persistent_data::Mate;

#[test]
fn fastened_instance_follows_its_base() {
    let mut data = PersistentData::default();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let doc = document();
    data.apply(AssemblyTransaction::Place {
        id: a,
        document: doc,
    });
    data.apply(AssemblyTransaction::Place {
        id: b,
        document: doc,
    });
    data.apply(AssemblyTransaction::Constrain {
        id: Uuid::new_v4(),
        mate: Mate::Fastened {
            a,
            b,
            delta: [1.0, 0.0, 0.0],
        },
    });
    data.apply(AssemblyTransaction::SetOffset {
        id: a,
        offset: [5.0, 2.0, 0.0],
    });
    let solved = data.solve_positions();
    let pos_b = solved.iter().find(|(id, _)| *id == b).unwrap().1;
    assert_eq!(pos_b, [6.0, 2.0, 0.0]);
}

#[test]
fn distance_mate_respects_a_fixed_target() {
    let mut data = PersistentData::default();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let doc = document();
    data.apply(AssemblyTransaction::Place {
        id: a,
        document: doc,
    });
    data.apply(AssemblyTransaction::Place {
        id: b,
        document: doc,
    });
    data.apply(AssemblyTransaction::SetOffset {
        id: b,
        offset: [10.0, 0.0, 0.0],
    });
    data.apply(AssemblyTransaction::Constrain {
        id: Uuid::new_v4(),
        mate: Mate::Fixed { instance: b },
    });
    data.apply(AssemblyTransaction::Constrain {
        id: Uuid::new_v4(),
        mate: Mate::Distance {
            a,
            b,
            axis: 0,
            value: 3.0,
        },
    });
    let solved = data.solve_positions();
    let pos_a = solved.iter().find(|(id, _)| *id == a).unwrap().1;
    let pos_b = solved.iter().find(|(id, _)| *id == b).unwrap().1;
    assert_eq!(pos_b, [10.0, 0.0, 0.0], "fixed instance must not move");
    assert!((pos_a[0] - 7.0).abs() < 1e-9, "a sits value before b");
}

#[test]
fn removing_an_instance_drops_its_mates() {
    let mut data = PersistentData::default();
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let doc = document();
    data.apply(AssemblyTransaction::Place {
        id: a,
        document: doc,
    });
    data.apply(AssemblyTransaction::Place {
        id: b,
        document: doc,
    });
    data.apply(AssemblyTransaction::Constrain {
        id: Uuid::new_v4(),
        mate: Mate::Fastened {
            a,
            b,
            delta: [0.0; 3],
        },
    });
    data.apply(AssemblyTransaction::Remove { id: a });
    assert!(data.mates.is_empty());
}
