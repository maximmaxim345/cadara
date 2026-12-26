//! A page a replica sends only what it lacks shows exactly what one sent everything shows, and
//! what a cache building where asked does.

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange, InstanceTarget};
use assembly_module::build::BuiltAssembly;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointChange, JointKind, Snap};
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::AssemblyModule;
use model_cache::{Kind, KindBuild, ModelCache, PartKind, Remote, Replica, Shown, SourceError};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::RichMesh;
use modeling_module::body::BodyId;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::Reader;
use occara::shape::Shape;
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use uuid::Uuid;

mod common;
use common::Fixture;

/// Holds the requests it is given until the test serves them.
#[derive(Debug, Default)]
struct Wire {
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
    restarts: AtomicUsize,
}

impl Remote for Wire {
    fn send(&self, id: u64, request: Vec<u8>) {
        self.sent.lock().unwrap().push((id, request));
    }

    fn read(&self, _id: u64, _file: &[u8], _to_store: bool) {}

    fn drop_read(&self, _id: u64) {}

    fn compare(&self, _id: u64, _request: Vec<u8>) {}

    fn draw(&self, _id: u64, _request: Vec<u8>) {}

    fn forget(&self, _id: u64) {}

    fn restart(&self) {
        self.sent.lock().unwrap().clear();
        self.restarts.fetch_add(1, Ordering::SeqCst);
    }

    fn first_away(&self) -> bool {
        true
    }
}

/// A page and the replica that builds for it.
struct Page {
    wire: Arc<Wire>,
    cache: Arc<ModelCache>,
    replica: Replica,
}

impl Page {
    fn new() -> Self {
        let wire = Arc::new(Wire::default());
        Self {
            cache: Arc::new(ModelCache::remote(modules::kinds(), wire.clone())),
            wire,
            replica: Replica::new(modules::kinds()),
        }
    }

    /// The replies to `request`.
    fn replies(&mut self, f: &Fixture, request: &[u8]) -> Vec<Vec<u8>> {
        let mut replies = Vec::new();
        let mut reply = |reply| replies.push(reply);
        let served = self.replica.serve(request, f.registry(), &mut reply);
        served.unwrap();
        replies
    }

    fn ask(&self, f: &Fixture, data: DataId) {
        let _ = self.cache.shown_ready(&f.view(), data);
    }

    /// Lands the replies to every request sent, and returns how many bytes they took.
    fn land(&mut self, f: &Fixture) -> usize {
        let mut bytes = 0;
        loop {
            let sent = std::mem::take(&mut *self.wire.sent.lock().unwrap());
            if sent.is_empty() {
                return bytes;
            }
            for (id, request) in sent {
                for reply in self.replies(f, &request) {
                    bytes += reply.len();
                    assert!(self.cache.land(id, Some(&reply)));
                }
            }
        }
    }

    /// Shows `data` as it is now, and returns how many bytes the replies took.
    fn show(&mut self, f: &Fixture, data: DataId) -> usize {
        self.ask(f, data);
        let bytes = self.land(f);
        assert!(self.cache.shown_landed(&f.view(), data));
        bytes
    }

    fn picture(&self, f: &Fixture, data: DataId) -> Picture {
        Picture::of(
            &self.cache,
            &self.cache.shown_ready(&f.view(), data).unwrap(),
        )
    }
}

/// All a view reads of a shown model and its mesh, but the ids made anew with each mesh.
#[derive(Debug, PartialEq)]
struct Picture {
    mesh: RichMesh,
    sources: Vec<Vec<[f64; 3]>>,
    names: Vec<String>,
    bounds: Option<([f64; 3], [f64; 3])>,
    placed: Vec<(Uuid, nalgebra::Isometry3<f64>, bool, bool)>,
    /// What the assembly found out about its instances and joints.
    found: String,
    freedoms: Vec<Freedom>,
}

impl Picture {
    fn of(cache: &ModelCache, shown: &Shown) -> Self {
        let model = shown.model();
        let mesh = cache
            .attached::<MeshCache>()
            .mesh(&SharedModel(Arc::clone(model), true));
        let mut mesh = (*mesh).clone();
        mesh.model = None;
        mesh.mesh.id = Uuid::nil();
        let mut sources = Vec::new();
        for piece in &mut mesh.pieces {
            for part in &mut piece.parts {
                sources.push(part.mesh.take().unwrap().nodes().to_vec());
                part.source = Uuid::nil();
                part.key = 0;
            }
            piece.key = 0;
        }
        let built = shown.output::<BuiltAssembly>().unwrap();
        let found = format!(
            "{:?}",
            (
                &built.instance_errors,
                &built.override_failures,
                &built.joint_errors,
                &built.joint_warnings,
                &built.input_errors,
                &built.joint_moves,
                &built.seated,
            )
        );
        let ids = model.occurrences.iter().map(|o| o.id);
        Self {
            found,
            freedoms: ids.map(|id| built.freedom(id)).collect(),
            mesh,
            sources,
            names: names(model),
            bounds: model.shape.bounding_box(),
            placed: model
                .occurrences
                .iter()
                .map(|o| (o.id, o.placement, o.grounded, o.shown))
                .collect(),
        }
    }
}

/// The name of each face and edge of `model` with the fingerprints it holds, in shape order.
fn names(model: &BuiltModel) -> Vec<String> {
    let faces = model.shape.faces().map(|f| Shape::from_face(&f));
    let edges = model.shape.edges().map(|e| Shape::from_edge(&e));
    faces
        .chain(edges)
        .map(|sub| format!("{:?}", model.names.live_of(&sub).unwrap()))
        .collect()
}

/// Fails unless `page` shows `data` as a page sent everything does, and as one built here.
fn assert_whole(f: &Fixture, page: &Page, data: DataId) {
    let mut whole = Page::new();
    whole.show(f, data);
    let shown = page.picture(f, data);
    assert!(!shown.mesh.mesh.indices.is_empty());
    assert_eq!(shown, whole.picture(f, data));
    let here = ModelCache::new(modules::kinds());
    let built = here.shown(&f.view(), data).unwrap();
    assert_eq!(shown, Picture::of(&here, &built));
}

const fn placement(x: f64) -> Placement {
    Placement {
        translation: [x, 2.0, -1.0],
        rotation_deg: [20.0, 0.1, 45.0],
    }
}

fn moved(id: u128, x: f64) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(id),
        change: InstanceChange::SetPlacement(placement(x)),
    }
}

/// The face of the cube of `part` in the plane `z`.
fn face(part: &BuiltModel, z: f64) -> SnapGeometry {
    let mut faces = part.shape.faces();
    let face = faces.find(|f| (f.centroid().unwrap().z() - z).abs() < 1e-9);
    let face = Shape::from_face(&face.unwrap());
    SnapGeometry::FaceCenter(TopoRef {
        name: part.names.name_of(&face).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&face),
        adjacency: Vec::new(),
    })
}

/// An assembly placing a part twice, one body of another part and an assembly of both, with two
/// more of the part joined, a joint that fails and an instance of a body that is gone.
fn assembly(f: &mut Fixture) -> (DataId, DataId, DataId) {
    let part = f.part(0.0).1;
    let two = f.part(0.0).1;
    f.cube(two, 3.0, 3);
    let inner = f.assembly();
    f.place(inner, 1, part, 0.0);
    f.place(inner, 2, two, 5.0);
    let outer = f.assembly();
    f.place(outer, 1, part, 0.0);
    f.place(outer, 2, part, 10.0);
    f.place(outer, 3, inner, 20.0);
    let here = ModelCache::new(modules::kinds());
    let body = here.built(&f.view(), two).unwrap().bodies[1].id.clone();
    let gone = BodyId {
        step: Uuid::from_u128(99),
        ..body.clone()
    };
    f.change(
        outer,
        AssemblyTransaction::AddInstance(Instance {
            target: InstanceTarget::Body(body),
            ..common::instance(4, two, 40.0)
        }),
    );
    f.place(outer, 5, part, 50.0);
    f.place(outer, 6, part, 60.0);
    f.change(
        outer,
        AssemblyTransaction::AddInstance(Instance {
            target: InstanceTarget::Body(gone),
            ..common::instance(7, two, 70.0)
        }),
    );
    let cube = here.built(&f.view(), part).unwrap();
    for (id, parts) in [(11, [5, 6]), (12, [5, 5])] {
        let snap = |part, z| {
            let at = face(&cube, z);
            Some(Box::new(Snap::new(Uuid::from_u128(part), at, None)))
        };
        let joint = Joint {
            id: Uuid::from_u128(id),
            kind: JointKind::Revolute,
            first: snap(parts[0], 0.0),
            second: snap(parts[1], 1.0),
            ..Joint::default()
        };
        f.change(outer, AssemblyTransaction::AddJoint(joint));
    }
    let built = here.shown(&f.view(), outer).unwrap();
    let built = built.output::<BuiltAssembly>().unwrap();
    assert_eq!(built.instance_errors.len(), 1);
    assert_eq!(built.joint_errors.len(), 1);
    assert_eq!(built.joint_moves.len(), 1);
    (outer, inner, part)
}

/// More than the placements and joints of a few instances take, less than the mesh or shape of a cube.
const PLACEMENTS: usize = 12_000;

#[test]
fn a_page_sent_only_what_changed_shows_what_a_page_sent_everything_shows() {
    let mut f = Fixture::new();
    let (outer, inner, part) = assembly(&mut f);
    let mut page = Page::new();
    let first = page.show(&f, outer);
    assert!(first > 5 * PLACEMENTS, "{first}");
    assert_whole(&f, &page, outer);

    for id in [2, 3, 4] {
        f.change(outer, moved(id, 60.0));
        let bytes = page.show(&f, outer);
        assert!(bytes < PLACEMENTS, "moving {id} took {bytes}");
        assert_whole(&f, &page, outer);
    }

    let dragged = Instance {
        placement: placement(90.0),
        ..common::instance(2, part, 0.0)
    };
    let drag = SessionChange::Drag(vec![DraftItem::Instance(dragged)]);
    f.session::<AssemblyModule>(outer, drag);
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "a drag took {bytes}");
    assert_whole(&f, &page, outer);
    f.session::<AssemblyModule>(outer, SessionChange::Drag(Vec::new()));

    for hidden in ["hidden", "shown again"] {
        for id in [1, 3] {
            f.session::<AssemblyModule>(outer, SessionChange::ToggleHidden(Uuid::from_u128(id)));
            let bytes = page.show(&f, outer);
            assert!(bytes < PLACEMENTS, "{id} {hidden} took {bytes}");
            assert_whole(&f, &page, outer);
        }
    }

    let turned = AssemblyTransaction::EditJoint {
        id: Uuid::from_u128(11),
        change: JointChange::SetAngle(30.0),
    };
    f.change(outer, turned);
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "turning a joint took {bytes}");
    assert_whole(&f, &page, outer);

    f.change(inner, moved(2, 7.0));
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "a move inside took {bytes}");
    assert_whole(&f, &page, outer);

    f.cube(part, 6.0, 5);
    let bytes = page.show(&f, outer);
    assert!(bytes > PLACEMENTS, "an edited part took {bytes}");
    assert_whole(&f, &page, outer);
    f.change(outer, moved(1, 5.0));
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "moving an edited part took {bytes}");
    assert_whole(&f, &page, outer);
}

#[test]
fn an_assembly_with_every_instance_hidden_shows_nothing_and_comes_back() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    let mut page = Page::new();
    for id in [1, 2] {
        f.place(assembly, id, part, 0.0);
    }
    let toggle = |f: &mut Fixture| {
        for id in [1, 2] {
            f.session::<AssemblyModule>(assembly, SessionChange::ToggleHidden(Uuid::from_u128(id)));
        }
    };
    toggle(&mut f);

    page.show(&f, assembly);

    let shown = page.picture(&f, assembly);
    assert!(shown.mesh.mesh.indices.is_empty());
    assert_eq!(shown.bounds, None);
    let here = ModelCache::new(modules::kinds());
    let built = here.shown(&f.view(), assembly).unwrap();
    assert_eq!(shown, Picture::of(&here, &built));
    toggle(&mut f);
    let bytes = page.show(&f, assembly);
    assert!(bytes < PLACEMENTS, "{bytes}");
    assert_whole(&f, &page, assembly);
}

#[test]
fn what_the_page_let_go_is_sent_again() {
    let mut f = Fixture::new();
    let (outer, ..) = assembly(&mut f);
    let mut page = Page::new();
    let first = page.show(&f, outer);

    page.cache.retain(&Fixture::new().view());

    let again = page.show(&f, outer);
    assert!(again > first / 2, "{again} of {first}");
    assert_whole(&f, &page, outer);
    f.change(outer, moved(2, 60.0));
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "{bytes}");
    assert_whole(&f, &page, outer);
}

#[test]
fn a_model_the_page_lets_go_while_its_request_runs_still_lands() {
    let mut f = Fixture::new();
    let (outer, ..) = assembly(&mut f);
    let mut page = Page::new();
    page.show(&f, outer);
    f.change(outer, moved(2, 60.0));
    page.ask(&f, outer);

    page.cache.retain(&Fixture::new().view());

    let bytes = page.land(&f);
    assert!(bytes < PLACEMENTS, "{bytes}");
    assert_eq!(page.wire.restarts.load(Ordering::SeqCst), 0);
    assert!(page.cache.shown_landed(&f.view(), outer));
    assert_whole(&f, &page, outer);
}

#[test]
fn a_new_replica_sends_the_page_what_the_one_before_had_sent() {
    let mut f = Fixture::new();
    let (outer, _, part) = assembly(&mut f);
    let mut page = Page::new();
    let first = page.show(&f, outer);

    // The replica dies while it serves a move, so the page asks a new one for the next.
    f.change(outer, moved(2, 60.0));
    page.ask(&f, outer);
    let (id, _) = page.wire.sent.lock().unwrap().pop().unwrap();
    page.replica = Replica::new(modules::kinds());
    assert!(page.cache.land(id, None));
    f.change(outer, moved(2, 70.0));
    let bytes = page.show(&f, outer);
    assert!(bytes > first / 2, "{bytes} of {first}");
    assert_whole(&f, &page, outer);

    f.change(outer, moved(2, 80.0));
    let bytes = page.show(&f, outer);
    assert!(bytes < PLACEMENTS, "{bytes}");
    assert_whole(&f, &page, outer);

    // One that dies on another request gets the one waiting behind it again.
    f.cube(part, 6.0, 5);
    page.ask(&f, part);
    page.ask(&f, outer);
    let (id, _) = page.wire.sent.lock().unwrap().remove(0);
    page.wire.restart();
    page.replica = Replica::new(modules::kinds());
    assert!(page.cache.land(id, None));
    page.show(&f, outer);
    assert_whole(&f, &page, outer);
}

/// Lands the reply to the request sent first of those waiting, which may send the next at once.
fn land_one(page: &mut Page, f: &Fixture) {
    let (id, request) = page.wire.sent.lock().unwrap().remove(0);
    for reply in page.replies(f, &request) {
        assert!(page.cache.land(id, Some(&reply)));
    }
}

/// Moves an instance of each of `assemblies` 30 times, always asking for the next view before the
/// reply to the last request lands, and returns how many of the models shown until step 15 live.
fn live_after_a_drag(f: &mut Fixture, assemblies: &[DataId]) -> usize {
    let mut page = Page::new();
    let mut early: Vec<Weak<BuiltModel>> = Vec::new();
    for &data in assemblies {
        page.ask(f, data);
    }
    for step in 0..30 {
        for &data in assemblies {
            f.change(data, moved(1, 60.0 + f64::from(step)));
        }
        for &data in assemblies {
            page.ask(f, data);
        }
        for &data in assemblies {
            land_one(&mut page, f);
            let shown = page.cache.shown_ready(&f.view(), data).unwrap();
            if step < 15 {
                early.push(Arc::downgrade(shown.model()));
            }
        }
        assert_eq!(page.wire.sent.lock().unwrap().len(), assemblies.len());
    }
    assert_eq!(early.len(), 15 * assemblies.len());
    early
        .iter()
        .filter(|model| model.strong_count() > 0)
        .count()
}

#[test]
fn a_drag_that_never_pauses_lets_the_models_of_its_first_steps_go() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);

    assert_eq!(live_after_a_drag(&mut f, &[assembly]), 0);
}

#[test]
fn two_requests_that_always_overlap_let_the_models_of_their_first_steps_go() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assemblies = [f.assembly(), f.assembly()];
    for assembly in assemblies {
        f.place(assembly, 1, part, 0.0);
    }

    assert_eq!(live_after_a_drag(&mut f, &assemblies), 0);
}

#[test]
fn two_assemblies_asked_for_at_once_share_the_part_both_place() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assemblies = [f.assembly(), f.assembly()];
    for assembly in assemblies {
        f.place(assembly, 1, part, 0.0);
    }
    let mut page = Page::new();
    for data in assemblies {
        page.ask(&f, data);
    }
    assert_eq!(page.wire.sent.lock().unwrap().len(), 2);

    page.land(&f);

    let placed = assemblies.map(|data| {
        let shown = page.cache.shown_ready(&f.view(), data).unwrap();
        Arc::clone(&shown.model().occurrences[0].source)
    });
    assert!(Arc::ptr_eq(&placed[0], &placed[1]));
    for data in assemblies {
        assert_whole(&f, &page, data);
    }
}

#[test]
fn a_move_is_one_message_and_an_edit_counts_only_the_parts_the_page_lacks() {
    let mut f = Fixture::new();
    let assembly = f.assembly();
    let parts = [0.0, 1.0, 2.0].map(|x| f.part(x).1);
    for (id, part) in (1..).zip(parts) {
        f.place(assembly, id, part, 0.0);
    }
    let mut page = Page::new();
    // The numbers the notice showed while the replies came in.
    let mut show = |f: &Fixture| {
        page.ask(f, assembly);
        let (id, request) = page.wire.sent.lock().unwrap().pop().unwrap();
        let replies = page.replies(f, &request);
        let mut shown = Vec::new();
        for reply in replies {
            assert!(page.cache.land(id, Some(&reply)));
            let progress = page.cache.progress(&f.view(), assembly);
            shown.push(progress.and_then(|progress| progress.taken));
        }
        assert!(page.cache.shown_landed(&f.view(), assembly));
        shown
    };

    assert_eq!(show(&f), [Some((1, 3)), Some((2, 3)), Some((3, 3)), None]);
    f.change(assembly, moved(2, 60.0));
    assert_eq!(show(&f), [None]);
    f.cube(parts[0], 6.0, 5);
    f.cube(parts[2], 6.0, 5);
    assert_eq!(show(&f), [Some((1, 2)), Some((2, 2)), None]);
    f.cube(parts[1], 6.0, 5);
    assert_eq!(show(&f), [None, None]);
}

#[test]
fn an_answer_that_stops_between_two_messages_is_taken_from_its_start_again() {
    let mut f = Fixture::new();
    let (outer, _, part) = assembly(&mut f);
    let mut page = Page::new();
    page.show(&f, outer);
    f.cube(part, 6.0, 5);
    page.ask(&f, outer);
    let (id, request) = page.wire.sent.lock().unwrap().pop().unwrap();
    let replies = page.replies(&f, &request);
    assert!(replies.len() > 1);
    assert!(page.cache.land(id, Some(&replies[0])));

    page.cache.answered(id);
    page.replica = Replica::new(modules::kinds());
    page.cache.replica_died();

    page.land(&f);
    assert!(page.cache.shown_landed(&f.view(), outer));
    assert_whole(&f, &page, outer);
}

/// Builds parts like [`PartKind`] and notes the models the page reads from an answer.
#[derive(Debug, Default)]
struct Watched(Arc<Mutex<Vec<Weak<BuiltModel>>>>);

impl Kind for Watched {
    fn module(&self) -> ModuleId {
        PartKind.module()
    }

    fn build(&self, build: &KindBuild<'_>) -> Result<Shown, SourceError> {
        PartKind.build(build)
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        PartKind.plain_session(view, data)
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        PartKind.same_session(built, view, data)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        PartKind.read(view, data, session);
    }

    fn empty(&self) -> Shown {
        PartKind.empty()
    }

    fn read_written(&self, written: serde_json::Value, reader: &Reader) -> Option<Shown> {
        let shown = PartKind.read_written(written, reader)?;
        self.0.lock().unwrap().push(Arc::downgrade(shown.model()));
        Some(shown)
    }
}

/// How many parts live after two of three landed and the build of their assembly was stopped.
fn live_after_a_stop(answered: bool) -> usize {
    let mut f = Fixture::new();
    let assembly = f.assembly();
    for (id, x) in (1..).zip([0.0, 1.0, 2.0]) {
        let part = f.part(x).1;
        f.place(assembly, id, part, 0.0);
    }
    let landed = Watched::default();
    let live = Arc::clone(&landed.0);
    let mut page = Page::new();
    let kinds = modules::kinds().with(landed);
    page.cache = Arc::new(ModelCache::remote(kinds, page.wire.clone()));
    page.ask(&f, assembly);
    let (id, request) = page.wire.sent.lock().unwrap().pop().unwrap();
    for reply in &page.replies(&f, &request)[..2] {
        assert!(page.cache.land(id, Some(reply)));
    }
    let live = || {
        live.lock()
            .unwrap()
            .iter()
            .filter(|m| m.strong_count() > 0)
            .count()
    };
    assert_eq!(live(), 2);
    if answered {
        page.cache.answered(id);
    }

    page.cache.stop(assembly);

    assert!(!page.cache.building(assembly));
    live()
}

#[test]
fn a_stop_lets_the_parts_that_landed_go() {
    assert_eq!(live_after_a_stop(true), 0);
    assert_eq!(live_after_a_stop(false), 0);
}
