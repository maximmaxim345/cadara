use assembly_module::assembly::{
    AssemblyTransaction, InlinePart, Instance, InstanceChange, InstanceTarget,
};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, Snap};
use assembly_module::session::SessionChange;
use assembly_module::AssemblyModule;
use model_cache::{Copies, Halt, ModelCache, ReadState, Remote, Replica, Soon};
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::import::{
    compare, read_ahead, FileFormat, Import, Replacement, KEPT_FROM,
};
use modeling_module::operation::loft::{Loft, LoftChange};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::snap::SnapGeometry;
use modeling_module::step_error::{ImportError, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use modeling_module::VIEW_DEFLECTION;
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use occara::step::ReadWatch;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

mod common;
use common::{walked, Fixture};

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

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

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
fn a_rename_and_material_after_a_landed_build_send_nothing_to_the_replica() {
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
    f.part_change(part, rename(2, "Base"));
    let renamed = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(landed.model(), renamed.model()));
    assert!(!cache.building(part));
    assert!(wire.sent.lock().unwrap().is_empty());

    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
}

fn rename(step: u128, new_name: &str) -> ModelingTransaction {
    ModelingTransaction::Rename(modeling_module::persistent_data::Rename {
        id: Uuid::from_u128(step),
        new_name: new_name.into(),
    })
}

#[test]
fn a_rename_after_a_landed_error_with_the_old_name_lands_the_new_one() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.part_change(
        part,
        ModelingTransaction::Suppress {
            step_id: Uuid::from_u128(1),
            suppressed: true,
        },
    );
    for name in ["Base", "Block"] {
        f.part_change(part, rename(1, name));
        let _ = cache.shown_ready(&f.view(), part).unwrap();
        assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
        let landed = cache.shown_ready(&f.view(), part).unwrap();
        let error = landed.model().errors[0].to_string();
        assert_eq!(error, format!("{name} is suppressed."));
    }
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

/// A page whose builds all run in the replica.
fn page() -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire {
        first_away: true,
        ..Wire::default()
    });
    let cache = ModelCache::remote(modules::kinds(), wire.clone());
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
    let page = page();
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
fn stopping_an_answered_assembly_starts_the_edit_waiting_for_it() {
    let mut half = half_taken();
    let before = half.f.view();
    half.cache.answered(half.id);
    let part = half.f.part(80.0).1;
    half.f.place(half.assembly, 4, part, 90.0);
    let after = half.f.view();
    assert!(matches!(
        half.cache.built_now(&after, half.assembly),
        Soon::Building
    ));
    assert!(half.wire.sent.lock().unwrap().is_empty());

    half.cache.stop(half.assembly);

    assert_eq!(half.wire.restarts.load(Ordering::SeqCst), 0);
    half.assert_nothing_taken();
    assert!(matches!(
        half.cache.built_now(&before, half.assembly),
        Soon::Failed
    ));
    assert_eq!(
        serve(&half.f, &half.wire, &mut half.replica, &half.cache),
        1
    );
    let Soon::Built(Ok(model)) = half.cache.built_now(&after, half.assembly) else {
        panic!("the newer assembly must land");
    };
    assert_eq!(model.occurrences.len(), 4);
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
fn an_assembly_left_while_the_replica_builds_around_the_part_edited_in_it_keeps_nothing() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (inner, outer) = (f.assembly(), f.assembly());
    f.place(inner, 1, part, 0.0);
    f.place(inner, 2, part, 3.0);
    f.place(outer, 11, inner, 0.0);
    let extrude = uuid::Uuid::from_u128(2);
    f.open_depth_draft(part, extrude, 2.0);
    let way = [11, 1].map(uuid::Uuid::from_u128);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    let ask = |view: &Arc<project::ProjectView>| {
        let (tracked, _) = project::TrackedProjectView::new(Arc::clone(view));
        cache.hosting_tracked(&tracked, outer, &way, part).unwrap()
    };
    let _ = ask(&f.view());
    f.type_depth(part, extrude, 3.0);
    let view = f.view();
    assert!(!ask(&view).1, "the last build stands in");

    cache.release_hosting(outer, &way, inner);
    assert!(cache.idle());
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert!(cache.hosted(outer, &way, part).is_none());

    // Back in on the same state while the replica still builds it.
    let _ = ask(&view);
    f.type_depth(part, extrude, 4.0);
    let view = f.view();
    assert!(!ask(&view).1);
    cache.release_hosting(outer, &way, inner);
    let _ = ask(&view);
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert!(ask(&view).1, "it takes that build");
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 0, "built once");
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

/// The bytes the builds of a point visited before count, with `data` built in a replica when `away`,
/// and what the source mesh of `part` takes there.
fn counted(
    f: &Fixture,
    [data, part]: [project::DataId; 2],
    [first, second]: [usize; 2],
    away: bool,
) -> (usize, usize) {
    let bound = Arc::new(Copies::new(usize::MAX, usize::MAX));
    let wire = Arc::new(Wire {
        first_away: away,
        ..Wire::default()
    });
    let cache = if away {
        ModelCache::remote(modules::kinds(), wire.clone())
    } else {
        ModelCache::new(modules::kinds())
    };
    let cache = Arc::new(cache.sharing(Arc::clone(&bound)));
    let mut replica = Replica::new(modules::kinds());
    for point in [first, second] {
        let copy = f.copy_at(point);
        let _ = cache.shown_ready(&copy, data);
        serve(f, &wire, &mut replica, &cache);
    }
    let bytes = bound.held().bytes;
    let part = cache.built(&f.copy_at(first), part).unwrap();
    let source = cache.attached::<model_mesh::mesh_cache::MeshCache>();
    (bytes, source.source(&part).size())
}

#[test]
fn the_source_meshes_a_page_makes_count_once_among_the_builds_of_copies() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let [once, twice, outer] = [(); 3].map(|()| f.assembly());
    f.place(once, 1, part, 0.0);
    f.place(twice, 1, part, 0.0);
    f.place(twice, 2, part, 5.0);
    f.place(outer, 1, twice, 0.0);
    let first = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let points = [first, f.project().log_len() - 1];

    let counts = [once, twice, outer].map(|data| {
        let [(here, _), (away, size)] =
            [false, true].map(|away| counted(&f, [data, part], points, away));
        (away - here, size)
    });

    let (one, size) = counts[0];
    assert!(
        (size / 2..=size * 2).contains(&one),
        "{one} estimated for {size}"
    );
    assert_eq!(counts[1].0, one, "both places show the same source mesh");
    assert_eq!(
        counts[2].0, one,
        "an assembly placed takes the one of its part"
    );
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
fn stopping_history_behind_a_live_build_keeps_every_live_step() {
    let mut f = Fixture::new();
    let first = f.part(0.0).1;
    let second = f.part(5.0).1;
    let (wire, cache) = remote();
    assert_eq!(bodies(&cache, &f, first), 1);
    assert_eq!(bodies(&cache, &f, second), 1);
    f.cube(first, 3.0, 3);
    f.cube(second, 8.0, 3);
    let earlier = f.copy_at(f.project().log_len() - 1);
    assert_eq!(bodies(&cache, &f, first), 1);
    cache.walking(waiting(&wire), Some(walked(&f, first, 4)));
    assert!(cache.progress(&f.view(), first).is_some());
    assert!(cache.progress(&earlier, first).is_none());
    let _ = cache.shown_ready(&earlier, second).unwrap();
    assert!(cache.progress(&earlier, second).is_some());

    cache.stop_shown(&earlier, second);

    assert!(matches!(
        cache.shown_now(&earlier, second),
        Some(Soon::Failed)
    ));
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    assert_eq!(bodies(&cache, &f, first), 2);
    assert!(!cache.building(second));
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

fn table_with_an_overridden_leg() -> (Fixture, project::DataId, project::DataId) {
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
    (f, leg, table)
}

fn gap(mm: f64) -> AssemblyTransaction {
    AssemblyTransaction::SetParameter(Parameter::new("gap", format!("{mm} mm")))
}

#[test]
fn cancelling_both_previews_restarts_the_replica_once_and_resends_neither() {
    let (mut f, leg, table) = table_with_an_overridden_leg();
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(1),
    };
    let (wire, cache) = remote();
    let _ = cache.placed_ready(&f.view(), leg, placed).unwrap();
    let _ = cache.shown_ready(&f.view(), leg).unwrap();
    f.open_depth_draft(leg, Uuid::from_u128(2), 3.0);
    let _ = cache.shown_ready(&f.view(), leg).unwrap();
    let _ = cache.placed_ready(&f.view(), leg, placed).unwrap();
    assert_eq!(wire.sent.lock().unwrap().len(), 2);

    cache.drop_shown(leg);

    assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
    assert!(wire.sent.lock().unwrap().is_empty());
    assert!(cache.idle());
}

#[test]
fn the_foreground_override_has_its_own_progress_and_failure_notice() {
    let (f, leg, table) = table_with_an_overridden_leg();
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(1),
    };
    let (wire, cache) = remote();
    let view = f.view();
    let _ = cache.shown_ready(&view, leg).unwrap();
    let _ = cache.placed_ready(&view, leg, placed).unwrap();
    let request = waiting(&wire);
    assert!(cache.progress(&view, leg).is_none());
    assert!(cache.progress_at(&view, leg, Some(placed)).is_some());

    wire.restart();
    assert!(cache.land(request, None));

    assert!(!cache.take_failure(&view, leg));
    assert!(cache.take_failure_at(&view, leg, Some(placed)));
    assert!(!cache.take_failure_at(&view, leg, Some(placed)));
    assert!(cache.progress_at(&view, leg, Some(placed)).is_none());
}

#[test]
fn a_stopped_build_in_place_builds_again_once_the_overrides_of_its_instance_change() {
    let (mut f, leg, table) = table_with_an_overridden_leg();
    let placed = model_cache::Placed {
        host: table,
        instance: Uuid::from_u128(1),
    };
    let (wire, cache) = remote();
    let _ = cache.shown_ready(&f.view(), leg).unwrap();
    let _ = cache.placed_ready(&f.view(), leg, placed).unwrap();
    let _ = waiting(&wire);
    // It meshes, so it walks no step.
    cache.stop(leg);
    assert!(cache.take_failure_at(&f.view(), leg, Some(placed)));
    let _ = cache.placed_ready(&f.view(), leg, placed).unwrap();
    assert!(wire.sent.lock().unwrap().is_empty());

    let assembly = f.view();
    let assembly = assembly.open_data_by_id::<AssemblyModule>(table).unwrap();
    let instance = assembly.persistent.instance(placed.instance).unwrap();
    let mut overrides = instance.overrides.clone();
    for depth in overrides.values_mut() {
        *depth = Expression::new("20 mm", Units::default());
    }
    f.change(
        table,
        AssemblyTransaction::EditInstance {
            id: placed.instance,
            change: InstanceChange::SetOverrides(overrides),
        },
    );
    let _ = cache.placed_ready(&f.view(), leg, placed).unwrap();
    let _ = waiting(&wire);
    serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache);
    let shown = cache.placed_ready(&f.view(), leg, placed).unwrap();
    assert!((common::max_z(&shown.model().shape) - 20.0).abs() < 1e-6);
}

/// The model the picks of an open draft read, as the only request of a replica that walks a step
/// of it, for the part alone and for one with the overrides of its instance.
fn picks_of_a_draft(
    check: impl Fn(Fixture, &Wire, &Arc<ModelCache>, project::DataId, Option<model_cache::Placed>),
) {
    for overridden in [false, true] {
        let (mut f, leg, table) = table_with_an_overridden_leg();
        let placed = overridden.then_some(model_cache::Placed {
            host: table,
            instance: Uuid::from_u128(1),
        });
        let (wire, cache) = remote();
        let mut replica = Replica::new(modules::kinds());
        let _ = cache.shown_ready(&f.view(), leg).unwrap();
        show(&cache, &f, leg, placed);
        serve(&f, &wire, &mut replica, &cache);
        f.open_depth_draft(leg, Uuid::from_u128(2), 3.0);
        show(&cache, &f, leg, placed);
        serve(&f, &wire, &mut replica, &cache);
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        let before = cache.before_draft_placed_tracked(&tracked, leg, placed);
        assert!(before.is_none());
        cache.walking(waiting(&wire), Some(walked(&f, leg, 1)));
        check(f, &wire, &cache, leg, placed);
    }
}

fn show(
    cache: &Arc<ModelCache>,
    f: &Fixture,
    part: project::DataId,
    placed: Option<model_cache::Placed>,
) -> model_cache::Shown {
    let shown = match placed {
        Some(placed) => cache.placed_ready(&f.view(), part, placed),
        None => cache.shown_ready(&f.view(), part),
    };
    shown.unwrap()
}

#[test]
fn cancelling_a_draft_ends_the_model_its_picks_read() {
    picks_of_a_draft(|_, wire, cache, leg, placed| {
        cache.drop_shown(leg);

        assert!(cache.idle(), "{placed:?}");
        assert_eq!(wire.restarts.load(Ordering::SeqCst), 1);
        assert!(wire.sent.lock().unwrap().is_empty());
    });
}

#[test]
fn a_stop_behind_the_model_picks_read_names_and_leaves_out_none_of_its_steps() {
    picks_of_a_draft(|mut f, wire, cache, leg, placed| {
        f.type_depth(leg, Uuid::from_u128(2), 5.0);
        show(cache, &f, leg, placed);
        let progress = cache.progress_at(&f.view(), leg, placed).unwrap();
        assert_eq!(progress.step, None, "{placed:?}");

        cache.stop(leg);

        assert_eq!(
            serve(&f, wire, &mut Replica::new(modules::kinds()), cache),
            1
        );
        let model = show(cache, &f, leg, placed);
        assert!(model.model().errors.is_empty(), "{placed:?}");
        let [body] = &model.model().bodies[..] else {
            panic!("the leg is one body");
        };
        let (_, high) = body.shape.bounding_box().expect("the leg has a size");
        assert!((high[2] - 5.0).abs() < 1e-6, "{placed:?}: {high:?}");
    });
}

#[test]
fn an_overridden_instance_reading_an_assembly_parameter_lands_and_holds_until_it_changes() {
    let (mut f, _, table) = table_with_an_overridden_leg();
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
            .hosting_tracked(&tracked, table, &[uuid::Uuid::from_u128(1)], leg)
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

#[test]
fn a_replica_leaves_out_a_part_edited_in_place_inside_a_placed_assembly_and_shows_its_draft() {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let (table, room) = (f.assembly(), f.assembly());
    f.place(table, 1, leg, 0.0);
    f.place(room, 11, table, 0.0);
    f.place(room, 12, table, 5.0);
    let (wire, cache) = remote();
    let way = [11, 1].map(uuid::Uuid::from_u128);
    let hosting = |f: &Fixture| {
        let (tracked, _) = project::TrackedProjectView::new(f.view());
        cache.hosting_tracked(&tracked, room, &way, leg)
    };
    let _ = hosting(&f);
    f.open_depth_draft(leg, uuid::Uuid::from_u128(2), 4.0);
    let _ = hosting(&f);
    assert_eq!(
        serve(&f, &wire, &mut Replica::new(modules::kinds()), &cache),
        1
    );
    let (shown, settled) = hosting(&f).unwrap();
    assert!(settled);
    let model = shown.model();
    let legs: Vec<(bool, f64)> = (model.occurrences.iter())
        .flat_map(modeling_module::occurrence::Occurrence::leaves)
        .map(|leaf| {
            let (min, max) = leaf.occurrence().source.shape.bounding_box().unwrap();
            (leaf.shown, (max[2] - min[2]).round())
        })
        .collect();
    assert_eq!(legs, [(false, 4.0), (true, 4.0)]);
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

#[test]
fn a_parts_list_waits_for_the_replica_instead_of_counting_an_old_build() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let inner = f.assembly();
    f.place(inner, 1, part, 0.0);
    let assembly = f.assembly();
    f.place(assembly, 1, inner, 0.0);
    let (wire, cache) = remote();
    let mut replica = Replica::new(modules::kinds());
    assert_eq!(
        cache.parts_list(&f.view(), assembly),
        Err(model_cache::PartsListError::Building)
    );
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(
        cache.parts_list(&f.view(), assembly).unwrap()[0].quantity,
        1
    );
    f.place(inner, 2, part, 3.0);
    assert_eq!(
        cache.parts_list(&f.view(), assembly),
        Err(model_cache::PartsListError::Building)
    );
    f.place(inner, 3, part, 6.0);
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(
        cache.parts_list(&f.view(), assembly),
        Err(model_cache::PartsListError::Building)
    );
    assert_eq!(serve(&f, &wire, &mut replica, &cache), 1);
    assert_eq!(
        cache.parts_list(&f.view(), assembly).unwrap()[0].quantity,
        3
    );
}
