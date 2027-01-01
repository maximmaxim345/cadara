//! The library's changes apply as `docs/specs/materials.md` section 2 says, and store in the form
//! `docs/specs/saved-format.md` section 15 shows.

use materials::{
    built_in_named, Library, LibraryChange, Look, Material, MaterialChange, MaterialsModule,
};
use module::{DataSection, Module};
use serde_json::json;
use uuid::{uuid, Uuid};

const OWN: Uuid = uuid!("a1a1a1a1-0000-4000-8000-000000000001");

fn pla() -> Material {
    built_in_named("PLA").expect("PLA is built in").material()
}

fn library(changes: impl IntoIterator<Item = LibraryChange>) -> Library {
    let mut library = Library::default();
    for change in changes {
        library.apply(change);
    }
    library
}

fn edit(id: Uuid, change: MaterialChange) -> LibraryChange {
    LibraryChange::Edit { id, change }
}

#[test]
fn the_module_has_the_id_the_format_fixes_at_version_1() {
    assert_eq!(
        MaterialsModule::uuid(),
        uuid!("6d8a1de6-4086-42b7-9e56-c53a4175b4f4")
    );
    assert_eq!(MaterialsModule::version(), 1);
}

#[test]
fn every_change_stores_in_the_form_the_spec_shows() {
    let id = pla().id;
    let stored = [
        LibraryChange::Add(pla()),
        LibraryChange::Add(Material::new(OWN, "Blue PLA")),
        edit(id, MaterialChange::SetName("PLA white".into())),
        edit(id, MaterialChange::SetDensity(Some(1250.0))),
        edit(id, MaterialChange::SetDensity(None)),
        edit(id, MaterialChange::SetBaseColor([0.5, 0.25, 0.125])),
        edit(id, MaterialChange::SetBaseMetalness(1.0)),
        edit(id, MaterialChange::SetSpecularRoughness(0.2)),
        LibraryChange::Delete(id),
    ]
    .map(|change| serde_json::to_value(change).expect("a change serializes"));
    let pla = "0bde1447-db36-4322-9228-e4c800b784d9";
    assert_eq!(
        stored,
        [
            json!({"Add": {"id": pla, "name": "PLA", "density": 1240.0, "look": {
                "base_color": [0.791, 0.761, 0.687], "base_metalness": 0.0,
                "specular_roughness": 0.45}}}),
            json!({"Add": {"id": OWN, "name": "Blue PLA", "look": {
                "base_color": [0.8, 0.8, 0.8], "base_metalness": 0.0,
                "specular_roughness": 0.3}}}),
            json!({"Edit": {"id": pla, "change": {"SetName": "PLA white"}}}),
            json!({"Edit": {"id": pla, "change": {"SetDensity": 1250.0}}}),
            json!({"Edit": {"id": pla, "change": {"SetDensity": null}}}),
            json!({"Edit": {"id": pla, "change": {"SetBaseColor": [0.5, 0.25, 0.125]}}}),
            json!({"Edit": {"id": pla, "change": {"SetBaseMetalness": 1.0}}}),
            json!({"Edit": {"id": pla, "change": {"SetSpecularRoughness": 0.2}}}),
            json!({"Delete": pla}),
        ]
    );
}

#[test]
fn the_library_stores_its_materials_in_order_and_leaves_out_what_is_unset() {
    let lib = library([
        LibraryChange::Add(Material::new(OWN, "Blue PLA")),
        LibraryChange::Add(pla()),
        LibraryChange::Delete(pla().id),
    ]);
    let stored = serde_json::to_value(&lib).expect("the library serializes");
    assert_eq!(stored["materials"][0]["name"], "Blue PLA");
    assert!(stored["materials"][0].get("density").is_none());
    assert!(stored["materials"][0].get("deleted").is_none());
    assert_eq!(stored["materials"][1]["deleted"], true);
    let read: Library = serde_json::from_value(stored).expect("the library reads back");
    assert_eq!(read, lib);
}

#[test]
fn a_material_without_optional_fields_reads_with_their_defaults() {
    let read: Material = serde_json::from_value(json!({"id": OWN, "name": "Bare"}))
        .expect("a material with only its id and name reads");
    assert_eq!(read, Material::new(OWN, "Bare"));
    let look: Look = serde_json::from_value(json!({"base_metalness": 1.0})).expect("reads");
    assert_eq!(look.base_color, [0.8, 0.8, 0.8]);
    assert!((look.specular_roughness - 0.3).abs() < f64::EPSILON);
}

#[test]
fn adding_an_id_the_library_holds_keeps_its_values_and_clears_deleted() {
    let id = pla().id;
    let lib = library([
        LibraryChange::Add(pla()),
        edit(id, MaterialChange::SetDensity(Some(1300.0))),
        LibraryChange::Delete(id),
        LibraryChange::Add(pla()),
    ]);
    assert_eq!(lib.materials().len(), 1, "one id is one material");
    let held = lib.get(id).expect("held");
    assert!(!held.deleted);
    assert_eq!(held.density, Some(1300.0), "the stored values stay");
}

#[test]
fn a_delete_keeps_the_values_and_an_edit_of_a_deleted_material_keeps_it_deleted() {
    let id = pla().id;
    let lib = library([
        LibraryChange::Add(pla()),
        LibraryChange::Delete(id),
        edit(id, MaterialChange::SetBaseMetalness(0.5)),
    ]);
    let held = lib.get(id).expect("a deleted material still resolves");
    assert!(held.deleted);
    assert!((held.look.base_metalness - 0.5).abs() < f64::EPSILON);
    assert_eq!(held.density, Some(1240.0));
    assert_eq!(lib.listed().count(), 0, "the lists leave it out");
}

#[test]
fn an_edit_or_delete_of_a_missing_id_changes_nothing() {
    let before = library([LibraryChange::Add(pla())]);
    let mut after = before.clone();
    after.apply(edit(OWN, MaterialChange::SetName("Ghost".into())));
    after.apply(LibraryChange::Delete(OWN));
    assert_eq!(after, before);
}

#[test]
fn each_edit_sets_its_own_field_only() {
    let id = pla().id;
    let lib = library([
        LibraryChange::Add(pla()),
        edit(id, MaterialChange::SetName("PLA white".into())),
        edit(id, MaterialChange::SetDensity(None)),
        edit(id, MaterialChange::SetBaseColor([0.1, 0.2, 0.3])),
        edit(id, MaterialChange::SetBaseMetalness(1.0)),
        edit(id, MaterialChange::SetSpecularRoughness(0.9)),
    ]);
    assert_eq!(
        lib.get(id),
        Some(&Material {
            id,
            name: "PLA white".into(),
            density: None,
            look: Look {
                base_color: [0.1, 0.2, 0.3],
                base_metalness: 1.0,
                specular_roughness: 0.9,
            },
            deleted: false,
        })
    );
}

#[test]
fn a_second_material_of_one_name_shows_numbered_and_a_deleted_one_says_so() {
    let second = uuid!("a1a1a1a1-0000-4000-8000-000000000002");
    let lib = library([
        LibraryChange::Add(Material::new(OWN, "PLA")),
        LibraryChange::Add(pla()),
        LibraryChange::Add(Material::new(second, "PLA")),
    ]);
    assert_eq!(lib.shown_name(OWN).as_deref(), Some("PLA"));
    assert_eq!(lib.shown_name(pla().id).as_deref(), Some("PLA (2)"));
    assert_eq!(lib.shown_name(second).as_deref(), Some("PLA (3)"));
    let mut lib = lib;
    lib.apply(LibraryChange::Delete(OWN));
    assert_eq!(lib.shown_name(OWN).as_deref(), Some("PLA (deleted)"));
    assert_eq!(lib.shown_name(pla().id).as_deref(), Some("PLA"));
    assert_eq!(lib.shown_name(Uuid::nil()), None);
}

#[test]
fn a_new_material_takes_the_lowest_free_number() {
    let mut lib = Library::default();
    assert_eq!(lib.new_name(), "Material 1");
    lib.apply(LibraryChange::Add(Material::new(OWN, "Material 1")));
    lib.apply(LibraryChange::Add(Material::new(
        uuid!("a1a1a1a1-0000-4000-8000-000000000002"),
        "Material 3",
    )));
    assert_eq!(lib.new_name(), "Material 2");
}

#[test]
fn a_damaged_value_reads_as_unknown_or_clamped() {
    let mut material = Material::new(OWN, "Odd");
    for density in [f64::NAN, f64::INFINITY, 0.0, -5.0] {
        material.density = Some(density);
        assert_eq!(material.valid_density(), None, "{density}");
    }
    material.density = Some(7850.0);
    assert_eq!(material.valid_density(), Some(7850.0));
    let look = Look {
        base_color: [1.5, -0.2, f64::NAN],
        base_metalness: 2.0,
        specular_roughness: f64::NAN,
    }
    .clamped();
    assert_eq!(look.base_color, [1.0, 0.0, 0.8]);
    assert!((look.base_metalness - 1.0).abs() < f64::EPSILON);
    assert!((look.specular_roughness - 0.3).abs() < f64::EPSILON);
}

#[test]
fn undo_names_say_what_changed() {
    let id = pla().id;
    assert_eq!(
        Library::undo_history_name(&LibraryChange::Add(pla())),
        "Add PLA"
    );
    assert_eq!(
        Library::undo_history_name(&edit(id, MaterialChange::SetName("White".into()))),
        "Rename material to White"
    );
    assert_eq!(
        Library::undo_history_name(&edit(id, MaterialChange::SetDensity(None))),
        "Edit material"
    );
    assert_eq!(
        Library::undo_history_name(&LibraryChange::Delete(id)),
        "Delete material"
    );
}

#[test]
fn changes_compete_over_one_field_or_over_being_deleted() {
    let [id, other] = [pla().id, OWN];
    let name = |id, name: &str| edit(id, MaterialChange::SetName(name.into()));
    let density = edit(id, MaterialChange::SetDensity(None));
    let add = LibraryChange::Add(pla());
    let delete = LibraryChange::Delete(id);
    assert!(name(id, "A").competes_with(&name(id, "B")));
    assert!(add.competes_with(&delete));
    assert!(!name(id, "A").competes_with(&name(other, "A")));
    assert!(!name(id, "A").competes_with(&density));
    assert!(!name(id, "A").competes_with(&delete));
    assert!(!delete.competes_with(&LibraryChange::Delete(other)));
}

#[test]
fn every_field_goes_back_to_what_it_was() {
    let id = pla().id;
    let old = library([LibraryChange::Add(pla())]);
    let mut new = old.clone();
    for change in [
        LibraryChange::Add(Material::new(OWN, "Blue")),
        edit(id, MaterialChange::SetName("Dust".into())),
        edit(id, MaterialChange::SetDensity(None)),
        edit(id, MaterialChange::SetBaseColor([0.1, 0.2, 0.3])),
        edit(id, MaterialChange::SetBaseMetalness(1.0)),
        edit(id, MaterialChange::SetSpecularRoughness(0.9)),
        LibraryChange::Delete(id),
    ] {
        new.apply(change);
    }
    assert!(old.changes_back_to(&old).is_empty());
    let back = new.changes_back_to(&old);
    assert_eq!(back.len(), 6);
    for change in back {
        new.apply(change);
    }
    assert_eq!(new.get(id), old.get(id));
    assert!(new.get(OWN).is_some(), "the added one stays");

    // One the old state had deleted stays listed.
    let gone = library([LibraryChange::Add(pla()), LibraryChange::Delete(id)]);
    assert!(old.changes_back_to(&gone).is_empty());
}
