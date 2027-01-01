//! A document copied into another project holds all the original does, on its own from then on
//! (`docs/specs/copy-to-project.md`).

#[path = "common/assemblies.rs"]
mod assemblies;
#[path = "common/peers.rs"]
mod peers;

use annotations::AnnotationsModule;
use assembly_module::assembly::{AssemblyTransaction, InlinePart};
use assembly_module::AssemblyModule;
use drawing_module::{
    Direction, DrawingModule, DrawingTransaction, Finite, Paper, Part, PartNumber, PartsTable,
    Scale, Sheet, Shows, View,
};
use model_cache::ModelCache;
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::{
    DistanceAxis, Plane, SketchChange, SketchConstraint, SketchPlane,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use modules::{Copied, CopyDocumentError};
use peers::{bracket_of, depth, plain_rectangle, sketch_edit, EXTRUDE, SKETCH};
use project::{
    Access, BranchId, ChangeBuilder, DataId, DocumentId, ModuleRegistry, PlanDocumentsError,
    Project, ProjectView, TakeDocumentsError, UserId, WritesState,
};
use render_setup::RenderSetupModule;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

fn baselines() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../cadara/tests/data/baselines")
}

fn open(name: &str, reg: &ModuleRegistry) -> Project {
    let bytes = std::fs::read(baselines().join(name).with_extension("cadara")).unwrap();
    let archive = storage::files::unarchive_project(&bytes).unwrap();
    let mut project = Project::from_bytes(&archive.project_file, reg).unwrap();
    for (id, bytes) in archive.attachments {
        project.insert_attachment(id, bytes).unwrap();
    }
    project
}

fn view(project: &Project, reg: &ModuleRegistry) -> Arc<ProjectView> {
    Arc::new(project.create_view(reg).unwrap())
}

/// A copy of a project that was given all its files.
fn copy_document(
    source: &ProjectView,
    document: DocumentId,
    target: &mut Project,
    reg: &ModuleRegistry,
) -> Result<Copied, CopyDocumentError> {
    modules::copy_document(source, document, |_| true, target, reg)
}

fn named(view: &ProjectView, name: &str) -> DocumentId {
    let mut documents = view.documents();
    let found = documents.find(|document| document.name() == name);
    found.unwrap_or_else(|| panic!("no document {name}")).id
}

fn primary(view: &ProjectView, document: DocumentId) -> DataId {
    view.open_document(document).unwrap().primary()
}

/// The saved state of `data` as JSON, of every module a copy takes.
fn state(view: &ProjectView, data: DataId) -> Value {
    fn of<M: module::Module>(view: &ProjectView, data: DataId) -> Option<Value> {
        let data = view.open_data_by_id::<M>(data)?;
        Some(serde_json::to_value(data.persistent).unwrap())
    }
    of::<ModelingModule>(view, data)
        .or_else(|| of::<AssemblyModule>(view, data))
        .or_else(|| of::<DrawingModule>(view, data))
        .or_else(|| of::<RenderSetupModule>(view, data))
        .expect("a data of a known module")
}

/// The [`state`] a copy takes of `data`: without what was deleted, and a sketch that edits made
/// apart met in as it is solved.
fn taken(view: &ProjectView, data: DataId) -> Value {
    fn of<M: WritesState>(view: &ProjectView, data: DataId) -> Option<Value> {
        let mut state = view.open_data_by_id::<M>(data)?.persistent.clone();
        let document = view.open_document(view.owner_of(data)?)?;
        let own: Vec<DataId> = document.data().to_vec();
        M::settle(&mut state, &own).unwrap();
        Some(serde_json::to_value(state).unwrap())
    }
    of::<ModelingModule>(view, data)
        .or_else(|| of::<AssemblyModule>(view, data))
        .or_else(|| of::<DrawingModule>(view, data))
        .or_else(|| of::<RenderSetupModule>(view, data))
        .expect("a data of a module that writes its state")
}

/// `state` with each copied id as the one it was copied from.
fn with_ids_of_original(state: &Value, copied: &Copied) -> Value {
    let mut text = state.to_string();
    for (from, to) in &copied.data {
        text = text.replace(&to.uuid().to_string(), &from.uuid().to_string());
    }
    serde_json::from_str(&text).unwrap()
}

/// The triangles `data` builds to.
fn built(view: &Arc<ProjectView>, data: DataId) -> String {
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(view, data).expect("the document builds");
    let mesh = cache
        .attached::<MeshCache>()
        .mesh(&SharedModel(Arc::clone(shown.model()), true));
    assert!(!mesh.mesh.indices.is_empty());
    format!("{:?} {:?}", mesh.mesh.vertices, mesh.mesh.indices)
}

/// Writes `args` to the part `data` as its tab does.
fn edit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    args: impl IntoIterator<Item = ModelingTransaction>,
) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    for args in part.persistent.settled(args.into_iter().collect()) {
        part.apply_persistent(args, &mut cb);
    }
    project.apply_changes_in(cb, data, reg).unwrap();
}

/// Copies every document of each baseline of one eighth of them into an empty project, and
/// compares what both hold.
fn every_baseline_copies(eighth: usize) {
    let reg = modules::registry();
    let mut names: Vec<String> = std::fs::read_dir(baselines())
        .unwrap()
        .filter_map(|entry| Some(entry.unwrap().file_name().to_str()?.to_owned()))
        .filter_map(|name| Some(name.strip_suffix(".cadara")?.to_owned()))
        .collect();
    names.sort();
    assert!(names.len() > 40);
    for name in names.iter().skip(eighth).step_by(8) {
        let source = open(name, &reg);
        let from = view(&source, &reg);
        for document in from.documents() {
            let mut target = Project::new();
            let what = format!("{} of {name}", document.name());
            let copied = copy_document(&from, document.id, &mut target, &reg)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let to = view(&target, &reg);
            assert_eq!(to.documents().count(), copied.count, "{what}");
            for (original, copy) in &copied.data {
                let after = with_ids_of_original(&state(&to, *copy), &copied);
                assert_eq!(taken(&from, *original), after, "{what}");
            }
            // The log another device gets replays to the same.
            let bytes = target.to_bytes(&reg).unwrap();
            let loaded = Project::from_bytes(&bytes, &reg).unwrap();
            let loaded = view(&loaded, &reg);
            for (_, copy) in &copied.data {
                assert_eq!(state(&loaded, *copy), state(&to, *copy), "{what}");
            }
        }
    }
}

macro_rules! baselines_copy {
    ($($name:ident: $eighth:literal),*) => {
        $(#[test]
        fn $name() {
            every_baseline_copies($eighth);
        })*
    };
}
baselines_copy!(
    baselines_copy_1: 0, baselines_copy_2: 1, baselines_copy_3: 2, baselines_copy_4: 3,
    baselines_copy_5: 4, baselines_copy_6: 5, baselines_copy_7: 6, baselines_copy_8: 7
);

/// Every document of the baseline `name` builds to the same triangles once copied.
fn builds_the_same(name: &str) {
    let reg = modules::registry();
    let source = open(name, &reg);
    let from = view(&source, &reg);
    let builds = |document: &project::DocumentView| {
        let kind = document.kind();
        kind != Some(project::ModuleId::from_module::<DrawingModule>())
    };
    let documents: Vec<_> = from.documents().filter(builds).collect();
    assert!(!documents.is_empty());
    for document in documents {
        let mut target = Project::new();
        let copied = copy_document(&from, document.id, &mut target, &reg).unwrap();
        let to = view(&target, &reg);
        let copy = primary(&to, copied.document);
        assert_eq!(
            built(&from, document.primary()),
            built(&to, copy),
            "{}",
            document.name()
        );
    }
}

#[test]
fn an_assembly_with_its_parts_builds_the_same() {
    builds_the_same("exploded-views");
}

#[test]
fn an_assembly_solved_together_builds_the_same() {
    builds_the_same("four-bar-together");
}

#[test]
fn an_imported_assembly_builds_the_same_from_its_file() {
    builds_the_same("step-assembly");
}

/// A project with a bracket, deepened to 8 mm.
fn bracket(reg: &ModuleRegistry) -> (Project, DocumentId) {
    let mut peer = bracket_of(reg, plain_rectangle());
    peer.commit(reg, depth(8.0));
    let document = view(&peer.project, reg).owner_of(peer.part).unwrap();
    (peer.project, document)
}

fn part(view: &ProjectView, data: DataId) -> PersistentData {
    let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
    data.persistent.clone()
}

#[test]
fn edits_of_one_never_reach_the_other() {
    let reg = modules::registry();
    let (mut source, document) = bracket(&reg);
    let from = view(&source, &reg);
    let original = primary(&from, document);
    let mut target = Project::new();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();
    let copy = primary(&view(&target, &reg), copied.document);
    let made = part(&from, original);

    edit(&mut target, &reg, copy, [depth(20.0)]);
    assert_eq!(part(&view(&source, &reg), original), made);
    assert_ne!(part(&view(&target, &reg), copy), made);

    let edited = part(&view(&target, &reg), copy);
    edit(&mut source, &reg, original, [depth(3.0)]);
    assert_eq!(part(&view(&target, &reg), copy), edited);

    // The tab of the copy starts without anything to undo but its own edit.
    target.undo_in(copy);
    assert_eq!(part(&view(&target, &reg), copy), made);
    assert!(!target.can_undo_in(copy));
}

#[test]
fn copies_made_twice_and_back_are_documents_of_their_own() {
    let reg = modules::registry();
    let (mut source, document) = bracket(&reg);
    let name = view(&source, &reg)
        .open_document(document)
        .unwrap()
        .name()
        .into_owned();
    let mut target = Project::new();
    let from = view(&source, &reg);
    let first = copy_document(&from, document, &mut target, &reg).unwrap();
    let second = copy_document(&from, document, &mut target, &reg).unwrap();
    let to = view(&target, &reg);
    assert_ne!(first.document, second.document);
    assert_eq!(named(&to, &name), first.document);
    assert_eq!(named(&to, &format!("{name} (2)")), second.document);

    let back = copy_document(&to, second.document, &mut source, &reg).unwrap();
    let from = view(&source, &reg);
    assert_ne!(back.document, document);
    assert_eq!(named(&from, &name), document);
    assert_eq!(named(&from, &format!("{name} (2)")), back.document);
    let (original, copy) = (primary(&from, document), primary(&from, back.document));
    assert_eq!(part(&from, original), part(&from, copy));
}

#[test]
fn undo_takes_the_whole_copy_back_and_redo_brings_it_again() {
    let reg = modules::registry();
    let source = open("exploded-views", &reg);
    let from = view(&source, &reg);
    let mut target = Project::new();
    for document in from.documents() {
        let copied = copy_document(&from, document.id, &mut target, &reg).unwrap();
        target.undo();
        assert_eq!(view(&target, &reg).documents().count(), 0);
        target.redo();
        let again = view(&target, &reg);
        assert_eq!(again.documents().count(), copied.count);
        target.undo();
    }
}

#[test]
fn a_drawing_brings_the_models_it_shows() {
    let reg = modules::registry();
    let source = open("drawing", &reg);
    let from = view(&source, &reg);
    let drawings: Vec<_> = from
        .documents()
        .filter(|document| document.open_data_by_type::<DrawingModule>().count() > 0)
        .collect();
    assert!(!drawings.is_empty());
    for drawing in drawings {
        let mut target = Project::new();
        let copied = copy_document(&from, drawing.id, &mut target, &reg).unwrap();
        assert!(copied.count > 1);
        let to = view(&target, &reg);
        let copy = primary(&to, copied.document);
        let sources = to.references(copy);
        assert!(!sources.is_empty());
        for source in sources {
            assert!(
                from.module_of(source).is_none(),
                "a view shows the original"
            );
            built(&to, source);
        }
    }
}

/// Adds a new document `path` of the module `M` to `peer` and writes `all` to it.
fn new_document<M: module::Module>(
    peer: &mut peers::Peer,
    reg: &ModuleRegistry,
    path: &str,
    all: impl IntoIterator<Item = <M::PersistentData as module::DataSection>::Args>,
) -> DocumentId {
    let from = view(&peer.project, reg);
    let mut cb = ChangeBuilder::from(&from);
    let made = from.create_document::<M>(&mut cb, path.try_into().unwrap());
    let (document, primary) = (made.id, made.primary);
    peer.project.apply_changes(cb, reg).unwrap();
    let from = view(&peer.project, reg);
    let mut cb = ChangeBuilder::from(&from);
    let data = from.open_data_by_id::<M>(primary).unwrap();
    for args in all {
        data.apply_persistent(args, &mut cb);
    }
    peer.project.apply_changes(cb, reg).unwrap();
    document
}

#[test]
fn a_drawing_of_a_part_modeled_in_an_assembly_brings_the_assembly() {
    let reg = modules::registry();
    let mut peer = bracket_of(&reg, plain_rectangle());
    let table = assemblies::new_assembly(&mut peer, &reg, "/Table");
    let shown = view(&peer.project, &reg);
    let mut cb = ChangeBuilder::from(&shown);
    let leg =
        assembly_module::new_inline_part(&shown, &mut cb, table, Placement::default()).unwrap();
    peer.project.apply_changes(cb, &reg).unwrap();
    let bracket = part(&view(&peer.project, &reg), peer.part);
    edit(
        &mut peer.project,
        &reg,
        leg,
        ModelingModule::writes(&bracket),
    );
    let paper = Sheet::new("Sheet 1", Paper::A4, Scale::new(1, 1).unwrap());
    let sheet = paper.id;
    let drawing = new_document::<DrawingModule>(
        &mut peer,
        &reg,
        "/Leg drawing",
        [
            DrawingTransaction::AddSheet(paper),
            DrawingTransaction::AddView {
                sheet,
                view: View::new(Shows::Model {
                    source: leg,
                    direction: Direction::Front,
                    at: [Finite::ZERO; 2],
                    explosion: None,
                    left_out: std::collections::BTreeSet::new(),
                }),
            },
        ],
    );

    let from = view(&peer.project, &reg);
    let mut target = Project::new();
    let copied = copy_document(&from, drawing, &mut target, &reg).unwrap();
    assert_eq!(copied.count, 2);
    assert_eq!(from.documents_read_by(drawing).len(), 2);
    let to = view(&target, &reg);
    let shows = to.references(primary(&to, copied.document));
    let table = named(&to, "Table");
    assert_eq!(to.owner_of(shows[0]), Some(table));
    assert_ne!(shows, [primary(&to, table)]);
    assert_eq!(built(&to, shows[0]), built(&from, leg));
}

#[test]
fn a_part_keeps_its_number_in_the_parts_list_of_a_copied_drawing() {
    let reg = modules::registry();
    let mut peer = bracket_of(&reg, plain_rectangle());
    let table = assemblies::new_assembly(&mut peer, &reg, "/Table");
    let placed = assemblies::instance(assemblies::LEG, peer.part, "", 0.0);
    let place = AssemblyTransaction::AddInstance(placed);
    assemblies::assemble(&mut peer, &reg, table, [place]);
    let paper = Sheet::new("Sheet 1", Paper::A4, Scale::new(1, 1).unwrap());
    let sheet = paper.id;
    let front = View::new(Shows::Model {
        source: table,
        direction: Direction::Front,
        at: [Finite::ZERO; 2],
        explosion: None,
        left_out: std::collections::BTreeSet::new(),
    });
    let mut list = PartsTable::new(Uuid::from_u128(980), front.id);
    let numbered = |source| Part {
        source,
        overrides: std::collections::BTreeMap::default(),
    };
    let lost = new_document::<ModelingModule>(&mut peer, &reg, "/Lost", []);
    let lost = primary(&view(&peer.project, &reg), lost);
    let number = |source, number| PartNumber {
        part: numbered(source),
        number,
    };
    // The assembly no longer places the second one, whose number stays taken.
    list.numbers = vec![number(peer.part, 7), number(lost, 8)];
    let drawing = new_document::<DrawingModule>(
        &mut peer,
        &reg,
        "/Table drawing",
        [
            DrawingTransaction::AddSheet(paper),
            DrawingTransaction::AddView { sheet, view: front },
            DrawingTransaction::AddPartsTable(Box::new(list)),
        ],
    );

    let from = view(&peer.project, &reg);
    let mut target = Project::new();
    let copied = copy_document(&from, drawing, &mut target, &reg).unwrap();
    let to = view(&target, &reg);
    let table = primary(&to, named(&to, "Table"));
    let assembly = to.open_data_by_id::<AssemblyModule>(table).unwrap();
    let part = numbered(assembly.persistent.instances()[0].source);
    assert_ne!(part.source, peer.part);
    let copy = primary(&to, copied.document);
    let drawing = to.open_data_by_id::<DrawingModule>(copy).unwrap();
    let list = drawing
        .persistent
        .parts_table(Uuid::from_u128(980))
        .unwrap();
    assert_eq!(list.numbers_of(&[part]), [7]);
    assert_eq!(list.numbers.len(), 2);
    assert!(list.numbers.iter().all(|given| given.part.source != lost));
}

/// An assembly that lists a part of another document or project as its own could delete it.
#[test]
fn a_part_an_assembly_lists_without_holding_it_stays_behind() {
    let reg = modules::registry();
    let (mut target, own) = bracket(&reg);
    let own = primary(&view(&target, &reg), own);
    let mut peer = bracket_of(&reg, plain_rectangle());
    let listed = |data| {
        let name = "Leg".into();
        AssemblyTransaction::AddInlinePart(InlinePart { data, name })
    };
    let placed = assemblies::instance(assemblies::LEG, peer.part, "", 0.0);
    let strangers = [peer.part, own, DataId::from_uuid(Uuid::new_v4())];
    let table = new_document::<AssemblyModule>(
        &mut peer,
        &reg,
        "/Table",
        strangers
            .map(listed)
            .into_iter()
            .chain([AssemblyTransaction::AddInstance(placed)]),
    );

    let from = view(&peer.project, &reg);
    let copied = copy_document(&from, table, &mut target, &reg).unwrap();
    let to = view(&target, &reg);
    let copy = primary(&to, copied.document);
    let assembly = to.open_data_by_id::<AssemblyModule>(copy).unwrap();
    assert_eq!(assembly.persistent.parts(), []);
    let source = assembly.persistent.instances()[0].source;
    assert_eq!(built(&to, source), built(&from, peer.part));
}

#[test]
fn files_come_along_once_and_only_those_used() {
    let reg = modules::registry();
    let mut source = open("step-import", &reg);
    let unused = {
        let mut cb = ChangeBuilder::from(&source);
        let unused = cb.add_attachment(b"used by nothing".to_vec());
        source.apply_changes(cb, &reg).unwrap();
        unused
    };
    let from = view(&source, &reg);
    let document = from.documents().next().unwrap();
    let mut target = Project::new();
    copy_document(&from, document.id, &mut target, &reg).unwrap();
    copy_document(&from, document.id, &mut target, &reg).unwrap();
    let files: Vec<_> = target.attachments().map(|(id, _)| id).collect();
    assert!(!files.is_empty() && !files.contains(&unused));
    assert!(target.missing_attachments().is_empty());
}

/// Somebody may have named it by its hash, to get what this device holds for another project.
#[test]
fn a_file_the_source_only_shows_is_only_shown_by_the_copy() {
    let reg = modules::registry();
    let source = open("step-import", &reg);
    let from = view(&source, &reg);
    let document = from.documents().next().unwrap().id;
    let mut target = Project::new();
    modules::copy_document(&from, document, |_| false, &mut target, &reg).unwrap();
    assert!(target.attachments().count() > 0);
    assert!(target.missing_attachments().is_empty() && target.given().is_empty());

    copy_document(&from, document, &mut target, &reg).unwrap();
    assert_eq!(target.given().len(), target.attachments().count());
}

/// Adds the reference image `bytes` to the part `data`.
fn add_image(project: &mut Project, reg: &ModuleRegistry, data: DataId, bytes: &[u8]) {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let image = cb.add_attachment(bytes.to_vec());
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    let step = ModelingTransaction::Create(Create {
        id: Uuid::from_u128(970),
        before: None,
        name: "Photo".into(),
        operation: ModelingOperation::ReferenceImage(ReferenceImage {
            image,
            pixels: [400, 200],
            plane: SketchPlane::World(Plane::XY),
            center: [5.0, 0.0],
            rotation_deg: 30.0,
            width: 80.0,
            flipped: true,
            opacity: 50.0,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    });
    part.apply_persistent(step, &mut cb);
    project.apply_changes_in(cb, data, reg).unwrap();
}

#[test]
fn an_assembly_leaves_the_file_of_deleted_parts_behind() {
    let reg = modules::registry();
    let mut source = open("step-assembly", &reg);
    let from = view(&source, &reg);
    let files = |view: &ProjectView, data| {
        let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        assembly.persistent.files().len()
    };
    let mut assemblies = from.open_data_by_type::<AssemblyModule>();
    let assembly = assemblies
        .find(|assembly| !assembly.persistent.files().is_empty())
        .expect("an imported assembly");
    let document = from.owner_of(assembly.id).unwrap();
    let mut target = Project::new();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();
    assert_eq!(files(&view(&target, &reg), copied.data[0].1), 1);
    assert_eq!(target.attachments().count(), 1);

    let mut cb = ChangeBuilder::from(&from);
    for instance in assembly.persistent.instances() {
        assembly.apply_persistent(AssemblyTransaction::RemoveInstance(instance.id), &mut cb);
    }
    source.apply_changes(cb, &reg).unwrap();
    let from = view(&source, &reg);
    assert_eq!(files(&from, primary(&from, document)), 1);
    let mut target = Project::new();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();
    assert_eq!(files(&view(&target, &reg), copied.data[0].1), 0);
    assert_eq!(target.attachments().count(), 0);
}

#[test]
fn a_part_brings_its_imported_step_file_and_its_reference_image() {
    let reg = modules::registry();
    let mut source = open("step-import", &reg);
    let document = view(&source, &reg).documents().next().unwrap().id;
    let data = primary(&view(&source, &reg), document);
    add_image(&mut source, &reg, data, b"a photo");
    let from = view(&source, &reg);

    let mut target = Project::new();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();

    let to = view(&target, &reg);
    let copy = primary(&to, copied.document);
    assert_eq!(part(&to, copy), part(&from, data));
    assert_eq!(built(&to, copy), built(&from, data));
    assert_eq!(target.attachments().count(), 2);
    let photo = project::AttachmentId::of(b"a photo");
    assert!(target.attachments().any(|(id, _)| id == photo));
}

#[test]
fn a_missing_file_refuses_the_copy() {
    let reg = modules::registry();
    let bytes = std::fs::read(baselines().join("step-import.cadara")).unwrap();
    let archive = storage::files::unarchive_project(&bytes).unwrap();
    let source = Project::from_bytes(&archive.project_file, &reg).unwrap();
    let from = view(&source, &reg);
    let document = from.documents().next().unwrap().id;
    refused(&from, document, &mut Project::new(), &reg, |e| {
        matches!(
            e,
            CopyDocumentError::Take(TakeDocumentsError::MissingFile { .. })
        )
    });
}

/// Checks that copying fails as `why` tells and writes nothing.
fn refused(
    from: &ProjectView,
    document: DocumentId,
    target: &mut Project,
    reg: &ModuleRegistry,
    why: impl Fn(&CopyDocumentError) -> bool,
) {
    let before = target.to_bytes(reg).unwrap();
    let error = copy_document(from, document, target, reg).unwrap_err();
    assert!(why(&error), "{error:?}");
    assert_eq!(target.to_bytes(reg).unwrap(), before);
    assert_eq!(target.attachments().count(), 0);
}

#[test]
fn a_target_that_only_reads_takes_nothing() {
    let reg = modules::registry();
    let (source, document) = bracket(&reg);
    let mut target = Project::new();
    target.set_access(Access::View);
    let why = |e: &CopyDocumentError| matches!(e, CopyDocumentError::Refused(_));
    refused(&view(&source, &reg), document, &mut target, &reg, why);
}

#[test]
fn a_document_that_is_gone_or_lost_its_content_is_refused() {
    let reg = modules::registry();
    let (mut source, document) = bracket(&reg);
    let from = view(&source, &reg);
    let mut cb = ChangeBuilder::from(&from);
    let data = primary(&from, document);
    from.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .delete(&mut cb);
    source.apply_changes(cb, &reg).unwrap();
    let lost = |e: &CopyDocumentError| {
        matches!(
            e,
            CopyDocumentError::Take(TakeDocumentsError::LostContent { .. })
        )
    };
    let from = view(&source, &reg);
    refused(&from, document, &mut Project::new(), &reg, lost);

    let mut cb = ChangeBuilder::from(&from);
    from.open_document(document).unwrap().delete(&mut cb);
    source.apply_changes(cb, &reg).unwrap();
    let gone =
        |e: &CopyDocumentError| matches!(e, CopyDocumentError::Take(TakeDocumentsError::Gone));
    let from = view(&source, &reg);
    refused(&from, document, &mut Project::new(), &reg, gone);
}

/// A hostile project can hold a text no peer takes, which must not spread.
#[test]
fn a_text_past_what_peers_take_is_refused() {
    let reg = modules::registry();
    let (mut source, document) = bracket(&reg);
    let data = primary(&view(&source, &reg), document);
    let name = "x".repeat(project::MAX_TEXT + 1);
    let rename = ModelingTransaction::Rename(modeling_module::persistent_data::Rename {
        id: SKETCH,
        new_name: name,
    });
    edit(&mut source, &reg, data, [rename]);
    let why =
        |e: &CopyDocumentError| matches!(e, CopyDocumentError::Plan(PlanDocumentsError::Damaged));
    refused(
        &view(&source, &reg),
        document,
        &mut Project::new(),
        &reg,
        why,
    );
}

#[test]
fn a_part_that_was_deleted_stays_missing() {
    let reg = modules::registry();
    let mut peer = bracket_of(&reg, plain_rectangle());
    let (leg, part_document) = {
        let shown = view(&peer.project, &reg);
        (peer.part, shown.owner_of(peer.part).unwrap())
    };
    let table = assemblies::new_assembly(&mut peer, &reg, "/Table");
    let placed = assemblies::instance(assemblies::LEG, leg, "", 0.0);
    let add = AssemblyTransaction::AddInstance(placed);
    assemblies::assemble(&mut peer, &reg, table, [add]);
    // The target is an older copy of the project, which still has the part.
    let mut target = peer.project.as_new_project();
    let from = view(&peer.project, &reg);
    let mut cb = ChangeBuilder::from(&from);
    from.open_document(part_document).unwrap().delete(&mut cb);
    peer.project.apply_changes(cb, &reg).unwrap();

    let from = view(&peer.project, &reg);
    let copied = copy_document(&from, named(&from, "Table"), &mut target, &reg).unwrap();
    assert_eq!(copied.count, 1);
    let to = view(&target, &reg);
    let sources = to.references(primary(&to, copied.document));
    assert_eq!(sources.len(), 1);
    assert!(to.module_of(sources[0]).is_none());
}

#[test]
fn materials_are_reused_or_added_under_a_free_name() {
    let reg = modules::registry();
    let source = open("body-materials", &reg);
    let from = view(&source, &reg);
    let library = |project: &Project| {
        let view = project.create_view(&reg).unwrap();
        let id = materials::library_id(project);
        materials::library(&view, id).cloned().unwrap_or_default()
    };
    let used = |view: &ProjectView, copied: &Copied| {
        let data = copied.data.iter().map(|(_, copy)| *copy);
        let parts = data.filter_map(|data| view.open_data_by_id::<ModelingModule>(data));
        parts
            .flat_map(|part| part.persistent.body_materials().to_vec())
            .filter_map(|(_, material)| material)
            .collect::<Vec<Uuid>>()
    };
    let mut target = Project::new();
    let document = from
        .documents()
        .find(|document| {
            let data = document.data().iter();
            let mut parts = data.filter_map(|data| from.open_data_by_id::<ModelingModule>(*data));
            parts.any(|part| {
                part.persistent
                    .body_materials()
                    .iter()
                    .any(|m| m.1.is_some())
            })
        })
        .expect("a part with a material")
        .id;
    let first = copy_document(&from, document, &mut target, &reg).unwrap();
    let held = library(&target);
    let first = used(&view(&target, &reg), &first);
    assert!(!first.is_empty());
    for id in &first {
        let (copy, original) = (held.get(*id).unwrap(), library(&source));
        assert_eq!(Some(copy), original.get(*id));
    }

    // Copied again they are the same materials, and nothing is added.
    let again = copy_document(&from, document, &mut target, &reg).unwrap();
    assert_eq!(library(&target), held);
    assert_eq!(used(&view(&target, &reg), &again), first);

    // Once one was changed in the target, the copy brings its own beside it.
    let shown = view(&target, &reg);
    let mut cb = ChangeBuilder::from(&shown);
    let id = materials::library_id(&target);
    let change = materials::MaterialChange::SetDensity(Some(123.0));
    materials::plan_edit(&shown, id, first[0], change, &mut cb).unwrap();
    target.apply_changes(cb, &reg).unwrap();
    let third = copy_document(&from, document, &mut target, &reg).unwrap();
    let held = library(&target);
    let third = used(&view(&target, &reg), &third)[0];
    assert_ne!(third, first[0]);
    let name = &held.get(first[0]).unwrap().name;
    assert_eq!(held.get(third).unwrap().name, format!("{name} (2)"));
    assert_ne!(held.get(third).unwrap().density, Some(123.0));
}

/// The other project has the material only through a merge. A copy made there keeps it when that
/// merge is undone.
#[test]
fn a_copy_keeps_a_material_a_merge_brought_the_other_project() {
    let reg = modules::registry();
    let source = open("body-materials", &reg);
    let from = view(&source, &reg);
    let given = |view: &ProjectView, data: &[DataId]| -> Vec<Uuid> {
        data.iter()
            .filter_map(|data| view.open_data_by_id::<ModelingModule>(*data))
            .flat_map(|part| part.persistent.body_materials())
            .filter_map(|(_, material)| *material)
            .collect()
    };
    let mut documents = from.documents();
    let document = documents.find(|document| !given(&from, document.data()).is_empty());
    let document = document.expect("a part with a material").id;

    let mut target = Project::new();
    let (main, idea) = (target.current_branch(), BranchId::new());
    target.create_branch(idea, "Idea", &reg).unwrap();
    copy_document(&from, document, &mut target, &reg).unwrap();
    let taken = target.heads();
    target.switch_branch(main);
    target.merge_branch_at(idea, main, taken).unwrap();

    // Someone else makes the copy, so that Undo here takes back the merge.
    let mut other = target.fork_replica(UserId::new());
    let copied = copy_document(&from, document, &mut other, &reg).unwrap();
    let made = other.log().to_vec();
    target.receive(&made, &reg);
    target.undo();
    let shown = view(&target, &reg);
    let mut documents = shown.documents();
    assert_eq!(documents.next().map(|left| left.id), Some(copied.document));
    assert!(documents.next().is_none(), "the merge is undone");
    let copies: Vec<DataId> = copied.data.iter().map(|(_, copy)| *copy).collect();
    let named = given(&shown, &copies);
    assert!(!named.is_empty());
    let library = materials::library(&shown, materials::library_id(&target)).unwrap();
    for id in named {
        assert!(library.get(id).is_some(), "{id} is gone with the merge");
    }
}

#[test]
fn named_views_come_along_and_comments_stay() {
    let reg = modules::registry();
    let source = open("named-views", &reg);
    let from = view(&source, &reg);
    let setups = |view: &ProjectView| -> HashMap<DocumentId, Vec<String>> {
        let data = view.open_data_by_type::<RenderSetupModule>();
        data.map(|setup| {
            let names = setup.persistent.views().into_iter().map(|v| v.name.clone());
            (view.owner_of(setup.id).unwrap(), names.collect())
        })
        .collect()
    };
    let mut found = 0;
    for (document, names) in setups(&from) {
        let mut target = Project::new();
        let copied = copy_document(&from, document, &mut target, &reg).unwrap();
        let to = view(&target, &reg);
        assert_eq!(setups(&to)[&copied.document], names);
        let id = target.fixed_id(Some(copied.document), project::fixed::RENDER_SETUP);
        assert!(names.is_empty() || to.module_of(id).is_some());
        found += names.len();
    }
    assert!(found > 0);

    let source = open("comments", &reg);
    let from = view(&source, &reg);
    assert!(from.open_data_by_type::<AnnotationsModule>().count() > 0);
    for document in from.documents() {
        let mut target = Project::new();
        copy_document(&from, document.id, &mut target, &reg).unwrap();
        let to = view(&target, &reg);
        assert_eq!(to.open_data_by_type::<AnnotationsModule>().count(), 0);
    }
}

/// The bracket whose sketch Alex and Robin gave a length apart: its bottom edge `alex`, and the
/// edge from point `edge` to the next `robin`.
fn drawn_apart(reg: &ModuleRegistry, alex: f64, (edge, robin): (u128, f64)) -> peers::Peer {
    let length = |id, edge, value| {
        sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(id),
            constraint: SketchConstraint::Distance {
                a: peers::point(edge),
                b: peers::point(edge + 1),
                value,
                axis: DistanceAxis::default(),
            },
        })
    };
    let mut one = bracket_of(reg, plain_rectangle());
    let mut other = one.fork(2);
    one.commit(reg, length(960, 0, alex));
    other.commit(reg, length(961, edge, robin));
    one.receive(&other, reg);
    assert!(one.data(reg).steps().iter().any(|step| step.merged));
    one
}

#[test]
fn a_sketch_two_people_changed_apart_is_copied_as_it_builds() {
    let reg = modules::registry();
    let peer = drawn_apart(&reg, 50.0, (1, 30.0));
    let from = view(&peer.project, &reg);
    let mut target = Project::new();
    let document = from.owner_of(peer.part).unwrap();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();
    let to = view(&target, &reg);
    let copy = primary(&to, copied.document);
    assert!(part(&to, copy).steps().iter().all(|step| !step.merged));
    assert_eq!(taken(&from, peer.part), state(&to, copy));
    assert_eq!(built(&from, peer.part), built(&to, copy));
}

#[test]
fn a_sketch_with_lengths_that_contradict_each_other_is_refused() {
    let reg = modules::registry();
    let peer = drawn_apart(&reg, 50.0, (0, 60.0));
    let from = view(&peer.project, &reg);
    let document = from.owner_of(peer.part).unwrap();
    let unsettled = |e: &CopyDocumentError| {
        matches!(
            e,
            CopyDocumentError::Take(TakeDocumentsError::Unsettled { .. })
        )
    };
    refused(&from, document, &mut Project::new(), &reg, unsettled);
}

fn parameter(name: &str, text: &str) -> Parameter {
    Parameter {
        id: Uuid::new_v4(),
        name: name.into(),
        expression: Expression {
            text: text.into(),
            units: Units::default(),
        },
    }
}

/// Copies the bracket after `edits` and checks the copy holds the same.
fn copies_exactly(edits: Vec<ModelingTransaction>) -> PersistentData {
    let reg = modules::registry();
    let (mut source, document) = bracket(&reg);
    let data = primary(&view(&source, &reg), document);
    for change in edits {
        edit(&mut source, &reg, data, [change]);
    }
    let from = view(&source, &reg);
    let mut target = Project::new();
    let copied = copy_document(&from, document, &mut target, &reg).unwrap();
    let to = view(&target, &reg);
    let copy = part(&to, primary(&to, copied.document));
    assert_eq!(copy, part(&from, data));
    copy
}

#[test]
fn folders_and_expressions_come_along() {
    let copy = copies_exactly(vec![
        ModelingTransaction::SetParameter(parameter("height", "12 mm")),
        ModelingTransaction::SetExpression {
            step_id: EXTRUDE,
            input: Input::Number(Number::Depth),
            expression: Some(parameter("", "height * 2").expression),
            settled: None,
        },
        ModelingTransaction::Group {
            id: Uuid::from_u128(900),
            name: "Base".into(),
            steps: vec![SKETCH, EXTRUDE],
        },
        // An empty folder shows nowhere but is held.
        ModelingTransaction::Group {
            id: Uuid::from_u128(901),
            name: "Empty".into(),
            steps: vec![],
        },
    ]);
    assert_eq!(copy.folders().len(), 2);
    assert!(copy.parameters().iter().any(|p| p.name == "height"));
}

/// Deleting a parameter leaves its value typed in a sketch that value doesn't solve, which no
/// transaction writes directly.
#[test]
fn a_number_a_sketch_can_not_take_stays_typed() {
    let dimension = |id: u128, value: f64| {
        sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(id),
            constraint: SketchConstraint::Distance {
                a: peers::point(0),
                b: peers::point(1),
                value,
                axis: DistanceAxis::default(),
            },
        })
    };
    let input = Input::Dimension(Uuid::from_u128(951));
    let copy = copies_exactly(vec![
        dimension(950, 40.0),
        dimension(951, 40.0),
        ModelingTransaction::SetParameter(parameter("width", "50 mm")),
        ModelingTransaction::SetExpression {
            step_id: SKETCH,
            input,
            expression: Some(parameter("", "width").expression),
            settled: None,
        },
        ModelingTransaction::DeleteParameter {
            name: "width".into(),
            value: Some("50 mm".into()),
            settled: None,
        },
    ]);
    let sketch = &copy.steps()[0];
    assert!(matches!(sketch.operation, ModelingOperation::Sketch(_)));
    assert_eq!(sketch.expressions.len(), 1);
}
