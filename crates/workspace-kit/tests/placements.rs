//! The notes a part edited in place shows about its placements, in the words of
//! `docs/specs/edit-in-place.md` section 3.3.
#![cfg(not(target_arch = "wasm32"))]

use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::Unit;
use modeling_module::parameters::Parameters;
use workspace_kit::placements::{field_note, row_notes, Placement};

/// Leg's `length` of 680 mm and `width` reading `length / 10`.
fn leg() -> (Parameters, Parameter, Parameter) {
    let length = Parameter::new("length", "680 mm");
    let width = Parameter::new("width", "length / 10");
    let mut table = Parameters::default();
    table.set(length.clone());
    table.set(width.clone());
    (table, length, width)
}

/// Leg 1 to Leg 4, Leg 2 overriding `length` with `override_text`, `edited` the one edited.
fn placements(length: &Parameter, override_text: &str, edited: usize) -> Vec<Placement> {
    (1..=4)
        .map(|n| Placement {
            name: format!("Leg {n}"),
            edited: n == edited,
            overrides: if n == 2 {
                ParameterOverrides::from([(
                    length.id,
                    Expression::new(override_text, Units::default()),
                )])
            } else {
                ParameterOverrides::new()
            },
        })
        .collect()
}

fn notes(parameter: &Parameter, table: &Parameters, placements: &[Placement]) -> Vec<String> {
    row_notes(
        parameter,
        table,
        &[],
        placements,
        Some(Unit::Millimeter),
        Units::default(),
    )
}

#[test]
fn the_edited_placement_s_override_comes_first() {
    let (table, length, _) = leg();
    assert_eq!(
        notes(&length, &table, &placements(&length, "820 mm", 2)),
        [
            "Leg 2 (this one) uses 820 mm",
            "Leg 1, Leg 3 and Leg 4: 680 mm"
        ]
    );
}

#[test]
fn the_edited_placement_without_overrides_leads_the_placements_of_the_source_s_value() {
    let (table, length, _) = leg();
    assert_eq!(
        notes(&length, &table, &placements(&length, "820 mm", 1)),
        [
            "Leg 1 (this one), Leg 3 and Leg 4: 680 mm",
            "Leg 2 uses 820 mm"
        ]
    );
}

#[test]
fn the_edited_placement_leads_its_group_wherever_it_is_placed() {
    let (table, length, _) = leg();
    assert_eq!(
        notes(&length, &table, &placements(&length, "820 mm", 3)),
        [
            "Leg 3 (this one), Leg 1 and Leg 4: 680 mm",
            "Leg 2 uses 820 mm"
        ]
    );
}

#[test]
fn a_value_read_from_an_overridden_parameter_names_it() {
    let (table, length, width) = leg();
    assert_eq!(
        notes(&width, &table, &placements(&length, "820 mm", 2)),
        [
            "Leg 2 (this one): 82 mm, from its length",
            "Leg 1, Leg 3 and Leg 4: 68 mm"
        ]
    );
}

#[test]
fn an_overriding_expression_shows_with_its_value() {
    let (mut table, length, _) = leg();
    table.set(Parameter::new("height", "450 mm"));
    assert_eq!(
        notes(&length, &table, &placements(&length, "height * 2", 2))[0],
        "Leg 2 (this one) uses height * 2 = 900 mm"
    );
}

#[test]
fn every_placement_taking_the_source_s_value_is_counted() {
    let (table, length, _) = leg();
    let mut placements = placements(&length, "820 mm", 3);
    placements[1].overrides.clear();
    assert_eq!(
        notes(&length, &table, &placements),
        ["All 4 placements: 680 mm"]
    );
    assert_eq!(
        notes(&length, &table, &placements[..1]),
        ["Leg 1: 680 mm"],
        "one placement is named"
    );
}

#[test]
fn a_dialog_field_names_the_edited_placement_s_value_where_it_differs() {
    let (table, length, _) = leg();
    let placements = placements(&length, "820 mm", 2);
    let note = |text: &str, at: &Placement| {
        field_note(
            &Expression::new(text, Units::default()),
            Unit::Millimeter,
            &table,
            &[],
            at,
            Units::default(),
        )
    };
    assert_eq!(
        note("length", &placements[1]).as_deref(),
        Some("Leg 2 (this one) uses 820 mm")
    );
    assert_eq!(
        note("width", &placements[1]).as_deref(),
        Some("Leg 2 (this one): 82 mm, from its length")
    );
    assert_eq!(
        note("length", &placements[0]),
        None,
        "Leg 1 takes Leg's value"
    );
    assert_eq!(
        note("12 mm", &placements[1]),
        None,
        "a plain number reads no parameter"
    );
}
