use icara::menu_item;

#[derive(Debug, Clone, PartialEq)]
enum Pick {
    Look,
    Write,
}

fn keep(message: &Pick) -> bool {
    *message == Pick::Look
}

#[test]
fn an_entry_greys_unless_kept() {
    let look = menu_item("Measure", Some(Pick::Look)).greyed_unless(&keep, "Read only");
    let write = menu_item("Rename", Some(Pick::Write)).greyed_unless(&keep, "Read only");
    assert!(look.is_enabled());
    assert!(!write.is_enabled());
}

#[test]
fn a_submenu_keeping_no_entry_greys_its_entry() {
    let units = menu_item("Length: Millimeters", None)
        .submenu(vec![
            menu_item("Millimeters", Some(Pick::Write)),
            menu_item("Inches", Some(Pick::Write)),
        ])
        .greyed_unless(&keep, "Read only");
    assert!(!units.is_enabled());
}

#[test]
fn a_submenu_keeping_an_entry_stays_open() {
    let view = menu_item("View", None)
        .submenu(vec![
            menu_item("Section", Some(Pick::Look)),
            menu_item("Rename", Some(Pick::Write)),
        ])
        .greyed_unless(&keep, "Read only");
    assert!(view.is_enabled());
}
