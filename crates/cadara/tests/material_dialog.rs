//! The Material dialog of a Part (`docs/specs/materials.md`, acceptance items 1, 2, 9, 15 and 16).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use materials::{built_in_named, library, library_id, Library, Material};
use modeling_module::persistent_data::BodyMaterial;
use modeling_module::ModelingModule;

/// Extrudes a rectangle between two corners by 10 mm, as a body of its own.
fn add_box(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:newbody");
    part.msg("accept");
}

/// A Part with a 10 mm cube.
fn cube() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (0.0, 0.0), (10.0, 10.0));
    part
}

/// A Part with `n` cubes of 10 mm side by side.
fn cubes(n: u32) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for i in 0..n {
        let x = f64::from(i) * 20.0;
        add_box(&mut part, (x, 0.0), (x + 10.0, 10.0));
    }
    part
}

/// A Part with a 20 x 10 x 10 mm box of `material` right of the YZ plane and its mirrored copy.
fn mirrored_box(material: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (10.0, 0.0), (30.0, 10.0));
    assign(&mut part, &[0], material);
    part.msg("add:pattern");
    part.msg("ptype:mirror");
    part.msg("psource:bodies");
    part.msg("part:0");
    part.msg("field:plane");
    part.msg("plane:yz");
    part.msg("pnewbody");
    part.msg("accept");
    part
}

fn stored(part: &WorkspaceHarness) -> Option<&Library> {
    library(part.view(), library_id(part.project()))
}

/// The library's material shown as `name`.
fn held(part: &WorkspaceHarness, name: &str) -> Material {
    let library = stored(part).expect("the library is made");
    library
        .materials()
        .iter()
        .find(|m| library.shown_name(m.id).as_deref() == Some(name))
        .cloned()
        .unwrap_or_else(|| panic!("no material {name}"))
}

/// The material of each body as `dump` lists them, with where it came from.
fn bodies(part: &WorkspaceHarness) -> Vec<String> {
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let name = |id: Option<uuid::Uuid>| match id {
        Some(id) => stored(part)
            .and_then(|l| l.shown_name(id))
            .unwrap_or_else(|| "missing".into()),
        None => "none on purpose".into(),
    };
    model
        .bodies
        .iter()
        .map(
            |body| match data.persistent.body_material(&model, &body.id) {
                BodyMaterial::Own(id) => name(id),
                BodyMaterial::Inherited { material, .. } => format!("{} inherited", name(material)),
                BodyMaterial::None => "none".into(),
            },
        )
        .collect()
}

fn line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no line {start}"))
}

/// What the open dialog's `dump` line says after its bodies.
fn dialog(part: &WorkspaceHarness) -> String {
    line(part, "debug dump material dialog:")
}

/// Whether the dialog is open.
fn open(part: &WorkspaceHarness) -> bool {
    let start = "debug dump material dialog:";
    part.dump().iter().any(|line| line.starts_with(start))
}

/// Gives the bodies `picked`, by their rows, the material `name`.
fn assign(part: &mut WorkspaceHarness, picked: &[usize], name: &str) {
    part.msg("material");
    for row in picked {
        part.msg(&format!("part:{row}"));
    }
    part.msg(&format!("material:{name}"));
    part.msg("accept");
}

/// Undoes the last change, returning what Undo said it took back.
fn undo(part: &mut WorkspaceHarness) -> String {
    part.undo_notice(false).expect("Undo says what it did")
}

#[test]
fn the_dialog_lists_the_built_in_materials_before_the_project_has_any() {
    let mut part = cube();
    part.msg("part:0");
    part.msg("material");
    assert!(stored(&part).is_none(), "opening writes nothing");
    let dump = part.dump();
    let listed: Vec<&String> = dump
        .iter()
        .filter(|line| line.starts_with("debug dump listed material:"))
        .collect();
    assert_eq!(listed.len(), materials::BUILT_IN.len());
    assert!(listed.iter().all(|line| line.ends_with("(built in)")));
    assert!(listed
        .iter()
        .any(|line| line.contains("\"PLA\" 1.24 g/cm³")));
    for (unit, density) in [
        ("m", "\"PLA\" 1240 kg/m³"),
        ("in", "\"PLA\" 0.0448 lb/in³"),
        ("cm", "\"PLA\" 1.24 g/cm³"),
    ] {
        part.msg("cancel");
        part.msg(&format!("units:{unit}"));
        part.msg("material");
        let dump = part.dump();
        assert!(dump.iter().any(|line| line.contains(density)), "{unit}");
    }
}

#[test]
fn a_material_clicked_for_a_clicked_body_is_written_on_accept_and_undone_by_name() {
    let mut part = cube();
    part.ui_msg("part:0");
    part.ui_msg("material");
    assert!(dialog(&part).contains("bodies=[\"Part 1\"] chosen=\"none\""));
    let abs = part.ui_text("ABS").expect("the list shows ABS");
    part.ui_click(abs.center());
    assert!(dialog(&part).contains("chosen=\"ABS\" changed=true"));
    assert_eq!(bodies(&part), ["none"], "Accept writes, not the click");
    let accept = part.ui_text("Accept").expect("the footer shows");
    part.ui_click(accept.center());

    assert!(!open(&part));
    assert_eq!(bodies(&part), ["ABS"]);
    assert_eq!(held(&part, "ABS").id, built_in_named("ABS").unwrap().id);
    let notice = undo(&mut part);
    assert!(
        notice.contains("setting the material of Part 1"),
        "{notice}"
    );
    assert_eq!(bodies(&part), ["none"]);
    assert!(!held(&part, "ABS").deleted, "Undo keeps the material");
    part.msg("redo");
    assert_eq!(bodies(&part), ["ABS"]);
}

#[test]
fn rows_and_clicks_in_the_view_add_and_remove_bodies_of_one_change() {
    let mut part = cubes(3);
    part.msg("part:0");
    part.msg("material");
    part.click_world([25.0, 5.0, 10.0]);
    part.msg("part:2");
    assert!(dialog(&part).contains(r#"bodies=["Part 1", "Part 2", "Part 3"]"#));
    part.click_world([5.0, 5.0, 10.0]);
    assert!(dialog(&part).contains(r#"bodies=["Part 2", "Part 3"]"#));
    part.msg("material:Steel");
    part.msg("accept");
    assert_eq!(bodies(&part), ["none", "Steel", "Steel"]);
    let notice = undo(&mut part);
    assert!(notice.contains("Part 2 and Part 3"), "{notice}");
    assert_eq!(bodies(&part), ["none"; 3], "one Undo takes both back");
}

#[test]
fn a_body_that_inherits_keeps_no_material_through_a_reopen() {
    let mut part = mirrored_box("PLA");
    part.msg("part:1");
    part.msg("material");
    assert!(dialog(&part).contains("chosen=\"PLA\" changed=false"));
    part.msg("material:none");
    part.msg("accept");
    part.reopen();
    assert_eq!(bodies(&part), ["PLA", "none on purpose"]);
}

#[test]
fn a_project_that_takes_no_change_keeps_the_dialog_with_what_it_changed() {
    let mut part = cube();
    assign(&mut part, &[0], "PLA");
    part.msg("part:0");
    part.msg("material");
    part.msg("material:Steel");
    part.set_access(project::Access::View);
    part.msg("accept");
    assert!(part.has_dialog());
    assert_eq!(bodies(&part), ["PLA"]);

    part.set_access(project::Access::Edit);
    part.msg("accept");
    assert!(!part.has_dialog());
    assert_eq!(bodies(&part), ["Steel"]);
}

#[test]
fn a_refused_value_says_why_and_keeps_accept_from_writing_it() {
    let mut part = cube();
    assign(&mut part, &[0], "PLA");
    part.msg("part:0");
    part.msg("material");
    part.msg("materialduplicate:PLA");
    for (typed, sentence, taken) in [
        (
            "value:density=0",
            "A density is above 0 and at most 50 g/cm³.",
            "value:density=1.3",
        ),
        (
            "value:density=1,3",
            "Density: Enter a number like 1.24.",
            "value:density=1.3",
        ),
        (
            "materialname:PLA",
            "A material named PLA exists.",
            "materialname:PLA blue",
        ),
        (
            "materialname:PETG",
            "A material named PETG exists.",
            "materialname:PLA blue",
        ),
        (
            "materialname:",
            "A material needs a name.",
            "materialname:PLA blue",
        ),
        (
            "materialcolor:blue",
            "A color is a code like #E6E2D8.",
            "materialcolor:#2255CC",
        ),
        (
            "value:metalness=2",
            "Metalness is from 0 to 1.",
            "value:metalness=0.5",
        ),
    ] {
        part.msg(typed);
        assert!(part.ui_text(sentence).is_some(), "{typed}");
        assert!(dialog(&part).contains("accept=false"), "{typed}");
        part.msg("accept");
        assert!(open(&part), "{typed} keeps the dialog");
        part.msg(taken);
        assert!(part.ui_text(sentence).is_none(), "{taken}");
    }
    assert_eq!(bodies(&part), ["PLA"]);
    part.msg("accept");
    assert_eq!(bodies(&part), ["PLA blue"]);
    let blue = held(&part, "PLA blue");
    assert_eq!(blue.density, Some(1300.0));
    assert_eq!(materials::srgb_hex(blue.look.base_color), "#2255CC");
}

#[test]
fn the_fields_name_what_else_an_edit_changes_and_duplicate_spares_it() {
    let mut part = cubes(3);
    assign(&mut part, &[0, 1], "PLA");
    let first = part.data();
    part.create_tab(cadara_lib::workspaces::PART, "/Lid");
    add_box(&mut part, (0.0, 0.0), (10.0, 10.0));
    assign(&mut part, &[0], "PLA");
    part.show_tab_of(first);
    part.msg("part:0");
    part.msg("material");
    part.msg("materialedit");
    let both = "Also used by Part 2 and Lid. Duplicate it to change only the picked bodies.";
    assert!(part.ui_text(both).is_some());
    part.msg("part:1");
    let lid = "Also used by Lid. Duplicate it to change only the picked bodies.";
    assert!(part.ui_text(lid).is_some(), "Part 2 is picked too");
    part.msg("materialduplicate:PLA");
    assert!(part.ui_text(lid).is_none(), "nothing else uses the copy");
    part.msg("materialcolor:#2255CC");
    part.msg("accept");
    assert_eq!(bodies(&part), ["PLA copy", "PLA copy", "none"]);
    assert_ne!(
        materials::srgb_hex(held(&part, "PLA").look.base_color),
        "#2255CC"
    );
}

#[test]
fn cancel_drops_the_changes_and_esc_keeps_them_open() {
    let mut part = cube();
    part.msg("part:0");
    part.msg("material");
    part.msg("material:Brass");
    part.msg("escape");
    assert!(open(&part), "Esc keeps a changed dialog");
    assert!(part.notice().is_some(), "and says so");
    part.msg("cancel");
    assert!(!open(&part));
    assert!(stored(&part).is_none());
    part.msg("part:0");
    part.msg("material");
    part.msg("escape");
    assert!(!open(&part), "Esc closes an unchanged one");
}

#[test]
fn the_view_previews_what_accept_writes_and_nothing_once_the_dialog_closed() {
    use modeling_workspace::viewport::scene_nodes::MaterialPreview;
    let mut part = cubes(2);
    let preview = |part: &WorkspaceHarness| part.view_state().inbox.material_preview.clone();
    part.msg("part:1");
    part.msg("material");
    assert_eq!(preview(&part), None, "nothing changed");
    part.msg("material:Brass");
    let shown = preview(&part).expect("the view previews Brass");
    let model = part.view_state().view.model.clone().expect("a model shows");
    let of = |part: &WorkspaceHarness| MaterialPreview::of(&**part.view(), part.data(), &model);
    assert_ne!(shown, of(&part));
    part.msg("accept");
    assert_eq!(preview(&part), None);
    assert_eq!(shown, of(&part), "Accept writes what the view showed");
}

#[test]
fn another_tool_keeps_what_the_dialog_changed() {
    let mut part = cube();
    part.msg("part:0");
    part.msg("material");
    part.msg("material:Brass");
    part.msg("add:sketch");
    assert!(!open(&part));
    assert_eq!(bodies(&part), ["Brass"]);
}

#[test]
fn a_used_material_is_deleted_after_a_question_and_comes_back_as_it_was() {
    let mut part = cubes(2);
    assign(&mut part, &[0, 1], "PLA");
    part.msg("part:0");
    part.msg("material");
    part.msg("materialedit");
    part.msg("materialcolor:#2255CC");
    part.msg("accept");

    part.msg("part:0");
    part.msg("material");
    part.msg("materialdelete:PLA");
    let question = "Delete PLA? Bodies in Untitled 1 use it and will have no material.";
    assert!(part.ui_text(question).is_some());
    part.msg("escape");
    assert!(part.ui_text(question).is_none(), "Esc answers no");
    part.msg("materialdelete:PLA");
    part.msg("confirmdelete");
    part.msg("accept");
    assert_eq!(bodies(&part), ["none on purpose"; 2]);
    let notice = undo(&mut part);
    assert!(notice.contains("deleting PLA"), "{notice}");
    assert_eq!(bodies(&part), ["PLA"; 2]);

    part.msg("redo");
    part.msg("part:1");
    part.msg("material");
    let listed = line(&part, "debug dump listed material: \"PLA\"");
    assert!(listed.ends_with("(built in)"), "{listed}");
    part.msg("material:PLA");
    part.msg("accept");
    assert_eq!(bodies(&part), ["none on purpose", "PLA"]);
    let library = stored(&part).expect("the library stays");
    assert_eq!(library.materials().len(), 1, "no second PLA");
    let color = held(&part, "PLA").look.base_color;
    assert_eq!(materials::srgb_hex(color), "#2255CC");
}

#[test]
fn the_search_narrows_the_list_and_enter_takes_its_first() {
    let mut part = cube();
    part.ui_msg("part:0");
    part.ui_msg("material");
    let search = part.ui_fields()[0];
    part.ui_click(search.center());
    part.ui_type("steel");
    let listed = |part: &WorkspaceHarness| {
        part.dump()
            .iter()
            .filter(|line| line.starts_with("debug dump listed material:"))
            .count()
    };
    assert_eq!(listed(&part), 2);
    part.ui_key("Enter");
    assert!(dialog(&part).contains("chosen=\"Stainless steel 304\""));
}
