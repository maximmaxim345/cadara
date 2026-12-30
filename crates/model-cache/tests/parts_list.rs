//! Quantities come from the placements the build actually made.

mod common;

use assembly_module::assembly::{
    AssemblyTransaction, ImportedFile, InlinePart, InstanceChange, InstanceTarget,
};
use assembly_module::pattern::{CopyKey, InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::SessionChange;
use assembly_module::AssemblyModule;
use common::{instance, Fixture};
use model_cache::{ModelCache, PartQuantity, PartsListError};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

fn cache() -> Arc<ModelCache> {
    Arc::new(ModelCache::new(modules::kinds()))
}

fn plain(source: DataId, quantity: usize) -> PartQuantity {
    PartQuantity {
        source,
        overrides: ParameterOverrides::new(),
        quantity,
    }
}

fn copies(id: u128, of: u128, count: u32) -> InstancePattern {
    InstancePattern {
        id: Uuid::from_u128(id),
        name: format!("Copies {id}"),
        parts: vec![Uuid::from_u128(of)],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count,
            spacing: 5.0,
        },
        skipped: vec![],
        expressions: Default::default(),
    }
}

#[test]
fn counts_parts_through_repeated_assemblies_and_patterns_even_when_hidden() {
    let mut f = Fixture::new();
    let plate = f.part(0.0).1;
    f.cube(plate, 3.0, 3); // Two solids, one Part.
    let pin = f.part(0.0).1;
    let unit = f.assembly();
    f.place(unit, 1, plate, 0.0);
    f.place(unit, 2, pin, 1.0);
    let mut pattern = copies(3, 2, 4);
    pattern.skipped.push(CopyKey::Index(2));
    f.change(unit, AssemblyTransaction::AddPattern(pattern));
    let pair = f.assembly();
    f.place(pair, 1, unit, 0.0);
    f.place(pair, 2, unit, 30.0);
    f.change(
        pair,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(1),
            change: InstanceChange::SetFlexible(true),
        },
    );
    f.change(pair, AssemblyTransaction::AddPattern(copies(3, 1, 2)));
    f.place(pair, 4, pin, 70.0);
    f.session::<AssemblyModule>(pair, SessionChange::ToggleHidden(Uuid::from_u128(2)));
    f.session::<AssemblyModule>(
        pair,
        SessionChange::ToggleHiddenInside(vec![Uuid::from_u128(1), Uuid::from_u128(2)]),
    );
    let cache = cache();
    let first = f.view();
    assert_eq!(
        cache.parts_list(&first, pair).unwrap(),
        [plain(plate, 3), plain(pin, 10)]
    );
    f.change(unit, AssemblyTransaction::RemovePattern(Uuid::from_u128(3)));
    assert_eq!(
        cache.parts_list(&f.view(), pair).unwrap(),
        [plain(plate, 3), plain(pin, 4)]
    );
    assert_eq!(
        cache.parts_list(&first, pair).unwrap(),
        [plain(plate, 3), plain(pin, 10)]
    );
}

#[test]
fn rejects_oversized_overrides_before_counting_repeated_patterns() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let unit = f.assembly();
    let mut placed = instance(1, part, 0.0);
    for i in 0..20 {
        let parameter = Parameter::new(format!("width{i}"), "1 mm");
        placed.overrides.insert(
            parameter.id,
            Expression::new(format!("2 mm{}", " ".repeat(60_000)), Units::default()),
        );
        f.modeling(part, ModelingTransaction::SetParameter(parameter));
    }
    f.change(unit, AssemblyTransaction::AddInstance(placed));
    f.change(unit, AssemblyTransaction::AddPattern(copies(2, 1, 3)));
    let whole = f.assembly();
    f.place(whole, 1, unit, 0.0);
    f.change(whole, AssemblyTransaction::AddPattern(copies(2, 1, 3)));
    assert_eq!(
        cache().parts_list(&f.view(), whole),
        Err(PartsListError::ParameterLimit)
    );
}

#[test]
fn repeated_patterns_reuse_the_original_variant_within_its_own_assembly() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let width = Parameter::new("width", "1 mm");
    let id = width.id;
    f.modeling(part, ModelingTransaction::SetParameter(width));
    let whole = f.assembly();
    let mut expected = Vec::new();
    for number in [1, 2] {
        let unit = f.assembly();
        let mut placed = instance(1, part, 0.0);
        placed.overrides.insert(
            id,
            Expression::new(
                format!("{} mm{}", number + 1, " ".repeat(6000)),
                Units::default(),
            ),
        );
        expected.push(PartQuantity {
            source: part,
            overrides: placed.overrides.clone(),
            quantity: 200,
        });
        f.change(unit, AssemblyTransaction::AddInstance(placed));
        f.change(unit, AssemblyTransaction::AddPattern(copies(2, 1, 20)));
        f.place(whole, number, unit, 0.0);
        f.change(
            whole,
            AssemblyTransaction::AddPattern(copies(10 + number, number, 10)),
        );
    }
    assert_eq!(cache().parts_list(&f.view(), whole).unwrap(), expected);
}

#[test]
fn an_unreadable_override_is_incomplete_even_when_no_step_uses_it() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let gauge = Parameter::new("gauge", "1 mm");
    let mut placed = instance(1, part, 0.0);
    placed
        .overrides
        .insert(gauge.id, Expression::new("missing", Units::default()));
    f.modeling(part, ModelingTransaction::SetParameter(gauge));
    let assembly = f.assembly();
    f.change(assembly, AssemblyTransaction::AddInstance(placed));
    assert!(matches!(
        cache().parts_list(&f.view(), assembly),
        Err(PartsListError::Incomplete(_))
    ));
}

#[test]
fn separates_effective_overrides_and_follows_the_original_of_a_copy() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let height = Parameter::new("height", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(height.clone()));
    f.modeling(
        part,
        ModelingTransaction::SetExpression {
            step_id: Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("height", Units::default())),
            settled: None,
        },
    );
    let overrides =
        |value| ParameterOverrides::from([(height.id, Expression::new(value, Units::default()))]);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    for (id, value) in [(2, "3 mm"), (3, "1 mm"), (4, "4 mm"), (5, "3 mm")] {
        let mut placed = instance(id, part, 0.0);
        placed.overrides = overrides(value);
        f.change(assembly, AssemblyTransaction::AddInstance(placed));
    }
    f.change(assembly, AssemblyTransaction::AddPattern(copies(6, 2, 3)));
    f.change(assembly, AssemblyTransaction::AddPattern(copies(7, 6, 2)));
    let cache = cache();
    assert_eq!(
        cache.parts_list(&f.view(), assembly).unwrap(),
        [
            plain(part, 2),
            PartQuantity {
                overrides: overrides("3 mm"),
                ..plain(part, 7)
            },
            PartQuantity {
                overrides: overrides("4 mm"),
                ..plain(part, 1)
            },
        ]
    );
    f.change(
        assembly,
        AssemblyTransaction::EditInstance {
            id: Uuid::from_u128(2),
            change: InstanceChange::SetOverrides(overrides("unknown")),
        },
    );
    assert!(matches!(
        cache.parts_list(&f.view(), assembly),
        Err(PartsListError::Incomplete(_))
    ));
}

#[test]
fn empty_and_unplaced_inline_parts_are_distinct_from_failed_placements() {
    let mut f = Fixture::new();
    let (doc, assembly) = f.document::<AssemblyModule>();
    let cache = cache();
    assert!(cache.parts_list(&f.view(), assembly).unwrap().is_empty());
    let part = f.inline_part(doc);
    f.change(
        assembly,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: part,
            name: "Foot".into(),
        }),
    );
    assert!(cache.parts_list(&f.view(), assembly).unwrap().is_empty());
    f.place(assembly, 1, part, 0.0);
    assert_eq!(
        cache.parts_list(&f.view(), assembly).unwrap(),
        [plain(part, 1)]
    );
    let outer = f.assembly();
    f.place(outer, 1, assembly, 0.0);
    let (doc, empty) = f.document::<ModelingModule>();
    f.place(assembly, 2, empty, 3.0);
    assert!(matches!(
        cache.parts_list(&f.view(), outer),
        Err(PartsListError::Incomplete(_))
    ));
    f.cube(empty, 0.0, 1);
    assert_eq!(
        cache.parts_list(&f.view(), outer).unwrap(),
        [plain(part, 1), plain(empty, 1)]
    );
    f.delete(doc);
    assert!(matches!(
        cache.parts_list(&f.view(), outer),
        Err(PartsListError::Incomplete(_))
    ));
}

#[test]
fn a_failed_nested_pattern_with_a_valid_original_withholds_all_counts() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let inner = f.assembly();
    f.place(inner, 1, part, 0.0);
    let mut pattern = copies(2, 1, 2);
    pattern.kind = InstancePatternKind::Holes { joint: None };
    f.change(inner, AssemblyTransaction::AddPattern(pattern));
    let outer = f.assembly();
    f.place(outer, 1, part, 0.0);
    f.place(outer, 2, inner, 3.0);
    assert_eq!(
        cache().parts_list(&f.view(), outer),
        Err(PartsListError::Incomplete("doc2".into()))
    );
}

#[test]
fn a_body_placement_never_counts_as_a_whole_part() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    let cache = cache();
    let body = cache.built(&f.view(), part).unwrap().bodies[0].id.clone();
    let mut placed = instance(1, part, 0.0);
    placed.target = InstanceTarget::Body(body);
    f.change(assembly, AssemblyTransaction::AddInstance(placed));
    assert!(matches!(
        cache.parts_list(&f.view(), assembly),
        Err(PartsListError::Body(_))
    ));
}

#[test]
fn missing_external_files_and_partial_patterns_never_return_the_parts_that_did_build() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let cache = cache();
    let mut pattern = copies(2, 1, 2);
    pattern.parts.push(Uuid::from_u128(99));
    f.change(assembly, AssemblyTransaction::AddPattern(pattern));
    assert!(matches!(
        cache.parts_list(&f.view(), assembly),
        Err(PartsListError::Incomplete(_))
    ));
    f.change(
        assembly,
        AssemblyTransaction::RemovePattern(Uuid::from_u128(2)),
    );
    let file = ImportedFile {
        id: Uuid::from_u128(3),
        attachment: f.attach(Arc::new(project::Attachment::new(vec![]))),
        file_name: "kit.step".into(),
        part: None,
        missing_files: vec!["foot.step".into()],
    };
    f.change(assembly, AssemblyTransaction::AddFile(file));
    assert!(matches!(
        cache.parts_list(&f.view(), assembly),
        Err(PartsListError::MissingFiles(_))
    ));
}

#[test]
fn the_walk_limit_counts_repeated_assemblies_as_well_as_their_parts() {
    let mut f = Fixture::new();
    let mut source = f.part(0.0).1;
    // Four small patterns place 10,000 parts plus 1,110 assembly placements.
    for _ in 0..4 {
        let assembly = f.assembly();
        f.place(assembly, 1, source, 0.0);
        f.change(assembly, AssemblyTransaction::AddPattern(copies(2, 1, 10)));
        source = assembly;
    }
    assert_eq!(
        cache().parts_list(&f.view(), source),
        Err(PartsListError::Limit)
    );
}
