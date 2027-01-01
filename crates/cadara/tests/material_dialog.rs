//! The Material dialog and the mass Measure lists with what it gives a body
//! (`docs/specs/materials.md`, acceptance items 1 to 4, 9 and 14 to 16).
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

/// The file `part` exports as `format`.
fn exported(part: &mut WorkspaceHarness, format: &str) -> Vec<u8> {
    let file = format!("cadara-materials-{}.{format}", std::process::id());
    let path = std::env::temp_dir().join(file);
    part.msg(&format!("export:{format}:{}", path.display()));
    part.finish_export();
    let bytes = std::fs::read(&path).expect("the export writes the file");
    std::fs::remove_file(&path).expect("the file was just read");
    bytes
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

fn field(part: &WorkspaceHarness, name: &str) -> String {
    let fields = line(part, "debug dump material fields:");
    let at = fields.find(&format!("{name}=")).expect("the field shows");
    fields[at..].to_owned()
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

/// What Measure lists once it computed it.
fn measured(part: &WorkspaceHarness) -> String {
    for _ in 0..500 {
        let measured = line(part, "debug dump measure:");
        if measured.contains("computing=false") {
            return measured;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("Measure still computes");
}

/// What Measure says of the mass of the body on row `row`.
fn mass(part: &mut WorkspaceHarness, row: usize) -> String {
    part.msg("measure");
    part.msg(&format!("part:{row}"));
    let measured = measured(part);
    part.msg("measure");
    let from = measured.find("mass=").expect("the line holds the mass");
    let to = measured.find(" computing=").expect("the line ends so");
    measured[from + 5..to].to_owned()
}

/// The center of mass Measure lists.
fn center_of_mass(part: &WorkspaceHarness) -> [f64; 3] {
    let measured = measured(part);
    let (_, center) = measured
        .split_once("CenterOfMass([")
        .expect("a body has one");
    let (center, _) = center.split_once(']').expect("the list ends");
    let center: Vec<f64> = center
        .split(", ")
        .map(|n| n.parse().expect("a number"))
        .collect();
    center.try_into().expect("three numbers")
}

/// Undoes the last change, returning what Undo said it took back.
fn undo(part: &mut WorkspaceHarness) -> String {
    part.undo_notice(false).expect("Undo says what it did")
}

fn grams(shown: &str) -> String {
    format!("Some(Ok(\"{shown}\"))")
}

fn unknown(sentence: &str) -> String {
    format!("Some(Err(\"{sentence}\"))")
}

#[test]
fn the_dialog_has_the_name_its_menu_entry_and_its_button_have() {
    let mut part = cube();
    part.msg("partmenu:0");
    assert!(part.ui_text("Material and color\u{2026}").is_some());
    part.msg("escape");
    part.msg("part:0");
    part.msg("material");
    assert!(open(&part));
    assert!(part.ui_text("Material and color").is_some());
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
fn a_ten_millimeter_cube_of_a_thousand_kilograms_per_cubic_meter_weighs_one_gram() {
    let mut part = cube();
    part.msg("part:0");
    part.msg("material");
    part.msg("materialnew");
    part.msg("value:density=1");
    part.msg("accept");
    assert_eq!(held(&part, "Material 1").density, Some(1000.0));
    for unit in ["mm", "cm", "m", "in"] {
        part.msg(&format!("units:{unit}"));
        assert_eq!(mass(&mut part, 0), grams("1 g"), "in {unit}");
    }
}

#[test]
fn a_density_typed_in_another_unit_is_the_same_density() {
    let mut part = cube();
    part.msg("part:0");
    part.msg("material");
    part.msg("materialduplicate:Steel");
    part.msg("value:density=60");
    assert!(dialog(&part).contains("accept=false"));
    part.msg("densityunit:kg/m3");
    assert!(field(&part, "Density").starts_with("Density=\"7850\""));
    part.msg("densityunit:lb/in3");
    assert!(field(&part, "Density").starts_with("Density=\"0.283599\""));
    part.msg("accept");
    assert_eq!(
        held(&part, "Steel copy").density,
        Some(7850.0),
        "switching the unit stores nothing"
    );
    assert_eq!(mass(&mut part, 0), grams("7.85 g"));
}

#[test]
fn measure_says_what_a_body_without_a_mass_needs() {
    let mut part = cubes(2);
    let none = "Mass: no material. Set one with Material and color… in the Parts panel.";
    assert_eq!(mass(&mut part, 0), unknown(none));
    part.msg("part:0");
    part.msg("material");
    part.msg("materialnew");
    part.msg("materialname:Shop resin");
    part.msg("accept");
    assert_eq!(
        mass(&mut part, 0),
        unknown("Mass: Shop resin has no density.")
    );
    assert_eq!(mass(&mut part, 1), unknown(none));
}

#[test]
fn a_mirrored_copy_weighs_the_same_and_centers_on_the_other_side() {
    let mut part = mirrored_box("Steel");
    assert_eq!(bodies(&part), ["Steel", "Steel inherited"]);
    assert_eq!(mass(&mut part, 0), grams("15.7 g"));
    assert_eq!(mass(&mut part, 1), grams("15.7 g"));
    part.msg("measure");
    part.msg("part:1");
    let [x, y, z] = center_of_mass(&part);
    assert!((x + 20.0).abs() < 1e-9 && (y - 5.0).abs() < 1e-9 && (z - 5.0).abs() < 1e-9);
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
fn a_density_edited_in_one_part_weighs_every_part_until_its_undo() {
    let mut part = cube();
    assign(&mut part, &[0], "PLA");
    let first = part.data();
    let second = part.create_tab(cadara_lib::workspaces::PART, "/Second");
    add_box(&mut part, (0.0, 0.0), (10.0, 10.0));
    assign(&mut part, &[0], "PLA");
    assert_eq!(mass(&mut part, 0), grams("1.24 g"));

    part.show_tab_of(first);
    part.msg("part:0");
    part.msg("material");
    part.msg("materialedit");
    part.msg("value:density=2");
    part.msg("accept");
    part.show_tab_of(second);
    assert_eq!(mass(&mut part, 0), grams("2 g"));

    part.show_tab_of(first);
    let notice = undo(&mut part);
    assert!(notice.contains("editing PLA"), "{notice}");
    part.show_tab_of(second);
    assert_eq!(mass(&mut part, 0), grams("1.24 g"));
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
fn the_search_narrows_the_list_and_enter_takes_the_closest_name() {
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
    assert!(dialog(&part).contains("chosen=\"Steel\""), "its whole name");

    let mut enter = |text: &str| {
        part.ui_msg(&format!("materialsearch:{text}"));
        part.ui_click(search.center());
        part.ui_key("Enter");
        dialog(&part)
    };
    let stainless = "chosen=\"Stainless steel 304\"";
    assert!(enter("stainless").contains(stainless));
    // Of the names that start with it the shortest wins.
    assert!(enter("st").contains("chosen=\"Steel\""));
    // Without one that starts with it, the first in the list.
    assert!(enter("steel 304").contains(stainless));
}

#[test]
fn the_materials_for_printing_come_before_the_other_built_in_ones() {
    let mut part = cube();
    part.ui_msg("part:0");
    part.ui_msg("material");
    let names = |part: &WorkspaceHarness| -> Vec<String> {
        part.dump()
            .iter()
            .filter(|line| line.starts_with("debug dump listed material:"))
            .map(|line| line.split('"').nth(1).unwrap().to_owned())
            .collect()
    };
    let printing = [
        "PLA",
        "PETG",
        "ABS",
        "ASA",
        "TPU 95A",
        "Nylon (PA12)",
        "Resin (standard)",
    ];
    let all = names(&part);
    assert_eq!(all[..7], printing);
    assert!(all[7..].is_sorted_by_key(|name| name.to_lowercase()));
    let below = |part: &mut WorkspaceHarness, above: &str, text: &str| {
        part.ui_text(above).unwrap().y < part.ui_text(text).unwrap().y
    };
    assert!(below(&mut part, "For 3D printing", "PLA"));

    part.ui_msg("materialsearch:print");
    assert_eq!(names(&part), printing);

    // Copied into the project it leaves the group, which keeps the others.
    part.ui_msg("material:PLA");
    part.ui_msg("accept");
    part.ui_msg("part:0");
    part.ui_msg("material");
    assert_eq!(names(&part)[..2], ["PLA", "PETG"]);
    assert!(below(&mut part, "In this project", "PLA"));
    assert!(below(&mut part, "PLA", "For 3D printing"));
}

#[test]
fn searching_for_a_color_offers_a_material_in_one() {
    let mut part = cube();
    part.ui_msg("part:0");
    part.ui_msg("material");
    let search = part.ui_fields()[0].center();
    let none = "No material has this name. For a color of your own, press New material.";
    let offer = "New material in a color of your own";
    part.ui_msg("materialsearch:red");
    assert!(part.ui_text(none).is_some());
    assert!(part.ui_text(offer).is_none());
    for text in ["color", "Colour"] {
        part.ui_msg(&format!("materialsearch:{text}"));
        assert!(part.ui_text(none).is_none());
        assert!(part.ui_text(offer).is_some(), "{text}");
    }
    part.ui_click(search);
    part.ui_key("Enter");
    assert!(dialog(&part).contains("chosen=\"Material 1\""));
    // Its color comes right after its name.
    let mut at = |text: &str| part.ui_text(text).unwrap().y;
    assert!(at("Name") < at("Color") && at("Color") < at("Density"));
}

#[test]
fn a_selected_part_offers_its_material_and_color() {
    let mut part = cube();
    part.msg("part:0");
    let bar = line(&part, "debug dump suggestions:");
    let tiles = r#"["Move", "Pattern", "Material and color", "Hide", "Flat pattern"]"#;
    assert!(bar.contains(tiles), "{bar}");
    part.msg("suggest:3");
    assert!(dialog(&part).contains("bodies="), "{}", dialog(&part));
}

#[test]
fn a_placed_part_weighs_with_the_materials_its_own_document_sets() {
    let mut tabs = WorkspaceHarness::assembly();
    let assembly = tabs.data();
    let leg = tabs.create_tab(cadara_lib::workspaces::PART, "/Leg");
    add_box(&mut tabs, (0.0, 0.0), (10.0, 10.0));
    add_box(&mut tabs, (20.0, 0.0), (30.0, 10.0));
    assign(&mut tabs, &[0], "PLA");
    tabs.show_tab_of(assembly);
    // `insertsrc` counts the documents by name, so `Leg` follows `Assembly`.
    tabs.msg("insertsrc:1");
    tabs.msg("value:x=100");
    tabs.msg("value:rotate_z=90");
    tabs.msg("accept");
    assert_eq!(
        mass(&mut tabs, 0),
        unknown("Mass: no material. Set one in Leg.")
    );

    tabs.show_tab_of(leg);
    assign(&mut tabs, &[1], "Steel");
    tabs.show_tab_of(assembly);
    assert_eq!(mass(&mut tabs, 0), grams("9.09 g"));
    tabs.msg("measure");
    tabs.msg("part:0");
    let [x, y, z] = center_of_mass(&tabs);
    let toward_steel = (1.24 * 5.0 + 7.85 * 25.0) / 9.09 - 15.0;
    // The draft turned the part about its middle, which lies at 15, 5 in the part.
    assert!((x - 115.0).abs() < 1e-9, "{x}");
    assert!((y - 5.0 - toward_steel).abs() < 1e-9, "{y}");
    assert!((z - 5.0).abs() < 1e-9, "{z}");
}

#[test]
fn every_piece_of_a_bar_cut_twice_at_once_weighs_and_follows_the_bar() {
    let mut part = WorkspaceHarness::part();
    add_box(&mut part, (0.0, 0.0), (50.0, 10.0));
    assign(&mut part, &[0], "PLA");
    part.msg("add:sketch");
    part.msg("plane:xy");
    for x in [10.0, 30.0] {
        part.msg("tool:rect");
        part.click_sketch(x, -5.0);
        part.click_sketch(x + 2.0, 15.0);
    }
    part.msg("finish");
    part.msg("add:extrude");
    for x in [11.0, 31.0] {
        part.click_world([x, -2.5, 0.0]);
    }
    part.msg("emode:subtract");
    part.msg("extent:through");
    part.msg("accept");
    let mut shown = bodies(&part);
    shown.sort();
    assert_eq!(shown, ["PLA", "PLA inherited", "PLA inherited"]);
    let mut masses = [0, 1, 2].map(|row| mass(&mut part, row));
    masses.sort();
    // 10, 18 and 18 mm of the bar at 1.24 mg/mm³.
    assert_eq!(
        masses,
        [grams("1.24 g"), grams("2.232 g"), grams("2.232 g")]
    );
    let pla = materials::srgb8(held(&part, "PLA").look.base_color);
    let step = occara::step::read(&exported(&mut part, "step")).expect("a STEP file");
    let colors = step.solids.iter().map(|solid| solid.color);
    assert_eq!(colors.collect::<Vec<_>>(), [Some(pla); 3]);
}

#[test]
fn a_part_exports_its_bodies_in_their_materials() {
    let mut part = cubes(3);
    assign(&mut part, &[0], "PLA");
    assign(&mut part, &[2], "Steel");
    let hex = |name: &str| materials::srgb_hex(held(&part, name).look.base_color);
    let bases = ["PLA", "Steel"]
        .map(|name| format!(r#"<base name="{name}" displaycolor="{}"/>"#, hex(name)));
    let colors = ["PLA", "Steel"].map(|name| materials::srgb8(held(&part, name).look.base_color));

    let package = std::io::Cursor::new(exported(&mut part, "3mf"));
    let mut archive = zip::ZipArchive::new(package).expect("a zip archive");
    let model = archive.by_name("3D/3dmodel.model").expect("the model");
    let model = std::io::read_to_string(model).expect("UTF-8");
    for base in bases {
        assert_eq!(model.matches(&base).count(), 1, "{base}");
    }
    let tags: Vec<_> = model
        .split("<object ")
        .skip(1)
        .map(|object| object.split_once('>').expect("a tag").0)
        .collect();
    assert_eq!(
        tags,
        [
            r#"id="1" name="Part 1" type="model" pid="4" pindex="0""#,
            r#"id="2" name="Part 2" type="model""#,
            r#"id="3" name="Part 3" type="model" pid="4" pindex="1""#,
        ]
    );

    let step = occara::step::read(&exported(&mut part, "step")).expect("a STEP file");
    let read: Vec<_> = step
        .solids
        .iter()
        .map(|solid| (solid.name.as_deref(), solid.color))
        .collect();
    assert_eq!(
        read,
        [
            (Some("Part 1"), Some(colors[0])),
            (Some("Part 2"), None),
            (Some("Part 3"), Some(colors[1])),
        ]
    );
}
