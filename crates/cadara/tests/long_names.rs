//! Long names on the Projects pages give way to the buttons and fields beside them.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const LONG: &str = "Workbench with drawers and a vise (2026-12-22 17-57)";

/// A window of 1000 x 700 on the page of a new project in `collection` named `name`.
fn project(collection: &str, name: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1000.0, 700.0);
    shell.msg(&format!("newproject:{collection}"));
    shell.msg("renameproject:0");
    shell.msg(&format!("draft:{}", name.replace(' ', "_")));
    shell.msg("submitdraft");
    shell
}

/// Where the labels beside the names lie.
fn beside(shell: &ShellHarness, labels: &[&str]) -> Vec<iced::Rectangle> {
    labels
        .iter()
        .map(|label| {
            shell
                .text_bounds(label)
                .unwrap_or_else(|| panic!("{label} shows"))
        })
        .collect()
}

/// The texts on screen that are `name` cut with an ellipsis.
fn cut(shell: &ShellHarness, name: &str) -> usize {
    let texts = shell.texts();
    let cut = texts
        .iter()
        .filter_map(|text| text.strip_suffix('\u{2026}'));
    cut.filter(|start| start.len() > 3 && name.starts_with(start))
        .count()
}

#[test]
fn a_long_project_name_moves_no_button_of_its_page() {
    let labels = ["Import", "+ New folder"];
    let short = project("Personal", "Bench");
    let long = project("Personal", LONG);
    assert_eq!(beside(&short, &labels), beside(&long, &labels));
    assert_eq!(cut(&short, "Bench"), 0);
    assert_eq!(cut(&long, LONG), 2, "the breadcrumb and the heading");
    let name = |shell: &ShellHarness| shell.text_bounds("Personal").expect("the collection shows");
    assert_eq!(name(&short), name(&long), "only the longest name is cut");
}

#[test]
fn a_long_collection_name_leaves_its_count_in_view() {
    let mut shell = ShellHarness::new();
    shell.resize(1000.0, 700.0);
    let name = "Workbenches, shelves and everything else for the garage at home";
    shell.msg(&format!("newproject:{}", name.replace(' ', "_")));
    shell.msg("nav:1");
    let count = beside(&shell, &["\u{b7}  1 project"])[0];
    assert!(count.x + count.width < 720.0, "the count lies at {count:?}");
    assert!(cut(&shell, name) >= 2, "{:?}", shell.texts());
}

#[test]
fn a_tablet_held_upright_shows_the_whole_path_of_a_project() {
    let mut shell = project("Personal", "Tablet stand");
    shell.density(true);
    shell.resize(820.0, 1180.0);
    let header = |shell: &ShellHarness, label: &str| {
        let at = shell.text_bounds(label);
        at.is_some_and(|at| at.y < 100.0)
    };
    assert!(header(&shell, "Personal") && header(&shell, "Tablet stand"));
    // The scope of the search is the only text that may be cut.
    let texts = shell.texts();
    let mut cut = texts.iter().filter(|text| text.ends_with('\u{2026}'));
    assert!(cut.all(|text| text.starts_with("in ")), "{texts:?}");

    for width in [1440.0, 820.0, 700.0] {
        shell.resize(width, 1180.0);
        shell.msg("nav:0");
        for label in ["Join with a code", "Import"] {
            assert!(
                header(&shell, label),
                "{label} on the first page at {width}"
            );
        }
    }
}
