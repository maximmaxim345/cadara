//! The parameters of an assembly stay quick however its entries read each other
//! (`docs/specs/saved-format.md` section 11).

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::number::{Number, Numbered};
use modeling_module::expression::{Expression, Parameter, Units, MAX_REPLACED_TEXT};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id};

fn set_x(assembly: &mut Assembly, text: String) {
    assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(1),
        change: InstanceChange::SetExpression(
            Number::Position(0),
            Some(Expression::new(text, Units::default())),
        ),
    });
}

#[test]
fn a_placement_reads_parameters_that_double_each_other_at_once() {
    let mut assembly = assembly_of(data_id(), &[(1, 0.0, true)]);
    let levels = 60;
    for level in 0..levels {
        let next = format!("a{}", level + 1);
        let doubled = Parameter::new(format!("a{level}"), format!("{next} + {next}"));
        assembly.apply(AssemblyTransaction::SetParameter(doubled));
    }
    let last = Parameter::new(format!("a{levels}"), "1 mm");
    assembly.apply(AssemblyTransaction::SetParameter(last));
    set_x(&mut assembly, "a0".into());
    let x = assembly.instances()[0].value(Number::Position(0));
    assert_eq!(x, Some(2.0_f64.powi(levels)));
}

#[test]
fn a_rename_or_delete_that_makes_the_text_too_long_leaves_the_assembly_as_it_was() {
    let uses = 20_000;
    let mut before = assembly_of(data_id(), &[(1, 0.0, true)]);
    before.apply(AssemblyTransaction::SetParameter(Parameter::new("a", "1")));
    set_x(&mut before, vec!["a"; uses].join("+"));
    let long = "x".repeat(MAX_REPLACED_TEXT / uses + 1);
    let changes = [
        AssemblyTransaction::RenameParameter {
            from: "a".into(),
            to: long.clone(),
        },
        AssemblyTransaction::DeleteParameter {
            name: "a".into(),
            value: Some(long),
        },
    ];
    for change in changes {
        let mut assembly = before.clone();
        assembly.apply(change);
        assert_eq!(assembly, before);
    }
}
