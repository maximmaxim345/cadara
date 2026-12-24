//! Copies of copies of the desk lamp example replay once per copy, not once per path to it.

use std::time::{Duration, Instant};

#[test]
fn a_chain_of_twenty_copies_of_the_lamp_replays_in_time_and_holds_the_lamp() {
    let reg = modules::registry();
    let mut project =
        storage::files::deserialize_project(cadara_lib::example::PROJECT_LOG, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let lamp = view
        .documents()
        .find(|d| d.name() == "Desk lamp")
        .expect("the example holds the desk lamp");
    let (lamp_id, lamp_data) = (lamp.id, lamp.primary());
    let mut source = lamp_id;
    for n in 2..22 {
        let path = project::Path::new(format!("/Desk lamp ({n})")).unwrap();
        source = project.duplicate_document(source, path, &reg).unwrap();
    }
    let started = Instant::now();
    let view = project.create_view(&reg).unwrap();
    let took = started.elapsed();
    // Replaying every copy of a copy again doubled the time with each copy: 41 s at 15.
    assert!(
        took < Duration::from_secs(10),
        "the view of 20 copies took {took:?}"
    );
    let last = view.open_document(source).unwrap();
    assert_eq!(last.name(), "Desk lamp (21)");
    let persistent = |data| {
        serde_json::to_value(
            view.open_data_by_id::<assembly_module::AssemblyModule>(data)
                .unwrap()
                .persistent,
        )
        .unwrap()
    };
    assert_eq!(persistent(last.primary()), persistent(lamp_data));
    assert_ne!(last.primary(), lamp_data);
}
