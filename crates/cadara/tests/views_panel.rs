//! The Views panel for sections and named views, how it and Parameters fold, and the `View` menu
//! (`docs/specs/ux-core.md` sections 4 and 5.1).
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};

const KINDS: [&str; 2] = ["newdoc", "newassembly"];

/// A new document made by `kind` in a window `width` x `height`.
fn document(kind: &str, width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    shell.msg(kind);
    shell.lay_out();
    shell.settle();
    shell
}

/// Saves a section, the view `Desk` and the parameters `width` and `depth`.
fn fill(shell: &mut ShellHarness) {
    for name in ["section:xz", "section:ok", "saveview"] {
        shell.workspace_msg(name);
    }
    shell.key("Escape");
    shell.workspace_msg("renameview:View 1=Desk");
    shell.workspace_msg("addparam:width=80 mm");
    shell.workspace_msg("addparam:depth=8 mm");
}

/// Where the window shows the text `label` among its texts.
fn place(shell: &ShellHarness, label: &str) -> Option<usize> {
    shell.texts().iter().position(|text| text == label)
}

#[test]
fn a_new_document_shows_no_views_panel_and_parameters_as_its_title() {
    for kind in KINDS {
        let shell = document(kind, 1440.0, 900.0);
        assert!(!shell.shows_text("Views"), "{kind}");
        assert!(shell.shows_text("Parameters"), "{kind}");
        assert!(shell.shows_text("+ Parameter"), "{kind}");
        assert!(!shell.shows_text("No parameters yet"), "{kind}");
    }
}

#[test]
fn one_panel_lists_the_sections_then_the_views() {
    for kind in KINDS {
        let mut shell = document(kind, 1440.0, 900.0);
        fill(&mut shell);

        let title = place(&shell, "Views").expect("the panel shows");
        let section = place(&shell, "Section 1").expect("the section is listed");
        let view = place(&shell, "Desk").expect("the view is listed");
        assert!(title < section && section < view, "{kind}");
        assert!(!shell.shows_text("Sections"), "{kind}");
    }
}

#[test]
fn where_the_panels_do_not_fit_opening_views_or_parameters_folds_the_other() {
    for kind in KINDS {
        let mut shell = document(kind, 1440.0, 600.0);
        fill(&mut shell);
        shell.workspace_msg("openviews");
        assert!(shell.shows_text("Desk"), "{kind}: Views is open");
        assert!(!shell.shows_text("width"), "{kind}: Parameters folded");
        assert!(shell.shows_text("2"), "{kind}: its title counts them");

        shell.click_text("Parameters");
        assert!(shell.shows_text("width"), "{kind}: a press opens it");
        assert!(!shell.shows_text("Desk"), "{kind}: Views folded");
        assert!(shell.shows_text("Views"), "{kind}: to its title");

        shell.resize(1440.0, 1400.0);
        assert!(
            shell.shows_text("width") && shell.shows_text("Desk"),
            "{kind}: both open in a tall window"
        );
    }
}

#[test]
fn parameters_without_a_row_keeps_its_button_where_the_panels_do_not_fit() {
    for kind in KINDS {
        let mut shell = document(kind, 1440.0, 600.0);
        for _ in 0..8 {
            shell.workspace_msg("saveview");
            shell.key("Escape");
        }
        assert!(shell.shows_text("View 8"), "{kind}");
        assert!(shell.shows_text("+ Parameter"), "{kind}");
    }
}

#[test]
fn saving_a_view_opens_a_folded_views_panel_at_its_name() {
    for kind in KINDS {
        let mut shell = document(kind, 1440.0, 600.0);
        fill(&mut shell);
        shell.workspace_msg("openparams");
        assert!(!shell.shows_text("Desk"), "{kind}");

        shell.workspace_msg("saveview");
        assert!(shell.shows_text("Desk"), "{kind}");
        assert_eq!(shell.field_count(), 1, "{kind}: the name is typed");
    }
}

#[test]
fn the_view_menu_holds_what_changes_the_picture_and_one_submenu_of_settings() {
    for kind in KINDS {
        let mut shell = document(kind, 1440.0, 1400.0);
        fill(&mut shell);
        shell.workspace_msg("viewmenu");
        for entry in [
            "Home view",
            "Fit",
            "Look from",
            "Orthographic",
            "Ray traced",
            "Save view",
            "Mouse and touch",
        ] {
            assert!(shell.shows_text(entry), "{kind}: {entry}");
        }
        for gone in ["Perspective", "Modeling", "Top", "Iso", "Scroll input"] {
            assert!(!shell.shows_text(gone), "{kind}: {gone}");
        }
        let listed = shell.texts().iter().filter(|text| *text == "Desk").count();
        assert_eq!(listed, 1, "{kind}: only the panel lists the view");
    }
}

#[test]
fn the_settings_open_inside_the_window_and_a_pick_closes_the_menu() {
    for kind in KINDS {
        for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
            let mut shell = document(kind, width, height);
            shell.workspace_msg("viewmenu");
            shell.click_text("Mouse and touch");
            for entry in ["Scroll input", "Touchpad", "Touch-sized controls"] {
                let bounds = shell
                    .text_bounds(entry)
                    .unwrap_or_else(|| panic!("{kind} at {width}: {entry} shows"));
                assert!(
                    bounds.x > 0.0
                        && bounds.x + bounds.width < width
                        && bounds.y + bounds.height < height,
                    "{kind} at {width}: {entry} at {bounds:?}"
                );
            }
            shell.click_text("Touchpad");
            assert!(!shell.shows_text("Home view"), "{kind} at {width}");
        }
    }
}

#[test]
fn an_inline_part_lists_its_sections_in_views_and_saves_no_view() {
    let mut harness = WorkspaceHarness::assembly();
    harness.msg("newpart");
    let part = harness
        .view()
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open")
        .persistent
        .instances()[0]
        .source;
    harness.open_tab(part);
    harness.show_side_panels();
    assert!(harness.ui_text("Views").is_none());

    harness.msg("section:xz");
    harness.msg("section:ok");
    assert!(harness.ui_text("Views").is_some());
    assert!(harness.ui_text("Section 1").is_some());
    harness.msg("viewmenu");
    assert!(harness.ui_text("Fit").is_some());
    assert!(harness.ui_text("Save view").is_none());
}
