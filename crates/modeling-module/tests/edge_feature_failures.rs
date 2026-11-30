use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::add;

const PROBE: u128 = 900;

/// References to the edges of the built model that `pick` takes, in model order.
fn edges_where(pd: &PersistentData, pick: impl Fn(&occara::shape::Edge) -> bool) -> Vec<TopoRef> {
    let built = pd.build();
    built
        .shape
        .edges()
        .filter(|e| pick(e))
        .map(|e| {
            built
                .names
                .reference(&Shape::from_edge(&e), &built.shape)
                .expect("the edge is named")
        })
        .collect()
}

fn fillet(edges: Vec<TopoRef>, radius: f64) -> ModelingOperation {
    ModelingOperation::Fillet(Fillet {
        radius,
        target: FilletTarget::Edges(edges),
    })
}

fn drybox_1() -> PersistentData {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::from_bytes(include_bytes!("data/drybox-1.log"), &reg)
        .expect("the test file loads");
    let view = project.create_view(&reg).expect("the test file replays");
    let data = view
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the test file holds a part");
    data.persistent.clone()
}

#[test]
fn a_fillet_the_kernel_refuses_from_the_picked_edge_starts_from_another_edge_of_its_chain() {
    let pd = drybox_1();
    // The shorter of the two arcs around the lid's lower ledge, which the kernel fails to start from.
    let arc = edges_where(&pd, |e| {
        e.circle_radius().is_some_and(|r| (r - 103.8).abs() < 1e-6)
            && e.length().is_some_and(|l| (l - 163.05).abs() < 0.01)
    })
    .pop()
    .expect("the ledge has the short arc");
    let mut pd = pd;
    add(&mut pd, PROBE, fillet(vec![arc], 0.2));
    let built = pd.build();
    assert_eq!(built.errors, []);
    let rounded = built
        .shape
        .faces()
        .filter(|f| {
            built
                .names
                .name_of(&Shape::from_face(f))
                .is_some_and(|n| n.step == Uuid::from_u128(PROBE))
        })
        .count();
    assert!(rounded > 0);
}
