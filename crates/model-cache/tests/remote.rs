use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, Snap};
use assembly_module::AssemblyModule;
use model_cache::{Copies, Halt, ModelCache, Remote, Replica, Soon};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::loft::{Loft, LoftChange};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::snap::SnapGeometry;
use modeling_module::step_error::WalkError;
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use modeling_module::VIEW_DEFLECTION;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

mod common;
use common::{walked, Fixture};

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
    restarts: AtomicUsize,
    first_away: bool,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.sent.lock().unwrap().push((id, request));
    }

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

    fn restart(&self) {
        self.sent.lock().unwrap().clear();
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }

    fn first_away(&self) -> bool {
        self.first_away
    }
}

fn remote() -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire::default());
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    (wire, cache)
}

/// The id of the one request waiting.
fn waiting(wire: &Wire) -> u64 {
    let sent = wire.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    sent[0].0
}

/// Serves every request sent so far and lands the replies, the count served.
fn serve(f: &Fixture, wire: &Wire, replica: &mut Replica, cache: &ModelCache) -> usize {
    let sent = std::mem::take(&mut *wire.sent.lock().unwrap());
    for (id, request) in &sent {
        let reply = replica.serve(request, f.registry()).unwrap();
        assert!(cache.land(*id, Some(&reply)));
    }
    sent.len()
}

fn bodies(cache: &Arc<ModelCache>, f: &Fixture, data: project::DataId) -> usize {
    cache
        .shown_ready(&f.view(), data)
        .unwrap()
        .model()
        .bodies
        .len()
}

#[test]
fn a_build_a_replica_landed_holds_until_the_part_changes() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    assert_eq!(bodies(&cache, &f, part), 1);
    assert!(wire.sent.lock().unwrap().is_empty());

    for (step, x, before) in [(3, 3.0, 1), (5, 6.0, 2)] {
        f.cube(part, x, step);
        assert_eq!(bodies(&cache, &f, part), before);
        assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    }

    assert_eq!(bodies(&cache, &f, part), 3);
    assert!(!cache.building(part));
    f.cube(part, 9.0, 7);
    assert_eq!(bodies(&cache, &f, part), 3);
    assert!(cache.building(part));
}

#[test]
fn a_replica_builds_a_draft_of_somebody_else() {
    let (mut f, part, step) = common::part_and_step();
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    assert_eq!(bodies(&cache, &f, part), 1);
    let id = uuid::Uuid::from_u128(77);
    f.show_others(part, id, step);
    let others = |f: &Fixture| {
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        cache.others_tracked(&tracked, part, id)
    };
    assert!(others(&f).is_none());
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(others(&f).unwrap().bodies.len(), 2);
    assert_eq!(bodies(&cache, &f, part), 1);
}

#[test]
fn a_body_rename_and_material_after_a_landed_build_send_nothing_to_the_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    let landed = cache.shown_ready(&f.view(), part).unwrap();

    let id = landed.model().bodies[0].id.clone();
    f.part_change(
        part,
        ModelingTransaction::RenameBody(modeling_module::persistent_data::RenameBody {
            id,
            new_name: "Bracket".into(),
        }),
    );
    let id = landed.model().bodies[0].id.clone();
    f.part_change(
        part,
        ModelingTransaction::SetBodyMaterial(modeling_module::persistent_data::SetBodyMaterial {
            id,
            material: Some(uuid::Uuid::from_u128(0x91a)),
        }),
    );
    let renamed = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(landed.model(), renamed.model()));
    assert!(!cache.building(part));
    assert!(wire.sent.lock().unwrap().is_empty());

    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
}

/// The name of each face and edge of `model` with the fingerprints it holds, in shape order.
fn names(model: &BuiltModel) -> Vec<String> {
    let subshapes = model.shape.faces().map(|f| Shape::from_face(&f));
    let subshapes = subshapes.chain(model.shape.edges().map(|e| Shape::from_edge(&e)));
    subshapes
        .map(|sub| {
            let name = model.names.name_of(&sub).unwrap();
            let held: Vec<_> = model
                .names
                .resolve(name)
                .iter()
                .map(|l| l.fingerprint)
                .collect();
            format!("{name:?} {held:?}")
        })
        .collect()
}

#[test]
fn a_model_a_replica_built_names_like_one_built_here() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 14.829_037_328_432_975, 3);
    let view = f.view();
    let _ = cache.shown_ready(&view, part).unwrap();

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let landed = cache.shown_ready(&view, part).unwrap();
    let here = ModelCache::new(modules::kinds())
        .shown(&view, part)
        .unwrap();
    assert_eq!(names(landed.model()), names(here.model()));
}

#[test]
fn an_undo_while_the_replica_builds_keeps_the_model_from_before_the_edit() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let before = f.view();
    let _ = cache.shown_ready(&before, part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let undone = Arc::new((*before).clone());
    let _ = cache.shown_ready(&undone, part).unwrap();

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let shown = cache.shown_ready(&undone, part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert!(wire.sent.lock().unwrap().is_empty());
}

#[test]
fn a_part_never_shown_builds_in_the_replica_when_asked_for_soon() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let view = f.view();

    assert!(matches!(cache.built_soon(&view, part), Soon::Building));
    assert!(matches!(cache.built_soon(&view, part), Soon::Building));
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );

    let Soon::Built(Ok(model)) = cache.built_soon(&view, part) else {
        panic!("the replica's model holds");
    };
    assert_eq!(model.bodies.len(), 1);
}

#[test]
fn an_abandoned_replica_leaves_the_builds_to_the_page() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();

    cache.abandon_remote();

    assert!(!cache.building(part));
    assert_eq!(bodies(&cache, &f, part), 2);
    assert_eq!(wire.sent.lock().unwrap().len(), 1);
}

#[test]
fn an_assembly_a_replica_built_holds_until_its_part_changes() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();

    f.place(assembly, 2, part, 5.0);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    serve(&f, &wire, &mut replica, &cache);
    let placed = cache.shown_ready(&f.view(), assembly).unwrap();
    assert_eq!(placed.model().occurrences.len(), 2);
    assert!(!cache.building(assembly));

    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    assert!(cache.building(assembly));
}

/// A page keeping at most `bytes` of older meshes, whose builds all run in the replica.
fn page(bytes: usize) -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = ModelCache::remote(modules::kinds(), wire.clone()).keeping(bytes);
    (wire, Arc::new(cache))
}

/// The model of `data` on `view` once `replica` built it for the page.
fn landed(
    f: &Fixture,
    view: &Arc<project::ProjectView>,
    data: project::DataId,
    replica: &mut Replica,
    (wire, cache): &(Arc<Wire>, Arc<ModelCache>),
) -> Arc<BuiltModel> {
    let _ = cache.shown_ready(view, data).unwrap();
    serve(f, wire, replica, cache);
    Arc::clone(cache.shown_ready(view, data).unwrap().model())
}

#[test]
fn the_page_keeps_the_meshes_of_older_assemblies_up_to_a_size_and_the_replica_none() {
    let sent = |model: &BuiltModel| model.derived.bytes().map(|bytes| bytes.len());
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let undone = Arc::new((*f.view()).clone());
    f.place(assembly, 2, part, 5.0);
    let edited = f.view();

    for (bytes, kept) in [(0, false), (1 << 20, true)] {
        let first = page(bytes);
        let mut replica = Replica::new(modules::kinds());
        let one = landed(&f, &undone, assembly, &mut replica, &first);
        let size = sent(&one).unwrap();
        let two = landed(&f, &edited, assembly, &mut replica, &first);
        assert_eq!(sent(&one), kept.then_some(size));
        assert_eq!(replica.placed_meshes(), 0);
        assert!(sent(&two).unwrap() > size);

        let back = landed(&f, &undone, assembly, &mut replica, &first);
        assert!(Arc::ptr_eq(&back, &one));
        let again = landed(&f, &undone, assembly, &mut replica, &page(bytes));
        assert!(sent(&again).unwrap().abs_diff(size) < 100);
    }
}

#[test]
fn an_older_assembly_whose_sent_mesh_is_gone_draws_as_it_was_sent() {
    let mut f = Fixture::new();
    let (part, inner) = (f.part(0.0).1, f.part(4.0).1);
    let nested = f.assembly();
    f.place(nested, 1, inner, 2.0);
    f.place(nested, 2, part, 7.0);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    f.place(assembly, 2, part, 20.0);
    f.place(assembly, 3, nested, 40.0);
    let before = f.view();
    f.place(assembly, 4, part, 60.0);

    let page = page(0);
    let mut replica = Replica::new(modules::kinds());
    let model = landed(&f, &before, assembly, &mut replica, &page);
    let mesh = || MeshCache::default().mesh(&SharedModel(Arc::clone(&model), true));
    let sent = mesh();
    assert!(sent
        .pieces
        .iter()
        .flat_map(|piece| &piece.parts)
        .all(|part| part.mesh.is_none()));
    let _ = landed(&f, &f.view(), assembly, &mut replica, &page);
    assert!(model.derived.is_empty());
    let placed = mesh();

    assert_eq!(placed.pieces.len(), 3);
    assert!(placed
        .pieces
        .iter()
        .flat_map(|piece| &piece.parts)
        .all(|part| part.mesh.is_some()));
    assert_eq!(placed.mesh.vertices, sent.mesh.vertices);
    assert_eq!(placed.mesh.indices, sent.mesh.indices);
    assert_eq!(placed.normals, sent.normals);
    assert_eq!(placed.bodies, sent.bodies);
    assert_eq!(placed.faces, sent.faces);
    assert_eq!(placed.edges, sent.edges);
    assert_eq!(placed.unnamed_edges, sent.unnamed_edges);
}

#[test]
fn a_landed_assembly_places_the_parts_the_page_keeps() {
    let mut f = Fixture::new();
    let (part, failing) = (f.part(0.0).1, f.part(4.0).1);
    f.step(
        failing,
        9,
        ModelingOperation::Extrude(Extrude {
            sketch_id: uuid::Uuid::from_u128(8),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: None,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        }),
    );
    let nested = f.assembly();
    f.place(nested, 1, failing, 0.0);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    f.place(assembly, 2, nested, 20.0);
    let page = page(1 << 20);
    let mut replica = Replica::new(modules::kinds());
    let first = landed(&f, &f.view(), assembly, &mut replica, &page);
    f.place(assembly, 3, part, 40.0);
    let second = landed(&f, &f.view(), assembly, &mut replica, &page);

    let source = |model: &BuiltModel, at: usize| Arc::clone(&model.occurrences[at].source);
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(!source(&first, 1).occurrences[0].source.errors.is_empty());
    for (at, before) in [(0, 0), (1, 1), (2, 0)] {
        assert!(
            Arc::ptr_eq(&source(&second, at), &source(&first, before)),
            "{at}"
        );
    }

    f.cube(part, 3.0, 3);
    let changed = landed(&f, &f.view(), assembly, &mut replica, &page);
    assert!(!Arc::ptr_eq(&source(&changed, 0), &source(&first, 0)));
    assert!(Arc::ptr_eq(&source(&changed, 1), &source(&first, 1)));
}

#[test]
fn a_part_the_replica_built_without_a_crashing_step_is_not_the_one_the_page_keeps() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let (nested, assembly) = (f.assembly(), f.assembly());
    f.place(nested, 1, part, 0.0);
    f.place(assembly, 1, part, 0.0);
    f.place(assembly, 2, nested, 20.0);
    let (wire, cache) = remote();
    let own = Arc::clone(cache.shown_ready(&f.view(), part).unwrap().model());
    let own_nested = Arc::clone(cache.shown_ready(&f.view(), nested).unwrap().model());
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    f.place(assembly, 3, part, 5.0);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    let crashing = walked(&f, part, 4);
    for _ in 0..2 {
        let id = waiting(&wire);
        wire.sent.lock().unwrap().clear();
        cache.walking(id, Some(crashing));
        assert!(cache.land(id, None));
    }
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let placed = cache.shown_ready(&f.view(), assembly).unwrap();
    let source = |at: usize| &placed.model().occurrences[at].source;
    assert!(own.errors.is_empty() && !source(2).errors.is_empty());
    assert!(!Arc::ptr_eq(source(2), &own));
    assert!(!source(1).occurrences[0].source.errors.is_empty());
    assert!(!Arc::ptr_eq(source(1), &own_nested));
}

#[test]
fn a_failed_build_keeps_the_last_model_until_the_next_change_builds_on_a_new_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let (id, _) = wire.sent.lock().unwrap().pop().unwrap();

    assert!(cache.land(id, None));

    assert!(cache.take_failure(&f.view(), part));
    assert_eq!(bodies(&cache, &f, part), 1);
    assert!(wire.sent.lock().unwrap().is_empty());
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    assert_eq!(bodies(&cache, &f, part), 3);
}

#[test]
fn a_reply_that_cannot_be_read_fails_the_build_on_a_new_replica() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let id = waiting(&wire);

    assert!(cache.land(id, Some(b"not a reply")));

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert!(cache.take_failure(&f.view(), part));
}

#[test]
fn a_stopped_build_builds_again_on_a_new_replica_without_the_step_it_walked() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let hanging = walked(&f, part, 4);
    cache.walking(waiting(&wire), Some(hanging));
    assert_eq!(cache.progress(&f.view(), part).unwrap().step, Some(hanging));

    cache.stop(part);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert_eq!(shown.model().errors.len(), 1);
    assert_eq!(
        shown.model().errors[0].error,
        WalkError::Halted(Halt::Stopped)
    );
}

#[test]
fn a_stop_of_an_earlier_state_leaves_no_step_out_of_the_project() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let last = f.project().history(f.registry()).unwrap();
    let key = last.entries().last().unwrap().key;
    let copy = f
        .project()
        .read_only_at(f.registry(), Some(key), project::UserStateAt::Present)
        .unwrap();
    let earlier = Arc::new(copy.create_view(f.registry()).unwrap());
    let _ = cache.shown_ready(&earlier, part).unwrap();
    cache.walking(waiting(&wire), Some(walked(&f, part, 4)));

    cache.stop(part);

    assert!(!cache.building(part), "the earlier state builds no more");
    let _ = cache.shown_ready(&earlier, part).unwrap();
    assert!(!cache.building(part), "until it is asked for anew");
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().errors, []);
    assert_eq!(shown.model().bodies.len(), 3);
}

#[test]
fn one_stop_of_a_replica_holds_for_every_copy_that_asked() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let tip = f.project().log_len() - 1;
    let [checked, shown] = [tip, tip].map(|at| f.copy_at(at));
    for view in [&checked, &shown, &checked] {
        let _ = cache.shown_ready(view, part);
    }
    cache.stop(part);
    for view in [&checked, &shown] {
        let _ = cache.shown_ready(view, part);
        assert!(!cache.building(part));
    }
    assert!(wire.sent.lock().unwrap().is_empty());
}

#[test]
fn an_earlier_state_released_while_the_replica_builds_it_keeps_nothing_and_asks_for_no_other() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let second = f.project().log_len() - 1;
    f.cube(part, 6.0, 5);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let (one, other) = (f.copy_at(first), f.copy_at(second));
    let _ = cache.shown_ready(&one, part);
    let _ = cache.shown_ready(&other, part);

    cache.release_copies();

    assert!(!cache.building(part) && cache.idle());
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 0, "none after it");
    assert!(!cache.shown_landed(&one, part));
    assert!(cache.shown_landed(&f.view(), part));

    let _ = cache.shown_ready(&other, part);
    cache.release_copies();
    f.cube(part, 9.0, 7);
    let _ = cache.shown_ready(&f.view(), part);
    assert!(cache.building(part), "it waits behind the released one");
    serve(&f, &wire, &mut replica, &cache);
    serve(&f, &wire, &mut replica, &cache);
    assert_eq!(bodies(&cache, &f, part), 4);
}

#[test]
fn an_assembly_that_lands_places_the_parts_the_page_has() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    let held = cache.shown_ready(&f.view(), part).unwrap();

    f.place(assembly, 2, part, 5.0);
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    serve(&f, &wire, &mut replica, &cache);

    let landed = cache.shown_ready(&f.view(), assembly).unwrap();
    let here = ModelCache::new(modules::kinds());
    let here = here.shown(&f.view(), assembly).unwrap();
    let landed = landed.model();
    assert_eq!(landed.occurrences.len(), 2);
    for occurrence in &landed.occurrences {
        assert!(Arc::ptr_eq(&occurrence.source, held.model()));
    }
    assert_eq!(names(landed), names(here.model()));
    let bounds = |model: &BuiltModel| model.shape.bounding_box();
    assert_eq!(bounds(landed), bounds(here.model()));
}

#[test]
fn an_assembly_places_the_part_its_replica_left_a_step_out_of() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let (inner, outer) = (f.assembly(), f.assembly());
    f.place(inner, 1, part, 0.0);
    f.place(outer, 1, inner, 0.0);
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), outer).unwrap();
    assert_eq!(bodies(&cache, &f, part), 2);

    f.place(outer, 2, inner, 5.0);
    let _ = cache.shown_ready(&f.view(), outer).unwrap();
    // A new replica walks the part again, which the page has whole.
    cache.walking(waiting(&wire), Some(walked(&f, part, 4)));
    cache.stop(outer);
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let landed = cache.shown_ready(&f.view(), outer).unwrap();
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(landed.model().shape.faces().count(), 12);
    for placed in &landed.model().occurrences {
        let source = &placed.source.occurrences[0].source;
        assert_eq!(source.errors[0].error, WalkError::Halted(Halt::Stopped));
        assert_eq!(source.bodies.len(), 1);
        assert!(Arc::ptr_eq(source, shown.model()), "the part shows alike");
    }
    assert!(!cache.building(outer));
}

#[test]
fn a_state_opened_again_takes_the_build_released_while_it_ran() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let _ = cache.shown_ready(&f.copy_at(first), part);
    cache.release_copies();
    let again = f.copy_at(first);
    let _ = cache.shown_ready(&again, part);

    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);

    assert!(cache.shown_landed(&again, part));
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 0, "built once");
}

#[test]
fn a_stop_behind_a_released_build_stops_what_waits_for_it() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let _ = cache.shown_ready(&f.copy_at(first), part);
    cache.walking(waiting(&wire), Some(walked(&f, part, 2)));
    cache.release_copies();
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part);

    cache.stop(part);

    let _ = cache.shown_ready(&f.view(), part);
    assert!(!cache.building(part) && cache.idle());
    assert!(wire.sent.lock().unwrap().is_empty());
    f.cube(part, 9.0, 7);
    let _ = cache.shown_ready(&f.view(), part);
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().errors, [], "no step is left out");
    assert_eq!(shown.model().bodies.len(), 4);
}

#[test]
fn the_mesh_a_build_arrives_with_counts_among_the_builds_of_copies() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let second = f.project().log_len() - 1;
    let held = |away: bool| {
        let bound = Arc::new(Copies::new(usize::MAX, usize::MAX));
        let wire = Arc::new(Wire {
            first_away: away,
            ..Wire::default()
        });
        let cache = ModelCache::remote(modules::kinds(), wire.clone());
        let cache = Arc::new(cache.sharing(Arc::clone(&bound)));
        let mut replica = Replica::new(modules::kinds());
        let mut show = |point| {
            let copy = f.copy_at(point);
            if !away {
                return cache.shown(&copy, part).unwrap();
            }
            let _ = cache.shown_ready(&copy, part);
            serve(&f, &wire, &mut replica, &cache);
            cache.shown_ready(&copy, part).unwrap()
        };
        let mesh = show(first).model().derived.bytes().map_or(0, |b| b.len());
        let _ = show(second);
        assert_eq!(bound.held().count, 1);
        (bound.held().bytes, mesh)
    };
    let ((here, _), (away, mesh)) = (held(false), held(true));
    assert!(mesh > 0);
    assert_eq!(away, here + mesh);
}

#[test]
fn a_step_that_crashes_the_replica_is_tried_once_more_then_left_out() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let crashing = walked(&f, part, 4);

    for _ in 0..2 {
        let id = waiting(&wire);
        wire.sent.lock().unwrap().clear();
        cache.walking(id, Some(crashing));
        assert!(cache.land(id, None));
        assert!(!cache.take_failure(&f.view(), part));
    }

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(
        shown.model().errors[0].error,
        WalkError::Halted(Halt::Crashed)
    );
}

#[test]
fn a_first_build_away_shows_an_empty_model_until_the_replica_lands() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));

    assert_eq!(bodies(&cache, &f, part), 0);
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    assert_eq!(bodies(&cache, &f, part), 1);
}

#[test]
fn a_worker_that_fails_to_start_leaves_the_first_build_to_the_page() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = Arc::new(ModelCache::remote(modules::kinds(), wire.clone()));
    assert_eq!(bodies(&cache, &f, part), 0);

    // The app gives up on a worker that never starts once the cache let go of its locks.
    cache.abandon_remote();

    let shown = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert!(shown.model().shape.triangulated(VIEW_DEFLECTION));
    assert!(!cache.building(part));
    assert_eq!(wire.sent.lock().unwrap().len(), 1);
}

#[test]
fn a_stop_while_waiting_behind_another_request_stops_the_one_served() {
    let mut f = Fixture::new();
    let first = f.part(0.0).1;
    let second = f.part(5.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), first).unwrap();
    let _ = cache.shown_ready(&f.view(), second).unwrap();
    f.cube(first, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), first).unwrap();
    let served = waiting(&wire);
    f.cube(second, 8.0, 3);
    let _ = cache.shown_ready(&f.view(), second).unwrap();
    let hanging = walked(&f, first, 4);
    cache.walking(served, Some(hanging));
    assert_eq!(
        cache.progress(&f.view(), second).unwrap().step,
        Some(hanging)
    );

    cache.stop(second);

    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        2
    );
    let errors = |data| {
        cache
            .shown_ready(&f.view(), data)
            .unwrap()
            .model()
            .errors
            .len()
    };
    assert_eq!(errors(first), 1);
    assert_eq!(errors(second), 0);
    assert_eq!(bodies(&cache, &f, second), 2);
}

#[test]
fn an_overridden_instance_reading_an_assembly_parameter_lands_and_holds_until_it_changes() {
    let mut f = Fixture::new();
    let (document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(document);
    f.change(
        table,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data: leg,
            name: "Leg".into(),
        }),
    );
    let gap =
        |mm: f64| AssemblyTransaction::SetParameter(Parameter::new("gap", format!("{mm} mm")));
    f.change(table, gap(10.0));
    let depth = Parameter::new("depth", "1 mm");
    f.part_change(leg, ModelingTransaction::SetParameter(depth.clone()));
    f.part_change(
        leg,
        ModelingTransaction::SetExpression {
            step_id: uuid::Uuid::from_u128(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    f.place(table, 1, leg, 0.0);
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: uuid::Uuid::from_u128(1),
            change: InstanceChange::SetOverrides(ParameterOverrides::from([(
                depth.id,
                Expression::new("gap", Units::default()),
            )])),
        },
    );
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), table).unwrap();

    f.change(table, gap(20.0));
    let _ = cache.shown_ready(&f.view(), table).unwrap();
    serve(&f, &wire, &mut replica, &cache);
    let placed = cache.shown_ready(&f.view(), table).unwrap();
    let height = common::max_z(&placed.model().occurrences[0].source.shape);
    assert_eq!(
        ((height - 20.0).abs() < 1e-6, cache.building(table)),
        (true, false)
    );

    f.change(table, gap(30.0));
    let _ = cache.shown_ready(&f.view(), table).unwrap();
    assert!(cache.building(table));
}

#[test]
fn a_face_the_replica_mesher_left_out_lands_left_out() {
    let mut f = Fixture::new();
    let (_, part) = f.document::<ModelingModule>();
    f.half_turn(
        part,
        1,
        [-1.766_379_682_521_801_4e-7, 4.799_999_713_897_705],
        1.050_001_201_837_858_4,
        [
            [-7.000_000_953_674_316, -1.087_999_820_709_228_5],
            [7.000_000_476_837_158, 0.895_333_528_518_676_8],
        ],
    );
    f.half_turn(
        part,
        3,
        [1.360_000_133_514_404_3, -4.800_000_190_734_863],
        1.049_999_713_897_705,
        [
            [-7.0, 1.280_666_828_155_517_6],
            [6.999_998_092_651_367, -0.702_666_521_072_387_7],
        ],
    );
    let (wire, cache) = remote();
    let view = f.view();
    let _ = cache.built_soon(&view, part);

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 0);
    let Soon::Built(Ok(model)) = cache.built_soon(&view, part) else {
        panic!("the replica's model lands");
    };
    let mesh = model.shape.mesh_mapped(VIEW_DEFLECTION).unwrap();
    let counts: Vec<usize> = mesh.face_spans().iter().map(|span| span.count).collect();
    assert_eq!(counts.iter().filter(|&&n| n == 0).count(), 1, "{counts:?}");
}

#[test]
fn a_replica_builds_the_host_of_a_part_edited_in_place_with_the_draft_opened_after() {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let table = f.assembly();
    f.place(table, 1, leg, 0.0);
    f.place(table, 2, leg, 2.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let second_height = |cache: &Arc<ModelCache>, f: &Fixture| {
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        let (shown, settled) = cache
            .hosting_tracked(&tracked, table, uuid::Uuid::from_u128(1), leg)
            .unwrap();
        let occurrences = &shown.model().occurrences;
        assert!(!occurrences[0].shown);
        let (min, max) = occurrences[1].source.shape.bounding_box().unwrap();
        ((max[2] - min[2]).round(), settled)
    };
    assert_eq!(second_height(&cache, &f), (1.0, true));

    f.open_depth_draft(leg, uuid::Uuid::from_u128(2), 4.0);
    assert_eq!(second_height(&cache, &f), (1.0, false));
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(second_height(&cache, &f), (4.0, true));
}

/// A page that shows `part` with the draft somebody else has open in it, which the replica builds.
struct Drafting {
    f: Fixture,
    part: project::DataId,
    wire: Arc<Wire>,
    cache: Arc<ModelCache>,
    replica: Replica,
    step: modeling_module::persistent_data::Step,
}

impl Drafting {
    const DRAFT: uuid::Uuid = uuid::Uuid::from_u128(77);

    fn new() -> Self {
        let (f, part, step) = common::part_and_step();
        let (wire, cache) = remote();
        let mut drafting = Self {
            f,
            part,
            wire,
            cache,
            replica: Replica::new(modules::kinds()),
            step,
        };
        assert_eq!(drafting.own(), 1);
        drafting.draft(2.0);
        assert!(drafting.drawn().is_none());
        assert_eq!(drafting.sent(), 1);
        drafting
    }

    /// The bodies of the user's own model.
    fn own(&self) -> usize {
        bodies(&self.cache, &self.f, self.part)
    }

    /// Opens the draft with `depth`.
    fn draft(&mut self, depth: f64) {
        let mut step = self.step.clone();
        let ModelingOperation::Extrude(extrude) = &mut step.operation else {
            panic!("the step extrudes");
        };
        extrude.extent = ExtrudeExtent::Blind { depth };
        self.f.show_others(self.part, Self::DRAFT, step);
    }

    /// The model a frame draws of the draft, which asks for it.
    fn drawn(&self) -> Option<Arc<BuiltModel>> {
        let (tracked, _) = project::TrackedProjectView::new(self.f.view());
        self.cache.others_tracked(&tracked, self.part, Self::DRAFT)
    }

    fn sent(&self) -> usize {
        self.wire.sent.lock().unwrap().len()
    }

    fn restarts(&self) -> usize {
        self.wire.restarts.load(Ordering::SeqCst)
    }

    fn serve(&mut self) -> usize {
        serve(&self.f, &self.wire, &mut self.replica, &self.cache)
    }

    /// What the app does every quarter of a second while something builds.
    fn tick(&self) {
        self.cache.retain(&self.f.view());
    }
}

/// Longer than a draft may keep the replica from the user's own builds.
const LONG: std::time::Duration = std::time::Duration::from_millis(1100);

#[test]
fn a_long_build_of_a_draft_makes_way_for_the_user_s_own() {
    let mut page = Drafting::new();
    page.f.cube(page.part, 9.0, 3);
    assert_eq!(page.own(), 1);
    page.tick();
    assert_eq!(page.restarts(), 0, "a quick one lands first");
    std::thread::sleep(LONG);
    page.tick();
    assert_eq!((page.restarts(), page.sent()), (1, 1));

    // It is not asked for again, neither while the own build waits nor after it.
    assert!(page.drawn().is_none());
    assert_eq!(page.serve(), 1);
    assert_eq!(page.own(), 2);
    assert!(page.drawn().is_none());
    page.f.cube(page.part, 12.0, 5);
    assert_eq!(page.own(), 2);
    assert_eq!(page.serve(), 1);
    assert!(page.drawn().is_none());
    assert_eq!(page.sent(), 0);

    page.draft(3.0);
    assert!(page.drawn().is_none());
    assert_eq!(page.serve(), 1);
    assert_eq!(page.drawn().unwrap().bodies.len(), 4);
}

#[test]
fn a_draft_waits_until_the_replica_built_what_the_user_waits_for() {
    let mut page = Drafting::new();
    assert_eq!(page.serve(), 1);
    page.f.cube(page.part, 9.0, 3);
    assert_eq!(page.own(), 1);
    page.draft(3.0);
    assert!(page.drawn().is_some(), "the one built last stands in");
    assert_eq!(page.serve(), 1);
    assert_eq!(page.own(), 2);
    let _ = page.drawn();
    assert_eq!(page.serve(), 1);
    assert_eq!(page.drawn().unwrap().bodies.len(), 3);
}

#[test]
fn a_stop_takes_the_draft_from_the_replica_for_good() {
    let mut page = Drafting::new();
    page.f.cube(page.part, 9.0, 3);
    assert_eq!(page.own(), 1);
    page.cache.stop(page.part);
    assert_eq!((page.restarts(), page.sent()), (1, 1));
    assert!(page.drawn().is_none());
    assert_eq!(page.serve(), 1);
    assert_eq!(page.own(), 2, "the stop leaves out no step");
    assert!(page.drawn().is_none());
    assert_eq!(page.sent(), 0);
}

#[test]
fn a_draft_that_crashes_the_replica_is_tried_once() {
    let mut page = Drafting::new();
    let id = waiting(&page.wire);
    page.wire.sent.lock().unwrap().clear();
    let crashing = walked(&page.f, page.part, 2);
    page.cache.walking(id, Some(crashing));
    assert!(page.cache.land(id, None));
    assert!(page.drawn().is_none());
    assert_eq!(page.sent(), 0);

    // The step it walked is no reason to leave it out of the user's own model.
    page.f.cube(page.part, 9.0, 3);
    assert_eq!(page.own(), 1);
    assert_eq!(page.serve(), 1);
    assert_eq!(page.own(), 2);
}

#[test]
fn a_draft_nobody_sees_any_more_leaves_the_replica() {
    let mut page = Drafting::new();
    page.f
        .show_drafts(page.part, std::collections::BTreeMap::new());
    std::thread::sleep(LONG);
    page.tick();
    assert_eq!((page.restarts(), page.sent()), (1, 0));
    assert!(page.cache.idle());
}

#[test]
fn a_page_without_a_replica_builds_no_draft_of_somebody_else() {
    let page = Drafting::new();
    page.cache.abandon_remote();
    assert!(page.drawn().is_none());
    assert_eq!(page.own(), 1);
}

/// Draws a rectangle, a triangle, a rectangle and a hexagon 15 mm above each other in `part` and
/// lofts them. They differ in their number of corners, so the sides of the loft are numbered.
fn numbered_loft(f: &mut Fixture, part: project::DataId) {
    let sections: [&[(f64, f64)]; 4] = [
        &[(-10.0, -8.0), (10.0, -8.0), (10.0, 8.0), (-10.0, 8.0)],
        &[(9.55, 2.96), (-7.34, 6.8), (-2.22, -9.75)],
        &[(-5.0, -7.0), (5.0, -7.0), (5.0, 7.0), (-5.0, 7.0)],
        &[
            (8.955, 0.898),
            (3.699, 8.205),
            (-5.256, 7.306),
            (-8.955, -0.898),
            (-3.699, -8.205),
            (5.256, -7.306),
        ],
    ];
    for (i, corners) in (1u128..).zip(sections) {
        let (ids, count) = (i * 1000, corners.len() as u128);
        let point = |(k, (x, y)): (u128, &(f64, f64))| {
            let pos = Point2D::new(*x, *y);
            (Uuid::from_u128(ids + k), SketchPoint { pos, fixed: false })
        };
        let line = |k| {
            let start = Uuid::from_u128(ids + k);
            let end = Uuid::from_u128(ids + (k + 1) % count);
            (
                Uuid::from_u128(ids + 10 + k),
                SketchEntity::Line { start, end },
            )
        };
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY).with_offset(15.0 * (i - 1) as f64),
            points: (0..).zip(corners).map(point).collect(),
            entities: (0..count).map(line).collect(),
            ..Sketch::default()
        };
        f.step(part, i, ModelingOperation::Sketch(sketch));
    }
    let loft = Loft {
        sections: [1, 2, 3, 4].map(Uuid::from_u128).to_vec(),
        ..Loft::new()
    };
    f.step(part, LOFT, ModelingOperation::Loft(loft));
}

const LOFT: u128 = 10;

/// A corner on the front of the bottom, along the seam that rises from it, and a side next to the
/// seam. Only the number of the seam tells it from others, and another order gives it to another.
fn on_a_seam(model: &BuiltModel) -> (SnapGeometry, TopoRef) {
    let corner = Shape::from_vertex(&Vertex::from_point(&Point::new(-5.714, -8.0, 0.0)));
    let near = |sub: &Shape| sub.distance(&corner).is_some_and(|d| d.value < 0.01);
    let named = |sub: Shape| model.names.reference(&sub, &model.shape).unwrap();
    let rises = |named: &TopoRef| named.fingerprint.centroid[2] > 1.0;
    let mut vertices = model.shape.vertices().map(|v| Shape::from_vertex(&v));
    let vertex = Box::new(named(vertices.find(near).unwrap()));
    let edges = model.shape.edges().map(|e| Shape::from_edge(&e));
    let edge = edges.filter(near).map(named).find(rises).unwrap();
    let faces = model.shape.faces().map(|f| Shape::from_face(&f));
    let side = faces.filter(near).map(named).find(rises).unwrap();
    (SnapGeometry::Vertex { vertex, edge }, side)
}

#[test]
fn a_loft_a_replica_rebuilt_in_another_order_warns_on_the_page_and_in_its_assembly() {
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>().1;
    numbered_loft(&mut f, part);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let (at, side) = on_a_seam(cache.shown_ready(&f.view(), part).unwrap().model());
    let picks: Vec<TopoRef> = at.references().into_iter().cloned().collect();
    let table = f.assembly();
    f.place(table, 1, part, 0.0);
    f.place(table, 2, part, 100.0);
    let snap = |instance, at, on| Some(Box::new(Snap::new(Uuid::from_u128(instance), at, on)));
    let joint = Joint {
        id: Uuid::from_u128(3),
        first: snap(1, at, Some(side)),
        second: snap(2, SnapGeometry::Origin { axis: WorldAxis::Z }, None),
        ..Joint::default()
    };
    f.change(table, AssemblyTransaction::AddJoint(joint));
    let warned = |f: &Fixture| {
        let shown = cache.shown_ready(&f.view(), table).unwrap();
        let built = shown.output::<BuiltAssembly>().unwrap();
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        built.joint_warnings.clone()
    };
    let doubted = |f: &Fixture| {
        let shown = cache.shown_ready(&f.view(), part).unwrap();
        let names = &shown.model().names;
        picks.iter().any(|pick| names.found_by_fingerprint(pick))
    };
    let _ = (doubted(&f), warned(&f));
    serve(&f, &wire, &mut replica, &cache);
    assert_eq!((doubted(&f), warned(&f)), (false, vec![]));

    let moved = [1, 3, 2, 4].map(Uuid::from_u128).to_vec();
    f.part_change(
        part,
        ModelingTransaction::Edit {
            step_id: Uuid::from_u128(LOFT),
            change: ModelingChange::Loft(LoftChange::SetSections(moved)),
        },
    );
    let _ = (doubted(&f), warned(&f));
    assert!(serve(&f, &wire, &mut replica, &cache) > 0);

    assert!(!cache.building(part) && !cache.building(table));
    assert_eq!(
        (doubted(&f), warned(&f)),
        (true, vec![(Uuid::from_u128(3), 0)])
    );
}
