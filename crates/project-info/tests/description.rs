use project::{fixed, BranchId, Change, LogPayload, ModuleRegistry, Project, UserId, VersionError};
use project_info::{info, info_id, set_description};

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    project_info::register(&mut reg);
    reg
}

fn describe(project: &mut Project, reg: &ModuleRegistry, text: &str) {
    set_description(project, reg, text).expect("the change applies");
}

fn description(project: &Project, reg: &ModuleRegistry) -> String {
    let view = project.create_view(reg).expect("the project replays");
    info(&view, info_id(project)).description
}

#[test]
fn a_description_is_one_paragraph() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, "  Six cylinders,\r\nin  line.\n");
    assert_eq!(description(&project, &reg), "Six cylinders, in line.");
}

#[test]
fn a_control_character_in_a_description_becomes_a_space() {
    let reg = registry();
    let mut project = Project::new();
    describe(
        &mut project,
        &reg,
        "Motor\u{1d}\u{5de}\u{5e0}\u{2029}\u{0}V6\u{1e}",
    );
    assert_eq!(description(&project, &reg), "Motor \u{5de}\u{5e0} V6");
}

#[test]
fn a_description_reads_back_from_the_saved_log_of_a_copy() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, "Small combustion engine");
    let copy = project.as_new_project();
    assert_eq!(info_id(&copy), info_id(&project), "the root stays");
    let saved = copy.to_bytes(&reg).expect("the project saves");
    let copy = Project::from_bytes(&saved, &reg).expect("the copy opens");
    assert_eq!(description(&copy, &reg), "Small combustion engine");
}

#[test]
fn an_unchanged_description_writes_nothing() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, " \n");
    assert!(
        project.log().is_empty(),
        "an empty description created data"
    );

    describe(&mut project, &reg, "Engine");
    let written = project.log().len();
    describe(&mut project, &reg, "Engine ");
    assert_eq!(
        project.log().len(),
        written,
        "the same text was written again"
    );
}

#[test]
fn undo_brings_back_the_description_before() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, "Engine");
    describe(&mut project, &reg, "Pump");
    project.undo();
    assert_eq!(description(&project, &reg), "Engine");
    project.undo();
    assert_eq!(description(&project, &reg), "");
    project.redo();
    assert_eq!(description(&project, &reg), "Engine");
}

#[test]
fn undo_of_the_first_description_keeps_the_data_others_write_into() {
    let reg = registry();
    let mut mine = Project::new();
    describe(&mut mine, &reg, "Engine");
    let mut theirs = mine.fork_replica(UserId::new());
    describe(&mut theirs, &reg, "Pump");
    mine.undo();
    mine.merge_remote(&theirs, &reg).expect("one project");
    assert_eq!(description(&mine, &reg), "Pump");
}

#[test]
fn two_first_descriptions_written_apart_lie_in_one_data_and_show_alike_in_every_order() {
    let reg = registry();
    let base = Project::new();
    let mut mine = base.fork_replica(UserId::new());
    let mut theirs = base.fork_replica(UserId::new());
    describe(&mut mine, &reg, "Engine");
    describe(&mut theirs, &reg, "Pump");
    let last = |p: &Project| p.log().last().expect("written").key();
    let higher = if last(&mine) > last(&theirs) {
        "Engine"
    } else {
        "Pump"
    };
    for order in [[&mine, &theirs], [&theirs, &mine]] {
        let mut peer = base.fork_replica(UserId::new());
        for from in order {
            peer.merge_remote(from, &reg).expect("one project");
        }
        assert_eq!(description(&peer, &reg), higher);
        let view = peer.create_view(&reg).expect("the project replays");
        assert_eq!(view.data_ids().collect::<Vec<_>>(), [info_id(&base)]);
    }
}

#[test]
fn every_branch_shows_the_description_written_on_another() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, "Engine");
    project.resume_branch(BranchId::new());
    assert_eq!(description(&project, &reg), "Engine");
    describe(&mut project, &reg, "Pump");
    project.resume_branch(BranchId::main());
    assert_eq!(description(&project, &reg), "Pump");
}

#[test]
fn a_build_without_the_module_refuses_the_project_and_a_merge_of_it() {
    let reg = registry();
    let base = Project::new();
    let mut project = base.fork_replica(UserId::new());
    describe(&mut project, &reg, "Engine");
    let bytes = project.to_bytes(&reg).expect("the project saves");
    let older = ModuleRegistry::new();
    assert!(matches!(
        Project::from_bytes(&bytes, &older),
        Err(project::FromBytesError::Version(VersionError::Unknown(m)))
            if m == fixed::PROJECT_INFO_MODULE
    ));

    let mut mine = base.fork_replica(UserId::new());
    assert!(mine.merge_remote(&project, &older).is_err());
    assert!(mine.log().is_empty());
    assert!(mine.create_view(&older).is_ok());
}

#[test]
fn describing_with_a_registry_without_the_module_fails_and_writes_nothing() {
    let older = ModuleRegistry::new();
    let mut project = Project::new();
    assert!(set_description(&mut project, &older, "Engine").is_err());
    assert!(project.log().is_empty());

    describe(&mut project, &registry(), "Engine");
    let written = project.log().len();
    assert!(set_description(&mut project, &older, "Pump").is_err());
    assert_eq!(project.log().len(), written);
}

#[test]
fn the_first_description_is_stored_as_the_format_spec_shows() {
    let reg = registry();
    let mut project = Project::new();
    describe(&mut project, &reg, "Engine");
    let id = info_id(&project);
    let [_, ensure, set] = project.log() else {
        panic!("a session start and two entries");
    };
    assert_eq!((ensure.scope(), set.scope()), (Some(id), None));
    assert!(matches!(
        ensure.payload(),
        LogPayload::Changes(changes) if matches!(
            &changes[..],
            [Change::EnsureData { id: of, module, owner: None, purpose }]
                if *of == id && *module == fixed::PROJECT_INFO_MODULE && purpose == "project info"
        )
    ));
}
