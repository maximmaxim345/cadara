use assembly_module::assembly::{
    AssemblyTransaction, InlinePart, Instance, InstanceChange, InstanceTarget,
};
use assembly_module::session::SessionChange;
use assembly_module::AssemblyModule;
use model_cache::{
    Copies, Halt, ModelCache, PartStep, ReadState, Remote, Replica, Soon, WalkedStep,
};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::import::{
    compare, read_ahead, FileFormat, Import, Replacement, KEPT_FROM,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::ModelingModule;
use modeling_module::VIEW_DEFLECTION;
use occara::shape::Shape;
use occara::step::ReadWatch;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

mod common;
use common::Fixture;

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
    /// The files to read, which a replica takes in the order of their ids with the requests.
    files: Mutex<Vec<(u64, Vec<u8>)>>,
    /// The requests to compare a file, in the same order.
    compared: Mutex<Vec<(u64, Vec<u8>)>>,
    restarts: AtomicUsize,
    first_away: bool,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.sent.lock().unwrap().push((id, request));
    }

    fn read(&self, id: u64, file: &[u8], _to_store: bool) {
        self.files.lock().unwrap().push((id, file.to_vec()));
    }

    fn drop_read(&self, id: u64) {
        self.files.lock().unwrap().retain(|(waits, _)| *waits != id);
    }

    fn compare(&self, id: u64, request: Vec<u8>) {
        self.compared.lock().unwrap().push((id, request));
    }

    fn restart(&self) {
        self.sent.lock().unwrap().clear();
        self.files.lock().unwrap().clear();
        self.compared.lock().unwrap().clear();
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

/// Notes the steps a walk names to its project.
#[derive(Default)]
struct Walked(Mutex<Vec<WalkedStep>>);

impl ProjectInputs for Walked {
    fn walking(&self, step: WalkedStep) {
        self.0.lock().unwrap().push(step);
    }
}

/// Step `id` of `data` as a walk names it to its project.
fn walked(f: &Fixture, data: project::DataId, id: u128) -> PartStep {
    let view = f.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let walked = Walked::default();
    let _ = part.persistent.build_with(&walked);
    let step = walked
        .0
        .into_inner()
        .unwrap()
        .into_iter()
        .find(|walked| walked.step == uuid::Uuid::from_u128(id))
        .unwrap();
    PartStep { part: data, step }
}

/// The id of the one request waiting.
fn waiting(wire: &Wire) -> u64 {
    let sent = wire.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    sent[0].0
}

/// Every reply a replica gives to `request`.
fn replies(f: &Fixture, replica: &mut Replica, request: &[u8]) -> Vec<Vec<u8>> {
    let mut replies = Vec::new();
    let served = replica.serve(request, f.registry(), &mut |reply| replies.push(reply));
    served.unwrap();
    replies
}

/// Serves every request sent so far and lands the replies, the count served.
fn serve(f: &Fixture, wire: &Wire, replica: &mut Replica, cache: &ModelCache) -> usize {
    let sent = std::mem::take(&mut *wire.sent.lock().unwrap());
    for (id, request) in &sent {
        for reply in replies(f, replica, request) {
            assert!(cache.land(*id, Some(&reply)));
        }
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

/// What `model` places, with its names, hidden instances and errors, down to its parts.
fn placed(model: &BuiltModel) -> Vec<String> {
    let mut placed = names(model);
    placed.push(format!("{:?} {:?}", model.errors, model.warnings));
    for occurrence in &model.occurrences {
        placed.push(format!(
            "{} {:?} {} {}",
            occurrence.id, occurrence.placement, occurrence.grounded, occurrence.shown
        ));
        placed.extend(self::placed(&occurrence.source));
    }
    placed
}

#[test]
fn an_assembly_put_together_on_the_page_is_the_one_built_directly() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 14.829_037_328_432_975, 3);
    let (leg, rig) = (f.assembly(), f.assembly());
    f.place(leg, 1, part, 0.1);
    f.place(leg, 2, part, 5.0);
    f.place(rig, 3, leg, 0.3);
    f.place(rig, 4, part, 40.0);
    f.place(rig, 5, leg, 80.0);
    let view = f.view();
    let bodies = ModelCache::new(modules::kinds()).shown(&view, part);
    let body = bodies.unwrap().model().bodies[1].id.clone();
    for id in [6, 7] {
        let one = Instance {
            target: InstanceTarget::Body(body.clone()),
            ..common::instance(id, part, 20.0)
        };
        f.change(rig, AssemblyTransaction::AddInstance(one));
    }
    let hidden = uuid::Uuid::from_u128(4);
    f.session::<AssemblyModule>(rig, SessionChange::ToggleHidden(hidden));
    let view = f.view();
    let (wire, cache) = remote();
    assert!(matches!(cache.shown_soon(&view, rig), Some(Soon::Building)));

    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);

    let Some(Soon::Built(Ok(landed))) = cache.shown_soon(&view, rig) else {
        panic!("the assembly landed");
    };
    let landed = landed.model();
    let here = ModelCache::new(modules::kinds()).shown(&view, rig).unwrap();
    assert_eq!(placed(landed), placed(here.model()));
    let shown: Vec<bool> = landed.occurrences.iter().map(|o| o.shown).collect();
    assert_eq!(shown, [true, false, true, true, true]);
    let single = &landed.occurrences[3].source;
    assert_eq!(single.bodies.len(), 1);
    let whole = &landed.occurrences[1].source;
    assert_eq!(
        single.shape.identity_hash(),
        whole.bodies[1].shape.identity_hash(),
        "one body shares its shape with the part"
    );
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
fn an_older_assembly_keeps_its_sent_mesh_up_to_a_size_and_is_sent_with_one_again() {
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
        let mut replica = Replica::new(modules::kinds()).keeping(bytes);
        let one = landed(&f, &undone, assembly, &mut replica, &first);
        let size = sent(&one).unwrap();
        let two = landed(&f, &edited, assembly, &mut replica, &first);
        assert_eq!(sent(&one), kept.then_some(size));
        assert_eq!(replica.older_meshes() > 0, kept);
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
    let mut replica = Replica::new(modules::kinds()).keeping(0);
    let model = landed(&f, &before, assembly, &mut replica, &page);
    let mesh = || MeshCache::default().mesh(&SharedModel(Arc::clone(&model), true));
    let sent = mesh();
    assert!(sent.pieces.iter().all(|piece| piece.mesh.is_none()));
    let _ = landed(&f, &f.view(), assembly, &mut replica, &page);
    assert!(model.derived.is_empty());
    let placed = mesh();

    assert_eq!(placed.pieces.len(), 3);
    assert!(placed.pieces.iter().all(|piece| piece.mesh.is_some()));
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

/// An Assembly of two parts, whose build a replica answered and the page took the first part of.
struct HalfTaken {
    f: Fixture,
    assembly: project::DataId,
    wire: Arc<Wire>,
    cache: Arc<ModelCache>,
    replica: Replica,
    id: u64,
    rest: Vec<Vec<u8>>,
}

fn half_taken() -> HalfTaken {
    let mut f = Fixture::new();
    let (first, second) = (f.part(0.0).1, f.part(20.0).1);
    let assembly = f.assembly();
    f.place(assembly, 1, first, 0.0);
    f.place(assembly, 2, second, 5.0);
    f.place(assembly, 3, first, 50.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    assert!(matches!(
        cache.built_soon(&f.view(), assembly),
        Soon::Building
    ));
    let (id, request) = wire.sent.lock().unwrap().remove(0);
    let mut rest = replies(&f, &mut replica, &request);
    assert_eq!(rest.len(), 3, "a reply per part and one for the assembly");
    assert_eq!(cache.progress(&f.view(), assembly).unwrap().taken, None);
    assert!(cache.land(id, Some(&rest.remove(0))));
    assert_eq!(
        cache.progress(&f.view(), assembly).unwrap().taken,
        Some((1, 2))
    );
    HalfTaken {
        f,
        assembly,
        wire,
        cache,
        replica,
        id,
        rest,
    }
}

impl HalfTaken {
    /// Asserts that the page holds no part and drops the replies still coming.
    fn assert_nothing_taken(&self) {
        for reply in &self.rest {
            assert!(!self.cache.land(self.id, Some(reply)));
        }
        assert_eq!(self.held(), 0);
    }

    /// How many of the parts and the assembly the page holds a model of.
    fn held(&self) -> usize {
        let view = self.f.view();
        view.documents()
            .filter(|document| self.cache.shown_landed(&view, document.primary()))
            .count()
    }

    /// Builds the assembly in `replica` and asserts that it holds its three instances.
    fn assert_builds(&self, replica: &mut Replica) {
        let view = self.f.view();
        let _ = self.cache.built_soon(&view, self.assembly);
        assert_eq!(serve(&self.f, &self.wire, replica, &self.cache), 1);
        let Soon::Built(Ok(built)) = self.cache.built_soon(&view, self.assembly) else {
            panic!("the assembly landed");
        };
        assert_eq!(built.occurrences.len(), 3);
    }
}

#[test]
fn an_assembly_lands_part_by_part_and_shows_once_all_of_it_came() {
    let mut half = half_taken();
    let view = half.f.view();
    let last = half.rest.pop().unwrap();
    for reply in std::mem::take(&mut half.rest) {
        assert!(half.cache.land(half.id, Some(&reply)));
    }
    let taken = half
        .cache
        .progress(&half.f.view(), half.assembly)
        .unwrap()
        .taken;
    assert_eq!(taken, Some((2, 2)));
    let soon = half.cache.built_soon(&view, half.assembly);
    assert!(matches!(soon, Soon::Building));
    assert_eq!(half.held(), 0);

    assert!(half.cache.land(half.id, Some(&last)));
    assert_eq!(half.held(), 3);

    let Soon::Built(Ok(built)) = half.cache.built_soon(&view, half.assembly) else {
        panic!("the assembly landed");
    };
    let sources: Vec<_> = built.occurrences.iter().map(|o| &o.source).collect();
    assert_eq!(sources.len(), 3);
    assert!(Arc::ptr_eq(sources[0], sources[2]), "one part placed twice");
    assert!(half.wire.sent.lock().unwrap().is_empty());
}

#[test]
fn a_stop_between_two_parts_leaves_nothing_and_keeps_a_replica_that_answered() {
    let mut half = half_taken();
    half.cache.answered(half.id);

    half.cache.stop(half.assembly);

    assert_eq!(half.wire.restarts.load(Ordering::SeqCst), 0);
    assert!(!half.cache.building(half.assembly));
    half.assert_nothing_taken();

    let part = half.f.part(80.0).1;
    half.f.place(half.assembly, 4, part, 90.0);
    let view = half.f.view();
    let _ = half.cache.built_soon(&view, half.assembly);
    let mut replica = std::mem::replace(&mut half.replica, Replica::new(modules::kinds()));
    assert_eq!(serve(&half.f, &half.wire, &mut replica, &half.cache), 1);
    assert!(matches!(
        half.cache.built_soon(&view, half.assembly),
        Soon::Built(Ok(_))
    ));
}

#[test]
fn a_stop_while_a_replica_still_answers_ends_it_and_leaves_nothing() {
    let half = half_taken();

    half.cache.stop(half.assembly);

    assert_eq!(half.wire.restarts.load(Ordering::SeqCst), 1);
    assert!(!half.cache.building(half.assembly));
    half.assert_nothing_taken();
}

#[test]
fn a_replica_that_ends_between_two_parts_leaves_nothing_of_them() {
    let half = half_taken();

    half.wire.restart();
    assert!(half.cache.land(half.id, None));

    assert!(half.cache.take_failure(&half.f.view(), half.assembly));
    half.assert_nothing_taken();
}

#[test]
fn a_replica_that_dies_after_its_answer_leaves_no_build_waiting_for_parts() {
    let half = half_taken();
    half.cache.answered(half.id);
    assert_eq!(half.cache.served_request(), None);

    half.wire.restart();
    half.cache.replica_died();

    assert!(half.cache.building(half.assembly));
    half.assert_nothing_taken();
    half.assert_builds(&mut Replica::new(modules::kinds()));
}

#[test]
fn a_new_replica_answers_a_build_from_its_first_part_again() {
    let mut half = half_taken();
    let other = half.f.part(80.0).1;
    let view = half.f.view();
    assert!(matches!(
        half.cache.built_soon(&view, other),
        Soon::Building
    ));
    let failing = waiting(&half.wire);

    half.wire.restart();
    assert!(half.cache.land(failing, None));

    assert!(half.cache.building(half.assembly));
    assert_eq!(
        half.cache
            .progress(&half.f.view(), half.assembly)
            .unwrap()
            .taken,
        None
    );
    half.assert_nothing_taken();
    half.assert_builds(&mut Replica::new(modules::kinds()));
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

/// A STEP file holding a plate and two pins.
fn bracket() -> Arc<project::Attachment> {
    let bytes = include_bytes!("../../occara/tests/data/bracket.step");
    Arc::new(project::Attachment::new(bytes.to_vec()))
}

/// Takes the one file waiting to be read.
fn file(wire: &Wire) -> (u64, Vec<u8>) {
    let mut files = wire.files.lock().unwrap();
    assert_eq!(files.len(), 1);
    files.remove(0)
}

#[test]
fn a_replica_reads_a_file_and_says_whether_a_step_can_import_it() {
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let outline = read_ahead(&bracket(), &ReadWatch::new()).unwrap();
    assert!(outline.is_ok());
    for (contents, expected) in [
        (bracket(), outline),
        (
            Arc::new(project::Attachment::new(b"no STEP file".to_vec())),
            Err(ImportError::Unreadable),
        ),
    ] {
        let id = cache.read_file(Arc::clone(&contents), true).unwrap();
        assert_eq!(cache.read_state(id), Some(ReadState::Running(0)));
        cache.reading(id, 40);
        assert_eq!(cache.read_state(id), Some(ReadState::Running(40)));

        let (sent, bytes) = file(&wire);
        assert_eq!(sent, id);
        let mut reply = replica.read(bytes, true, |_| {});
        let deflated = project::format::deflate(&contents);
        assert_eq!(reply.ends_with(&deflated), expected.is_ok());
        if expected.is_ok() {
            reply.truncate(reply.len() - deflated.len());
            reply.extend_from_slice(b"from the replica");
        }
        assert!(cache.land(id, Some(&reply)));

        if expected.is_ok() {
            assert_eq!(contents.take_deflated(), b"from the replica");
        }
        assert_eq!(cache.read_state(id), Some(ReadState::Read(expected)));
        cache.end_read(id);
        assert_eq!(cache.read_state(id), None);
    }
    assert_eq!(wire.restarts.load(Ordering::SeqCst), 0, "every read ended");
}

#[test]
fn a_file_the_project_holds_is_not_deflated_again() {
    let mut replica = Replica::new(modules::kinds());
    let reply = replica.read(bracket().to_vec(), false, |_| {});
    assert!(!reply.ends_with(&project::format::deflate(&bracket())));
    let new = replica.read(bracket().to_vec(), true, |_| {});
    assert!(new.starts_with(&reply), "the same without the file");
}

#[test]
fn stopping_a_file_being_read_ends_the_replica_and_sends_the_builds_again() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let id = cache.read_file(bracket(), false).unwrap();
    let view = f.view();
    assert!(matches!(cache.built_soon(&view, part), Soon::Building));
    let _ = f.document::<ModelingModule>();

    cache.end_read(id);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert!(wire.files.lock().unwrap().is_empty(), "the file is dropped");
    assert_eq!(waiting(&wire), cache.served_request().unwrap());
}

#[test]
fn a_file_stopped_while_it_waits_behind_a_build_is_never_read() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    let id = cache.read_file(bracket(), false).unwrap();

    cache.end_read(id);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 0);
    assert!(wire.files.lock().unwrap().is_empty());
    assert_eq!(cache.served_request(), Some(waiting(&wire)));
    assert!(!cache.land(id, Some(&[])), "nothing waits for the reply");
}

#[test]
fn stopping_a_build_that_waits_behind_a_file_keeps_the_file_being_read() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let id = cache.read_file(bracket(), false).unwrap();
    cache.reading(id, 30);
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();

    cache.stop(part);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 0);
    assert_eq!(cache.read_state(id), Some(ReadState::Running(30)));
    assert!(!cache.building(part));
}

#[test]
fn a_replica_that_ends_on_a_file_fails_its_read_only() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let id = cache.read_file(bracket(), false).unwrap();
    let second = cache.read_file(bracket(), false).unwrap();
    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    assert_eq!(cache.served_request(), Some(id));

    wire.restart();
    assert!(cache.land(id, None));

    assert_eq!(cache.read_state(id), Some(ReadState::Failed));
    assert_eq!(cache.served_request(), Some(second), "the next is read");
    assert_eq!(file(&wire).0, second);
    assert_eq!(wire.sent.lock().unwrap().len(), 1, "the build waits again");
}

#[test]
fn an_abandoned_replica_leaves_a_file_to_the_page() {
    let (_, cache) = remote();
    let id = cache.read_file(bracket(), false).unwrap();
    cache.abandon_remote();
    assert_eq!(cache.read_state(id), Some(ReadState::Abandoned));
    assert_eq!(cache.read_file(bracket(), false), None);
}

#[test]
fn a_cache_that_builds_here_reads_no_file_away() {
    assert_eq!(
        ModelCache::new(modules::kinds()).read_file(bracket(), false),
        None
    );
}

/// A part whose first step imports the bracket.
fn imported(f: &mut Fixture) -> (project::DataId, Replacement) {
    importing(f, bracket())
}

/// A part whose first step imports `file`.
fn importing(f: &mut Fixture, file: Arc<project::Attachment>) -> (project::DataId, Replacement) {
    let part = f.document::<ModelingModule>().1;
    let import = Import {
        attachment: f.attach(file),
        file_name: "bracket.step".into(),
        placed_as_written: true,
        part: None,
        names: None,
        format: FileFormat::Step,
    };
    f.step(part, 1, ModelingOperation::Import(import.clone()));
    (
        part,
        Replacement {
            import,
            part: None,
            format: FileFormat::Step,
        },
    )
}

#[test]
fn a_new_replica_loads_what_the_one_before_read_from_a_large_file() {
    let mut f = Fixture::new();
    let mut large = bracket().to_vec();
    large.resize(KEPT_FROM, b'\n');
    let file = Arc::new(project::Attachment::new(large));
    let id = file.id();
    let part = importing(&mut f, file).0;
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = replica.read(f.view().attachment(id).unwrap().to_vec(), true, |_| {});
    assert!(
        replica.unkept_reads().is_empty(),
        "no project may ever hold the file"
    );

    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    serve(&f, &wire, &mut replica, &cache);
    let [(of, read)] = replica.unkept_reads().try_into().ok().unwrap();
    assert_eq!(of, id);
    assert!(replica.unkept_reads().is_empty(), "it is given out once");
    cache.keep_read(id, read.to_bytes().unwrap());

    wire.restart();
    cache.replica_died();
    f.cube(part, 1000.0, 2);
    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    let mut new = Replica::new(modules::kinds());
    serve(&f, &wire, &mut new, &cache);
    let Soon::Built(Ok(built)) = cache.built_soon(&f.view(), part) else {
        panic!("the new replica answered the build");
    };
    let direct = Arc::new(ModelCache::new(modules::kinds()));
    let direct = direct.shown_ready(&f.view(), part).unwrap();
    let faces = |model: &BuiltModel| model.shape.faces().count();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(faces(&built), faces(direct.model()));
    assert!(new.unkept_reads().is_empty(), "it read nothing itself");
}

/// Takes the one comparison waiting to be made.
fn comparison(wire: &Wire) -> (u64, Vec<u8>) {
    let mut compared = wire.compared.lock().unwrap();
    assert_eq!(compared.len(), 1);
    compared.remove(0)
}

#[test]
fn a_replica_compares_a_file_with_the_import_it_replaces() {
    let mut f = Fixture::new();
    let (part, replacement) = imported(&mut f);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let expected = compare(&f.view(), &replacement, &bracket());
    assert!(expected.is_ok());

    let id = cache
        .compare_file(f.view(), vec![replacement], bracket())
        .unwrap();
    assert_eq!(cache.read_state(id), Some(ReadState::Running(0)));
    let (sent, request) = comparison(&wire);
    assert_eq!(sent, id);
    let reply = replica.compare(&request, f.registry(), |_| {}).unwrap();
    assert!(cache.land(id, Some(&reply)));
    assert_eq!(
        cache.read_state(id),
        Some(ReadState::Compared(vec![expected]))
    );

    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(bodies(&cache, &f, part), 3, "the replica holds the view");
}

#[test]
fn a_new_replica_gets_the_whole_project_for_a_comparison_that_waits() {
    let mut f = Fixture::new();
    let (part, replacement) = imported(&mut f);
    let (wire, cache) = remote();
    assert!(matches!(cache.built_soon(&f.view(), part), Soon::Building));
    let building = waiting(&wire);
    let id = cache
        .compare_file(f.view(), vec![replacement], bracket())
        .unwrap();

    wire.restart();
    assert!(cache.land(building, None));

    let (sent, request) = comparison(&wire);
    assert_eq!(sent, id);
    let mut fresh = Replica::new(modules::kinds());
    let reply = fresh.compare(&request, f.registry(), |_| {}).unwrap();
    assert!(cache.land(id, Some(&reply)));
    let Some(ReadState::Compared(compared)) = cache.read_state(id) else {
        panic!("the comparison landed");
    };
    assert!(matches!(compared.as_slice(), [Ok(_)]));
}
