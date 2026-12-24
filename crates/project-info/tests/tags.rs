use project::{ModuleRegistry, Project, UserId};
use project_info::{add_tags, info, info_id, remove_tag, set_description, split_tags, ProjectInfo};

fn registry() -> ModuleRegistry {
    let mut reg = ModuleRegistry::new();
    project_info::register(&mut reg);
    reg
}

fn add(project: &mut Project, reg: &ModuleRegistry, text: &str) {
    add_tags(project, reg, split_tags(text)).expect("the change applies");
}

fn said(project: &Project, reg: &ModuleRegistry) -> ProjectInfo {
    let view = project.create_view(reg).expect("the project replays");
    info(&view, info_id(project))
}

fn tags(project: &Project, reg: &ModuleRegistry) -> Vec<String> {
    said(project, reg).shown_tags()
}

/// What a copy shows that merges `writers`, in every order.
fn in_every_order(base: &Project, writers: [&Project; 3], reg: &ModuleRegistry) -> ProjectInfo {
    let mut shown = Vec::new();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut peer = base.fork_replica(UserId::new());
        for from in order {
            peer.merge_remote(writers[from], reg).expect("one project");
        }
        let view = peer.create_view(reg).expect("the project replays");
        assert_eq!(view.data_ids().collect::<Vec<_>>(), [info_id(base)]);
        shown.push(said(&peer, reg));
    }
    let first = shown.remove(0);
    assert!(shown.iter().all(|other| *other == first), "{shown:?}");
    first
}

#[test]
fn a_comma_separates_tags_and_a_hash_sign_is_not_part_of_one() {
    let reg = registry();
    let mut project = Project::new();
    add(&mut project, &reg, "#wood,  3D   printing , ,");
    assert_eq!(tags(&project, &reg), ["3D printing", "wood"]);
}

#[test]
fn a_control_character_in_a_tag_becomes_a_space() {
    assert_eq!(
        split_tags("3D\u{1d}printing\u{2029}, \u{85}"),
        ["3D printing"]
    );
}

#[test]
fn a_tag_the_project_has_in_another_case_is_not_added_again() {
    let reg = registry();
    let mut project = Project::new();
    add(&mut project, &reg, "PLA, pla");
    add(&mut project, &reg, "Pla");
    assert_eq!(tags(&project, &reg), ["PLA"]);
}

#[test]
fn first_writes_of_a_description_and_of_tags_made_apart_are_all_kept_in_every_order() {
    let reg = registry();
    let base = Project::new();
    let [mut a, mut b, mut c] = [(); 3].map(|()| base.fork_replica(UserId::new()));
    set_description(&mut a, &reg, "Engine").expect("the change applies");
    add(&mut b, &reg, "PLA");
    add(&mut c, &reg, "Gift");
    let kept = in_every_order(&base, [&a, &b, &c], &reg);
    assert_eq!(kept.description, "Engine");
    assert_eq!(kept.shown_tags(), ["Gift", "PLA"]);
}

#[test]
fn undo_of_the_first_write_keeps_the_tags_others_added_in_every_order() {
    let reg = registry();
    let base = Project::new();
    let mut a = base.fork_replica(UserId::new());
    set_description(&mut a, &reg, "Engine").expect("the change applies");
    let mut after = a.fork_replica(UserId::new());
    let mut apart = base.fork_replica(UserId::new());
    add(&mut after, &reg, "PLA");
    add(&mut apart, &reg, "Gift");
    a.undo();
    let kept = in_every_order(&base, [&a, &after, &apart], &reg);
    assert_eq!(kept.description, "");
    assert_eq!(kept.shown_tags(), ["Gift", "PLA"]);
}

#[test]
fn a_tag_written_in_two_cases_apart_shows_once_and_goes_at_once() {
    let reg = registry();
    let mut mine = Project::new();
    let mut theirs = mine.fork_replica(UserId::new());
    add(&mut mine, &reg, "PLA, wood");
    add(&mut theirs, &reg, "pla");
    mine.merge_remote(&theirs, &reg).expect("one project");
    assert_eq!(tags(&mine, &reg), ["PLA", "wood"]);
    remove_tag(&mut mine, &reg, "pla").expect("the change applies");
    assert_eq!(tags(&mine, &reg), ["wood"]);
}

#[test]
fn undo_takes_back_the_tags_added_together() {
    let reg = registry();
    let mut project = Project::new();
    add(&mut project, &reg, "wood");
    add(&mut project, &reg, "PLA, gift");
    project.undo();
    assert_eq!(tags(&project, &reg), ["wood"]);
}
