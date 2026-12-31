//! What a command says about an expression that has no value.

use design_tools::commands::part_edit::Edit;
use design_tools::commands::sketch_edit::{Anchor, Edit as SketchEdit, Length, Plane, Target};
use design_tools::{part_edit, sketch_edit, PlanError};
use modeling_module::persistent_data::PersistentData;
use module::DataSection;
use uuid::Uuid;

const TAKES: &str = "An expression takes numbers, fractions, parentheses, + - * /, the units mm, cm, m, in, deg and rad, and names of parameters.";

fn add(name: &str, expression: &str) -> Edit {
    Edit::AddParameter {
        name: name.into(),
        expression: expression.into(),
    }
}

fn part(parameters: &[(&str, &str)]) -> (PersistentData, Vec<Uuid>) {
    let mut part = PersistentData::default();
    let ids = parameters.iter().map(|(name, expression)| {
        let edit = add(name, expression);
        let (writes, id, _) =
            part_edit::plan(&part, &part.build(), &edit, Uuid::new_v4()).expect(name);
        for tx in writes {
            part.apply(tx);
        }
        id
    });
    let ids = ids.collect();
    (part, ids)
}

fn refused(part: &PersistentData, edit: &Edit) -> String {
    match part_edit::plan(part, &part.build(), edit, Uuid::new_v4()) {
        Err(PlanError::Design(why) | PlanError::Input(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_function_is_named_with_its_place_and_what_works() {
    let (part, _) = part(&[("width", "40 mm"), ("tilt", "30 deg")]);
    assert_eq!(
        refused(&part, &add("run", "width * sin(tilt)")),
        format!("\"sin\" at character 9 is no function, expressions have none. Work the value out and give the number. {TAKES} The parameters are \"width\", \"tilt\"."),
    );
    assert_eq!(
        refused(&part, &add("run", "broad / 2")),
        format!("\"broad\" at character 1 is no parameter and no unit. {TAKES} The parameters are \"width\", \"tilt\"."),
    );
    assert_eq!(
        refused(&part, &add("run", "width ^ 2")),
        format!(
            "\"^\" at character 7 cannot be read there. {TAKES} The parameters are \"width\", \"tilt\"."
        ),
    );
}

#[test]
fn a_design_without_parameters_says_so_and_many_are_cut_short() {
    let (none, _) = part(&[]);
    assert!(refused(&none, &add("run", "width")).ends_with("There are no parameters yet."));

    let named: Vec<String> = (0..20).map(|i| format!("p{i}")).collect();
    let many: Vec<(&str, &str)> = named.iter().map(|n| (n.as_str(), "1 mm")).collect();
    let (many, _) = part(&many);
    let said = refused(&many, &add("run", "width"));
    assert!(said.ends_with("\"p10\", \"p11\" and 8 more."), "{said}");
}

#[test]
fn an_edited_parameter_says_what_it_would_break() {
    let (part, ids) = part(&[("width", "40 mm"), ("half", "width / 2")]);
    let edit = |expression: &str| Edit::EditParameter {
        parameter: Target::Id(ids[0]),
        expression: expression.into(),
    };
    assert_eq!(
        refused(&part, &edit("half * 2")),
        "\"half\" at character 1 depends on itself. A parameter cannot use its own value, also not through others.",
    );
    assert!(refused(&part, &edit("40 deg")).contains("\"width\" would measure something else"));
    assert!(refused(&part, &edit("2000 m")).contains("\"width\" would be longer than 1000000 mm"));
}

#[test]
fn a_sketch_length_says_what_is_wrong_with_its_expression() {
    let (part, _) = part(&[("width", "40 mm")]);
    let profile = SketchEdit::Create {
        name: "Profile".into(),
        plane: Some(Plane::Xy),
        datum: None,
        offset_mm: 0.0,
    };
    let (writes, sketch, _) =
        sketch_edit::plan(&part, &part.build(), &profile, Uuid::new_v4()).expect("a sketch");
    let mut drawn = part;
    for tx in writes {
        drawn.apply(tx);
    }
    let rectangle = SketchEdit::Rectangle {
        sketch: Target::Id(sketch),
        anchor: Anchor::Center,
        xy_mm: [0.0, 0.0],
        width_mm: Length::Expression("width * width".into()),
        height_mm: Length::Millimeters(10.0),
    };
    let refused = sketch_edit::plan(&drawn, &drawn.build(), &rectangle, Uuid::new_v4());
    let Err(PlanError::Design(why)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(
        why,
        "The result is not a length, which this field takes. Lengths multiply to areas and divide to plain numbers."
    );
}
