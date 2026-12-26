//! The content of a data names what its model is built from, the same after a reload.

use assembly_module::assembly::{AssemblyTransaction, InlinePart};
use assembly_module::AssemblyModule;
use materials::MaterialChange;
use model_cache::{Content, Contents, ModelCache};
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::{ModelingTransaction, SetBodyMaterial};
use project::{ChangeBuilder, DataId, Project};
use uuid::Uuid;

mod common;
use common::Fixture;

fn content(f: &Fixture, data: DataId) -> Content {
    Contents::new(&f.view())
        .of(data)
        .expect("a document holds it")
}

/// A cube part placed in an assembly, which is placed in another.
fn nested(f: &mut Fixture) -> [DataId; 3] {
    let (_, part) = f.part(0.0);
    let (inner, outer) = (f.assembly(), f.assembly());
    f.place(inner, 1, part, 0.0);
    f.place(outer, 2, inner, 0.0);
    [part, inner, outer]
}

#[test]
fn a_reloaded_project_has_the_same_contents() {
    let mut f = Fixture::new();
    let placed = nested(&mut f);
    let saved = f.project().to_bytes(f.registry()).unwrap();
    let loaded = Project::from_bytes(&saved, f.registry()).unwrap();
    let view = loaded.create_view(f.registry()).unwrap();
    let mut contents = Contents::new(&view);
    for data in placed {
        assert_eq!(contents.of(data), Some(content(&f, data)));
    }
}

#[test]
fn a_changed_part_changes_the_content_of_every_assembly_above_it_only() {
    let mut f = Fixture::new();
    let [part, inner, outer] = nested(&mut f);
    let (_, other) = f.part(5.0);
    let before = [part, inner, outer].map(|data| content(&f, data));
    let beside = content(&f, other);
    f.cube(part, 30.0, 7);
    let after = [part, inner, outer].map(|data| content(&f, data));
    for (before, after) in before.iter().zip(&after) {
        assert_ne!(before, after);
    }
    assert_eq!(content(&f, other), beside);
}

#[test]
fn an_inline_part_follows_the_parameters_of_its_assembly_but_not_its_placements() {
    let mut f = Fixture::new();
    let (document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(document);
    let name = "Leg".into();
    f.change(
        table,
        AssemblyTransaction::AddInlinePart(InlinePart { data: leg, name }),
    );
    let before = content(&f, leg);
    f.place(table, 1, leg, 0.0);
    assert_eq!(content(&f, leg), before);
    let gap = |f: &mut Fixture, value| {
        let gap = Parameter::new("gap", value);
        f.change(table, AssemblyTransaction::SetParameter(gap));
    };
    gap(&mut f, "10 mm");
    assert_eq!(content(&f, leg), before, "the part doesn't read it");
    let own = Parameter::new("own", "gap * 2");
    f.part_change(leg, ModelingTransaction::SetParameter(own));
    let reading = content(&f, leg);
    gap(&mut f, "12 mm");
    assert_ne!(content(&f, leg), reading);
}

#[test]
fn a_color_of_a_material_changes_the_content_but_its_density_does_not() {
    let mut f = Fixture::new();
    let [part, _, outer] = nested(&mut f);
    let cache = ModelCache::new(modules::kinds());
    let model = cache.built(&f.view(), part).expect("the cube builds");
    let body = model.bodies[0].id.clone();
    let pla = materials::built_in_named("PLA").unwrap().id;
    f.library(|view, library, cb| {
        materials::plan_use(view, library, pla, cb).unwrap();
    });
    f.part_change(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: body,
            material: Some(pla),
        }),
    );
    let mut edit = |change| {
        f.library(|view, library, cb| {
            materials::plan_edit(view, library, pla, change, cb).unwrap();
        });
        [part, outer].map(|data| content(&f, data))
    };
    let dense = edit(MaterialChange::SetDensity(Some(1250.0)));
    assert_eq!(edit(MaterialChange::SetDensity(Some(1300.0))), dense);
    let blue = edit(MaterialChange::SetBaseColor([0.1, 0.2, 0.7]));
    assert_ne!(blue[0], dense[0]);
    assert_ne!(blue[1], dense[1]);
}

#[test]
fn what_a_session_shows_changes_no_content() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.0);
    let before = content(&f, part);
    f.open_depth_draft(part, Uuid::from_u128(2), 50.0);
    assert_eq!(content(&f, part), before);
}

#[test]
fn a_deleted_part_changes_the_content_of_its_assembly_and_has_none() {
    let mut f = Fixture::new();
    let (document, part) = f.part(0.0);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let before = content(&f, assembly);
    let saved = f.project().to_bytes(f.registry()).unwrap();
    let mut project = Project::from_bytes(&saved, f.registry()).unwrap();
    let view = project.create_view(f.registry()).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(document)
        .expect("the part is there")
        .delete(&mut cb);
    project.apply_changes(cb, f.registry()).unwrap();
    let view = project.create_view(f.registry()).unwrap();
    let mut contents = Contents::new(&view);
    assert_eq!(contents.of(part), None);
    assert_ne!(contents.of(assembly), Some(before));
}
