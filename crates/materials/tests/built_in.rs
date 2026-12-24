//! The built in list of `docs/specs/materials.md` section 4: stable ids, values in range, colors
//! matching their sRGB codes.

use materials::{built_in, built_in_named, linear_from_srgb_hex, srgb_hex, BUILT_IN, MAX_DENSITY};
use std::collections::BTreeSet;
use uuid::uuid;

#[test]
fn the_list_has_the_spec_materials_once_each() {
    assert_eq!(BUILT_IN.len(), 22);
    let ids: BTreeSet<_> = BUILT_IN.iter().map(|m| m.id).collect();
    let names: BTreeSet<_> = BUILT_IN.iter().map(|m| m.name.to_lowercase()).collect();
    assert_eq!(ids.len(), BUILT_IN.len());
    assert_eq!(names.len(), BUILT_IN.len());
}

#[test]
fn ids_never_change() {
    // A project holds a copied material under this id, so a new id would add a second PLA.
    let pinned = [
        ("PLA", uuid!("0bde1447-db36-4322-9228-e4c800b784d9")),
        ("Steel", uuid!("75163e17-f310-4b8e-beea-3f8a956f7f6e")),
        (
            "Aluminium 6061",
            uuid!("6102c142-8993-4276-8316-a957d95e3543"),
        ),
        ("Rubber", uuid!("d7fd7af7-28eb-4ce8-bc1d-46c1b700a95f")),
    ];
    for (name, id) in pinned {
        assert_eq!(built_in_named(name).map(|m| m.id), Some(id), "{name}");
        assert_eq!(built_in(id).map(|m| m.name), Some(name));
    }
}

#[test]
fn every_value_lies_in_its_range() {
    for m in BUILT_IN {
        assert!(m.density > 0.0 && m.density <= MAX_DENSITY, "{}", m.name);
        assert!(
            m.base_color.iter().all(|c| (0.0..=1.0).contains(c)),
            "{}",
            m.name
        );
        assert!(
            m.base_metalness == 0.0 || m.base_metalness == 1.0,
            "{}",
            m.name
        );
        assert!((0.0..=1.0).contains(&m.specular_roughness), "{}", m.name);
    }
}

#[test]
fn each_stored_color_shows_as_its_srgb_code() {
    for m in BUILT_IN {
        assert_eq!(srgb_hex(m.base_color), m.srgb, "{}", m.name);
    }
}

#[test]
fn each_hand_picked_color_is_its_srgb_code_made_linear() {
    // The metals' linear colors are measured data, their codes only round them for display.
    for m in BUILT_IN.iter().filter(|m| m.base_metalness == 0.0) {
        let linear = linear_from_srgb_hex(m.srgb).expect("a hex code");
        for (stored, exact) in m.base_color.iter().zip(linear) {
            assert!(
                (stored - exact).abs() <= 0.0006,
                "{}: {stored} {exact}",
                m.name
            );
        }
    }
}

#[test]
fn only_glass_acrylic_and_polycarbonate_draw_opaque_for_now() {
    let opaque: Vec<_> = BUILT_IN
        .iter()
        .filter(|m| m.draws_opaque_for_now)
        .map(|m| m.name)
        .collect();
    assert_eq!(opaque, ["Polycarbonate", "Acrylic (PMMA)", "Glass"]);
}

#[test]
fn a_copy_carries_the_built_in_values_only() {
    let pla = built_in_named("pla").expect("names match ignoring case");
    let copy = pla.material();
    assert_eq!(copy.id, pla.id);
    assert_eq!(copy.name, "PLA");
    assert_eq!(copy.density, Some(1240.0));
    assert_eq!(copy.look.base_color, pla.base_color);
    assert!(!copy.deleted);
}
