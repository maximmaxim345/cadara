//! The tags of a project, added on its page, shown on its card and filtering its collection.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell at 1440 by 900 on the page of a new project named `name`.
fn on_the_page_of(name: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    add_project(&mut shell, name);
    shell
}

fn add_project(shell: &mut ShellHarness, name: &str) {
    shell.msg("newproject:Personal");
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{name}"));
    shell.msg("submitdraft");
}

/// Adds `tags` one after the other in the field, then closes it.
fn tag(shell: &mut ShellHarness, tags: &[&str]) {
    shell.click_text("+ Add tag");
    for tag in tags {
        shell.msg(&format!("draft:{tag}"));
        shell.msg("submitdraft");
    }
    shell.key("Escape");
    assert!(shell.shows_text("+ Add tag"), "Esc left the field open");
}

#[test]
fn tags_added_one_after_the_other_show_on_the_card_also_after_a_restart() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA", "Gift"]);
    shell.msg("nav:0");
    assert!(shell.shows_text("PLA") && shell.shows_text("Gift"));

    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert!(
        shell.shows_text("PLA") && shell.shows_text("Gift"),
        "the listing read no tags from the stored log"
    );
}

#[test]
fn a_card_shows_three_tags_and_counts_the_others() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["a1, b2, c3, d4, e5"]);
    assert!(shell.shows_text("e5"), "the project page shows all");
    shell.msg("nav:0");
    assert!(shell.shows_text("c3"));
    assert!(!shell.shows_text("d4"));
    assert!(shell.shows_text("+2"));
}

#[test]
fn a_removed_tag_comes_back_with_undo() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA"]);
    shell.msg("removetag:PLA");
    assert!(!shell.shows_text("PLA"));
    shell.msg("undo");
    assert!(shell.shows_text("PLA"));
}

#[test]
fn a_tag_takes_the_spelling_another_project_uses() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["3D printing"]);
    add_project(&mut shell, "Pot");
    tag(&mut shell, &["3d Printing"]);
    assert!(shell.shows_text("3D printing"));
    assert!(!shell.shows_text("3d Printing"));
}

#[test]
fn a_tag_takes_the_spelling_of_a_project_still_to_be_read() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["3D printing"]);
    add_project(&mut shell, "Pot");
    shell.quit();
    shell.restart();
    for name in ["Vase", "Pot"] {
        let card = storage::layout::card_cache_path(&shell.projects_dir().join(name));
        std::fs::remove_file(card).unwrap();
    }
    shell.restart_unread_by_frame();
    shell.resize(1440.0, 900.0);
    shell.msg(&format!("openproject:{}", shell.project_index("Pot")));
    let vase = shell.project_index("Vase");
    assert!(shell.listed_cards()[vase].2, "Vase still waits");
    tag(&mut shell, &["3d Printing"]);
    assert!(shell.shows_text("3D printing"));
    assert!(!shell.shows_text("3d Printing"));
}

#[test]
fn the_collection_page_shows_the_projects_with_all_the_tags_pressed() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA", "Gift"]);
    add_project(&mut shell, "Pot");
    tag(&mut shell, &["PLA"]);
    shell.msg("nav:1");
    assert!(shell.shows_text("Filter projects by tags"));

    shell.msg("tagfilter:PLA");
    assert!(shell.shows_text("Vase") && shell.shows_text("Pot"));
    shell.click_text("Gift");
    assert!(shell.shows_text("Vase"));
    assert!(!shell.shows_text("Pot"), "one of two tags was enough");
    shell.key("Escape");
    assert!(shell.shows_text("Pot"), "Esc kept the filter");
}

#[test]
fn a_collection_without_tags_shows_no_tag_filter() {
    let mut shell = on_the_page_of("Vase");
    shell.msg("nav:1");
    assert!(!shell.shows_text("Filter projects by tags"));
}

#[test]
fn the_page_filter_and_the_header_search_find_a_project_by_a_tag() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["Gift"]);
    add_project(&mut shell, "Pot");
    shell.msg("nav:1");
    shell.msg("pagefilter:gift");
    assert!(shell.shows_text("Vase") && !shell.shows_text("Pot"));

    shell.msg("nav:0");
    shell.msg("search:gift");
    shell.msg("searchenter");
    assert!(shell.shows_text("+ Add tag"), "no project page opened");
    assert!(shell.shows_text("Gift"), "another project opened");
}

#[test]
fn a_card_shows_the_tags_the_page_is_filtered_by_first() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["a1, b2, c3, d4"]);
    add_project(&mut shell, "Pot");
    tag(&mut shell, &["e5"]);
    shell.msg("nav:1");
    let of_cards = |shell: &ShellHarness| shell.texts().iter().filter(|t| *t == "d4").count();
    assert_eq!(of_cards(&shell), 1, "only the Filter panel names it");
    shell.msg("tagfilter:d4");
    assert_eq!(of_cards(&shell), 2);
}

#[test]
fn a_press_on_the_cross_of_a_tag_takes_it_off_also_while_another_is_typed() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA"]);
    shell.msg("newtag");
    shell.msg("draft:Jig");
    let label = shell.text_bounds("PLA").expect("the panel shows it");
    let cross = iced::Point::new(label.x + label.width + 11.0, label.center_y());
    shell.press_then_release_at(cross, iced::mouse::Button::Left);
    assert!(shell.shows_text("Jig"), "the typed tag is not added");
    assert!(!shell.shows_text("PLA"), "the press missed the cross");
}

#[test]
fn a_pressed_tag_leaves_the_filter_with_the_last_project_that_has_it() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["Gift, PLA"]);
    add_project(&mut shell, "Pot");
    tag(&mut shell, &["PLA"]);
    workspace_kit::ui::library::create_collection(shell.projects_dir(), "Shop")
        .expect("the projects folder is writable");
    shell.msg("nav:1");
    shell.msg("tagfilter:Gift");
    shell.msg("tagfilter:PLA");
    assert!(shell.shows_text("Vase") && !shell.shows_text("Pot"));
    // Pot was opened last, so it lists first.
    shell.msg("movetocollection:1:Shop");
    assert!(!shell.shows_text("Vase"));
    assert!(shell.shows_text("Pot"), "Gift still filters, unseen");
    assert!(!shell.shows_text("Gift"));
}

#[test]
fn undo_leaves_the_project_alone_while_a_tag_is_typed() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA"]);
    shell.msg("newtag");
    shell.msg("draft:Gif");
    shell.msg("undo");
    assert!(shell.shows_text("PLA"), "Undo reached behind the field");
    shell.key("Escape");
    shell.msg("undo");
    assert!(!shell.shows_text("PLA"));
}

/// The shell on the page of the project Vase, which has the tag `PLA`, with `Jig` typed as the
/// next one.
fn typing_jig() -> ShellHarness {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA"]);
    shell.msg("newtag");
    shell.msg("draft:Jig");
    shell
}

#[test]
fn closing_the_window_keeps_the_tag_being_typed() {
    let mut shell = typing_jig();
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert!(shell.shows_text("Jig"));
}

#[test]
fn a_page_that_hides_adds_the_tag_and_leaves_the_field_open_for_the_next() {
    let mut shell = typing_jig();
    shell.msg("hidepage");
    let mut again = shell.another_window();
    again.resize(1440.0, 900.0);
    assert!(again.shows_text("Jig"), "nothing was stored");
    assert!(!shell.shows_text("+ Add tag"), "the field closed");
    shell.msg("draft:Gift");
    shell.msg("submitdraft");
    assert!(shell.shows_text("Jig") && shell.shows_text("Gift"));
}

#[test]
fn ctrl_f_keeps_the_tag_and_esc_then_closes_the_search() {
    let mut shell = typing_jig();
    shell.find();
    assert!(shell.shows_text("+ Add tag"), "the field is open");
    shell.msg("search:nothing like it");
    assert!(shell.shows_text("Nothing found"));
    shell.key("Escape");
    assert!(!shell.shows_text("Nothing found"), "Esc left the search");
    assert!(shell.shows_text("Jig"));
}

#[test]
fn leaving_the_page_without_a_press_keeps_the_tag_being_typed() {
    let mut shell = typing_jig();
    shell.msg("nav:0");
    assert!(shell.shows_text("Jig"));
}

#[test]
fn a_window_resized_during_a_press_leaves_the_cross_under_the_finger() {
    let mut shell = typing_jig();
    let label = shell.text_bounds("PLA").expect("the panel shows it");
    let cross = iced::Point::new(label.x + label.width + 11.0, label.center_y());
    shell.press_then_release_around(cross, iced::mouse::Button::Left, |shell| {
        shell.resize(1440.0, 600.0);
    });
    assert!(shell.shows_text("Jig"), "the typed tag is not added");
    assert!(!shell.shows_text("PLA"), "the press missed the cross");
}

#[test]
fn the_arrow_keys_reach_the_cross_of_a_tag_and_space_takes_it_off() {
    let mut shell = on_the_page_of("Vase");
    tag(&mut shell, &["PLA", "Gift"]);
    let mut seen = Vec::new();
    'parts: for _ in 0..10 {
        shell.ui_key("Tab");
        for _ in 0..20 {
            let ring = shell.ui_ring();
            if ring.as_deref() == Some("Remove Gift") {
                break 'parts;
            }
            let ends = seen.last() == Some(&ring);
            seen.push(ring);
            if ends {
                break;
            }
            shell.ui_key("ArrowRight");
        }
    }
    assert_eq!(shell.ui_ring().as_deref(), Some("Remove Gift"), "{seen:?}");
    shell.ui_key("Space");
    assert!(!shell.shows_text("Gift") && shell.shows_text("PLA"));
}
