//! The material of each body in the order a mesh and a shape hold them, for a part, for an
//! assembly placing parts, hidden ones, one body of a part and other assemblies
//! (`docs/specs/materials.md` sections 1 and 3).

use assembly_module::assembly::{AssemblyTransaction, InstanceTarget};
use assembly_module::session::SessionChange;
use assembly_module::AssemblyModule;
use materials::{of_bodies, of_solids, Material, MaterialChange, Resolved};
use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::body::BodyId;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::pattern::{Pattern, PatternSource};
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, Reorder, SetBodyMaterial};
use occara::shape::Shape;
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{instance, min_x, Fixture};

const RED: u128 = 0xed;
const BLUE: u128 = 0xb1e;

/// A part of unit cubes at x 0, 3 and 6, the first red, the last blue, and none on the middle one.
fn colored(f: &mut Fixture) -> DataId {
    for (id, name) in [(RED, "Red"), (BLUE, "Blue")] {
        f.library(|view, library, cb| {
            let material = Material::new(Uuid::from_u128(id), name);
            materials::plan_add(view, library, material, cb).unwrap();
        });
    }
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    f.cube(part, 6.0, 5);
    let model = built(f, part);
    for (x, material) in [(0.0, RED), (6.0, BLUE)] {
        assign(f, part, body_at(&model, x), material);
    }
    part
}

fn built(f: &Fixture, data: DataId) -> Arc<BuiltModel> {
    let cache = ModelCache::new(modules::kinds());
    cache.built(&f.view(), data).unwrap()
}

/// The body of `model` whose leftmost point is at `x`.
fn body_at(model: &BuiltModel, x: f64) -> BodyId {
    let body = model
        .bodies
        .iter()
        .find(|body| (min_x(&body.shape) - x).abs() < 0.2);
    body.expect("a body starts there").id.clone()
}

fn assign(f: &mut Fixture, part: DataId, id: BodyId, material: u128) {
    f.part_change(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id,
            material: Some(Uuid::from_u128(material)),
        }),
    );
}

fn name(resolved: Option<&Arc<Resolved>>) -> Option<&str> {
    Some(&resolved?.material.as_ref()?.name)
}

/// The leftmost point of each body of the mesh of `data` with the name of its material, checked
/// to be the same for the solids of its shape.
fn drawn(f: &Fixture, data: DataId) -> Vec<(i32, Option<String>)> {
    let view = f.view();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let shown = cache.shown_ready(&view, data).unwrap();
    let model = shown.model();
    let mesh = MeshCache::default().mesh(&SharedModel(Arc::clone(model), true));
    let bodies = of_bodies(&*view, data, model);
    assert_eq!(
        bodies.len(),
        scene::Geometry::of(&mesh).body_count() as usize
    );

    #[allow(
        clippy::cast_possible_truncation,
        reason = "the cubes lie at whole numbers"
    )]
    let at = |x: f64| x.round() as i32;
    let mut lowest = vec![f64::INFINITY; bodies.len()];
    for (vertex, body) in mesh.mesh.vertices.iter().zip(&mesh.bodies) {
        let low = &mut lowest[*body as usize];
        *low = low.min(f64::from(vertex.x));
    }
    let mut by_mesh: Vec<_> = lowest
        .iter()
        .zip(&bodies)
        .filter(|(low, _)| low.is_finite())
        .map(|(low, body)| (at(*low), name(body.as_ref()).map(String::from)))
        .collect();
    by_mesh.sort();

    let solids = of_solids(&*view, data, model);
    let mut by_solid: Vec<_> = model
        .shape
        .solids()
        .iter()
        .zip(&solids)
        .map(|(solid, body)| (at(min_x(solid)), name(body.as_ref()).map(String::from)))
        .collect();
    by_solid.sort();
    assert_eq!(by_mesh, by_solid);
    by_mesh
}

fn cubes(at: i32) -> Vec<(i32, Option<String>)> {
    vec![
        (at, Some("Red".into())),
        (at + 3, None),
        (at + 6, Some("Blue".into())),
    ]
}

#[test]
fn each_body_of_a_part_has_its_own_material() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    assert_eq!(drawn(&f, part), cubes(0));
}

#[test]
fn an_assembly_shows_the_materials_of_the_parts_it_places() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 100.0);
    f.place(assembly, 2, part, 200.0);
    f.place(assembly, 3, part, 300.0);
    assert_eq!(
        drawn(&f, assembly),
        [cubes(100), cubes(200), cubes(300)].concat()
    );
    f.session::<AssemblyModule>(assembly, SessionChange::ToggleHidden(Uuid::from_u128(2)));
    assert_eq!(drawn(&f, assembly), [cubes(100), cubes(300)].concat());
}

#[test]
fn an_assembly_placed_in_another_keeps_the_materials_of_its_parts() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    let plain = f.part(0.0).1;
    let inner = f.assembly();
    f.place(inner, 1, plain, 20.0);
    f.place(inner, 2, part, 0.0);
    let outer = f.assembly();
    f.place(outer, 1, inner, 100.0);
    f.place(outer, 2, plain, 50.0);
    f.place(outer, 3, inner, 200.0);
    let inner = |at: i32| [cubes(at), vec![(at + 20, None)]].concat();
    assert_eq!(
        drawn(&f, outer),
        [vec![(50, None)], inner(100), inner(200)].concat()
    );
}

/// A cut puts both pieces of the oldest body first, while the new piece is the newest body.
#[test]
fn a_part_whose_solids_are_not_in_the_order_of_its_bodies_keeps_its_materials_at_every_depth() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    f.slot(part, [0.2, 0.6], 9);
    let numbers = built(&f, part).solid_bodies();
    assert!(
        !numbers.is_sorted(),
        "the test needs a part in another order: {numbers:?}"
    );
    // Both pieces of the red cube stay red, the second starts at 0.6.
    let split = |at: i32| {
        let mut bodies = cubes(at);
        bodies.insert(1, (at + 1, Some("Red".into())));
        bodies
    };
    let inner = f.assembly();
    f.place(inner, 1, part, 0.0);
    f.place(inner, 2, part, 20.0);
    let middle = f.assembly();
    f.place(middle, 1, inner, 0.0);
    f.place(middle, 2, part, 40.0);
    let outer = f.assembly();
    f.place(outer, 1, middle, 100.0);
    f.place(outer, 2, inner, 200.0);
    assert_eq!(drawn(&f, part), split(0));
    assert_eq!(drawn(&f, inner), [split(0), split(20)].concat());
    assert_eq!(
        drawn(&f, outer),
        [split(100), split(120), split(140), split(200), split(220)].concat()
    );
}

#[test]
fn one_body_of_a_part_shows_its_own_material() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    let blue = body_at(&built(&f, part), 6.0);
    let assembly = f.assembly();
    let mut one = instance(1, part, 100.0);
    one.target = InstanceTarget::Body(blue);
    f.change(assembly, AssemblyTransaction::AddInstance(one));
    f.place(assembly, 2, part, 200.0);
    let mut shown = vec![(106, Some("Blue".to_string()))];
    shown.extend(cubes(200));
    assert_eq!(drawn(&f, assembly), shown);
}

/// The copy of a copy takes the material of the copy it came from, whose entry a step moved up
/// left under the id it had before.
#[test]
fn one_placed_body_inherits_from_a_body_whose_id_changed() {
    const CHAMFER: u128 = 1;
    const MIRROR: u128 = 10;
    let mirror = |body: BodyId, plane| {
        ModelingOperation::Pattern(Pattern::Mirror {
            source: PatternSource::Bodies {
                bodies: vec![body],
                new_body: true,
            },
            plane: SketchPlane::World(plane),
        })
    };
    let mut f = Fixture::new();
    colored(&mut f);
    let part = f.document::<modeling_module::ModelingModule>().1;
    f.cube(part, 3.0, 5);
    let source = body_at(&built(&f, part), 3.0);
    f.step(part, MIRROR, mirror(source, Plane::YZ));
    let copy = body_at(&built(&f, part), -4.0);
    f.step(part, MIRROR + 1, mirror(copy.clone(), Plane::XZ));
    let model = built(&f, part);
    let edge = model
        .shape
        .edges()
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            let (min, max) = edge.bounding_box().expect("an edge has bounds");
            min[0] > 2.5 && max[2] - min[2] > 0.9
        })
        .expect("the first cube has a vertical edge");
    let edge = model.names.reference(&edge, &model.shape).expect("named");
    f.step(
        part,
        CHAMFER,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.1,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        }),
    );
    assign(&mut f, part, copy.clone(), BLUE);
    f.part_change(
        part,
        ModelingTransaction::Reorder(Reorder {
            id: Uuid::from_u128(CHAMFER),
            before: Some(Uuid::from_u128(MIRROR)),
            folder: None,
        }),
    );
    let model = built(&f, part);
    assert!(model.bodies.iter().all(|body| body.id != copy));
    let second = model
        .bodies
        .iter()
        .find(|body| body.id.step == Uuid::from_u128(MIRROR + 1))
        .expect("the copy of the copy");
    let assembly = f.assembly();
    let mut one = instance(1, part, 100.0);
    one.target = InstanceTarget::Body(second.id.clone());
    f.change(assembly, AssemblyTransaction::AddInstance(one));
    assert_eq!(drawn(&f, assembly), [(96, Some("Blue".to_string()))]);
}

#[test]
fn a_new_color_or_assignment_recolors_the_parts_it_shows_in() {
    let mut f = Fixture::new();
    let part = colored(&mut f);
    let plain = f.part(0.0).1;
    let before = f.view();
    f.library(|view, library, cb| {
        let red = Uuid::from_u128(RED);
        materials::plan_edit(
            view,
            library,
            red,
            MaterialChange::SetDensity(Some(1000.0)),
            cb,
        )
        .unwrap();
    });
    let heavier = f.view();
    assert_eq!(materials::recolored(&before, &heavier), []);
    f.library(|view, library, cb| {
        let red = Uuid::from_u128(RED);
        let color = MaterialChange::SetBaseColor([1.0, 0.0, 0.0]);
        materials::plan_edit(view, library, red, color, cb).unwrap();
    });
    let redder = f.view();
    assert_eq!(materials::recolored(&heavier, &redder), [part]);
    let id = body_at(&built(&f, plain), 0.0);
    assign(&mut f, plain, id, RED);
    assert_eq!(materials::recolored(&redder, &f.view()), [plain]);
}
