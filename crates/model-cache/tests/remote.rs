use model_cache::{ModelCache, Remote, Replica, Soon};
use modeling_module::persistent_data::BuiltModel;
use occara::shape::Shape;
use std::sync::{Arc, Mutex};

mod common;
use common::Fixture;

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.sent.lock().unwrap().push((id, request));
    }
}

fn remote() -> (Arc<Wire>, Arc<ModelCache>) {
    let wire = Arc::new(Wire::default());
    let cache = Arc::new(ModelCache::remote(wire.clone()));
    (wire, cache)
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
    let mut replica = Replica::new(|_| {});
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

    serve(&f, &wire, &mut Replica::new(|_| {}), &cache);

    let landed = cache.shown_ready(&view, part).unwrap();
    let here = ModelCache::new().shown(&view, part).unwrap();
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

    serve(&f, &wire, &mut Replica::new(|_| {}), &cache);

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
    assert_eq!(serve(&f, &wire, &mut Replica::new(|_| {}), &cache), 1);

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
    let mut replica = Replica::new(|_| {});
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
    serve(&f, &wire, &mut Replica::new(|_| {}), &cache);
    assert_eq!(bodies(&cache, &f, part), 3);
}
