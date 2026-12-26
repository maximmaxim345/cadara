//! Random edits on two or three peers of one project, delivered in random parts and orders:
//! once every peer holds every entry, all show the same part, documents, review items, lost
//! edits and reports, as a full replay of the log does. Two writers who had not seen each
//! other's edits also get the same result whoever holds the higher keys, and no edit goes
//! without a word (`docs/specs/history-semantics.md` sections 6 and 16).

#[path = "common/outcome.rs"]
mod outcome;
#[path = "common/peers.rs"]
mod peers;

use modeling_module::expression::{self, Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::fillet::FilletChange;
use modeling_module::operation::sketch::{
    projected_point_ids, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPoint, ORIGIN,
};
use modeling_module::operation::sketch_fillet::{fillet_changes, CornerSize};
use modeling_module::operation::sketch_pattern::{
    copy_id, AngleSpread, PatternKind, SketchPattern,
};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::ModelingChange;
use modeling_module::persistent_data::{
    Create, Delete, ModelingTransaction, PersistentData, Reorder,
};
use modeling_module::ModelingModule;
use module::DataSection;
use outcome::Told;
use peers::{
    assert_alike, bracket, corner_of, create, depth, hexagon, line, new_part, plain_rectangle,
    point, polygon, resolved_depth, sketch_edit, sketch_of, Peer, CORNER, EXTRUDE, FILLET, POLYGON,
    PROJECTED, SKETCH,
};
use project::{
    ChangeBuilder, DataId, DocumentId, EditsObjects, FolderPath, LogEntry, LogKey, ModuleRegistry,
    Path, ProjectView,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// A small generator. A seed gives the same edits and deliveries, while the session ids, which
/// order entries of equal clocks, are new in every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Writes `all` to the part as one entry, ignoring a write the peer's own view refuses, and
/// notes what it did.
fn write(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    told: Option<&mut Told>,
    all: Vec<ModelingTransaction>,
) {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let data = view.open_data_by_id::<ModelingModule>(peer.part).unwrap();
    let all = data.persistent.settled(all);
    for args in &all {
        data.apply_persistent(args.clone(), &mut cb);
    }
    let entries = peer.project.log().len();
    let _ = peer.project.apply_changes_in(cb, peer.part, reg);
    if let Some(told) = told.filter(|_| peer.project.log().len() > entries) {
        told.note(peer.last(), &all, data.persistent.clone());
    }
}

const PATTERN: Uuid = Uuid::from_u128(200);

fn pattern(id: Uuid, count: u32) -> ModelingTransaction {
    sketch_edit(SketchChange::SetPattern {
        id,
        pattern: SketchPattern {
            sources: vec![line(0), line(1), line(2)],
            kind: PatternKind::Circular {
                center: ORIGIN,
                count,
                angle: 1.0,
                spread: AngleSpread::Step,
            },
            mixed_ids: false,
        },
    })
}

fn delete_step(id: Uuid) -> ModelingTransaction {
    ModelingTransaction::Delete(Delete {
        id,
        name: String::new(),
    })
}

fn put(id: Uuid, before: Option<Uuid>) -> ModelingTransaction {
    ModelingTransaction::Reorder(Reorder {
        id,
        before,
        folder: None,
    })
}

fn new_step(id: Uuid, before: Option<Uuid>) -> ModelingTransaction {
    match create(id, "Sketch", plain_rectangle()) {
        ModelingTransaction::Create(create) => {
            ModelingTransaction::Create(Create { before, ..create })
        }
        _ => unreachable!("it creates a step"),
    }
}

fn typed_depth(text: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(text, Units::default())),
        settled: None,
    }
}

/// Changes the documents and folders of the project, as the Projects page does, leaving the
/// part's document where it is.
fn arrange(peer: &mut Peer, reg: &ModuleRegistry, rng: &mut Rng) {
    let view = peer.project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let parts = Path::new("/Parts".into()).unwrap();
    let bracket = Path::new("/Bracket".into()).unwrap();
    let documents: Vec<DocumentId> = view
        .documents()
        .filter(|d| d.path() != Some(&bracket))
        .map(|d| d.id)
        .collect();
    match rng.below(8) {
        7 if documents.len() < 4 => {
            let all: Vec<DocumentId> = view.documents().map(|d| d.id).collect();
            let path = Path::new((*rng.pick(&["/Copy", "/Parts/Copy"])).into()).unwrap();
            let _ = peer.project.duplicate_document(*rng.pick(&all), path, reg);
            return;
        }
        0 => {
            let path = rng.pick(&["/Plate", "/Pin", "/Parts/Pin"]);
            let _ = view.create_document::<ModelingModule>(&mut cb, (*path).try_into().unwrap());
        }
        1 => {
            let _ = view.create_folder(&mut cb, parts);
        }
        2 => view.delete_folder(&mut cb, &parts),
        3 if !documents.is_empty() => {
            let document = view.open_document(*rng.pick(&documents)).unwrap();
            document.rename(&mut cb, rng.pick(&["Plate", "Pin"]));
        }
        4 if !documents.is_empty() => {
            let document = view.open_document(*rng.pick(&documents)).unwrap();
            let folder = if rng.below(2) == 0 {
                FolderPath::Root
            } else {
                FolderPath::Path(parts)
            };
            let _ = document.move_to_folder(&mut cb, folder);
        }
        5 | 6 => {
            let folders = ["/Parts", "/Old", "/Parts/Old", "/Old/Parts"];
            let from = Path::new((*rng.pick(&folders)).into()).unwrap();
            let to = Path::new((*rng.pick(&folders)).into()).unwrap();
            let _ = view.move_folder(&mut cb, &from, to);
        }
        _ => return,
    }
    let _ = peer.project.apply_changes(cb, reg);
}

/// The changes taking control of the polygon, with ids from `ids` on.
fn take_control(sketch: &Sketch, ids: u128) -> Vec<SketchChange> {
    let mut ids = (ids..).map(Uuid::from_u128);
    sketch.take_control_changes(POLYGON, || ids.next().unwrap())
}

/// Moves a corner of the polygon, the first one while it is a polygon.
fn move_corner(sketch: &Sketch, by: f64) -> Vec<SketchChange> {
    let corner = if sketch.polygon(POLYGON).is_some() {
        0
    } else {
        2
    };
    let id = polygon_part(POLYGON, PolygonPart::Corner(corner));
    let at = sketch.point_position(id);
    let pos = at.map(|at| Point2D::new(at.x + by, at.y));
    pos.map(|pos| SketchChange::MovePoint { id, pos })
        .into_iter()
        .collect()
}

/// Gives the fillet of the sketch another radius, when it is one.
fn set_corner(sketch: &Sketch, radius: f64) -> Vec<SketchChange> {
    let Some(fillet) = sketch.fillet(CORNER) else {
        return Vec::new();
    };
    let sharp = fillet.corners[0].sharp;
    let Some(corner) = sketch.stored_corner(CORNER, sharp) else {
        return Vec::new();
    };
    let size = CornerSize::Radius(radius);
    fillet_changes(sketch, CORNER, &[corner], size).unwrap_or_default()
}

/// One random edit of the polygon or the fillet of the sketch in `data`.
fn shape_edit(rng: &mut Rng, made: u128, data: &PersistentData) -> Vec<ModelingTransaction> {
    let Some(sketch) = sketch_of(data) else {
        return Vec::new();
    };
    let changes = match rng.below(10) {
        8 | 9 => move_corner(sketch, *rng.pick(&[3.0, 5.0])),
        0 => vec![SketchChange::DeletePolygon { id: POLYGON }],
        1 => vec![SketchChange::DeleteFillet { id: CORNER }],
        2 => vec![SketchChange::ReleaseFillet { id: CORNER }],
        3 | 4 => take_control(sketch, 5_000_000 + made * 100),
        5 => set_corner(sketch, *rng.pick(&[3.0, 4.0])),
        _ if sketch.polygon(POLYGON).is_some() => vec![polygon(*rng.pick(&[4, 5, 8]))],
        _ => Vec::new(),
    };
    changes.into_iter().map(sketch_edit).collect()
}

/// Ends a side of the rectangle at a new point, as a trim does where its corner ends another one
/// too. A pattern then copies the new point instead of the corner. A side a fillet trimmed at its
/// start stays: it goes with the arc when somebody else deletes the fillet.
fn cut_short(rng: &mut Rng, made: u128, data: &PersistentData) -> Vec<ModelingTransaction> {
    let side = line(rng.below(3) as u128);
    let entity = sketch_of(data).and_then(|sketch| sketch.entity(side));
    let Some(SketchEntity::Line { start, .. }) = entity else {
        return Vec::new();
    };
    if !(0..4).any(|corner| point(corner) == start) {
        return Vec::new();
    }
    let end = Uuid::from_u128(6000 + made);
    let point = SketchPoint {
        pos: Point2D::new(17.0, 9.0),
        fixed: false,
    };
    let entity = SketchEntity::Line { start, end };
    let add = SketchChange::AddPoint { id: end, point };
    let set = SketchChange::SetEntity { id: side, entity };
    vec![sketch_edit(add), sketch_edit(set)]
}

/// One random edit of the part `data`.
fn edit(rng: &mut Rng, made: &mut u128, data: &PersistentData) -> Vec<ModelingTransaction> {
    *made += 1;
    if rng.below(5) == 0 {
        return shape_edit(rng, *made, data);
    }
    let projected = projected_point_ids(PROJECTED)[0];
    let steps = [FILLET, EXTRUDE, SKETCH];
    let (shown, new) = (pattern_of(data), Uuid::from_u128(3000 + *made));
    let copied = copy_id(shown.unwrap_or(PATTERN), point(rng.below(4) as u128), 1);
    let one = match rng.below(23) {
        20 => return cut_short(rng, *made, data),
        21 => draw(Uuid::from_u128(4000 + *made), copied, point(0)),
        22 => sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(1000 + *made),
            constraint: SketchConstraint::Coincident {
                a: copied,
                b: point(2),
            },
        }),
        18 | 19 => typed_depth(rng.pick(&["w * 2", "h + 1", "width"])),
        0 => depth(*rng.pick(&[6.0, 8.0, 12.0, 20.0])),
        1 => ModelingTransaction::Edit {
            step_id: FILLET,
            change: ModelingChange::Fillet(FilletChange::SetRadius(*rng.pick(&[1.0, 2.0]))),
        },
        2 => delete_step(FILLET),
        3 | 4 => sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(1000 + *made),
            constraint: SketchConstraint::Coincident {
                a: *rng.pick(&[projected, point(0)]),
                b: point(2),
            },
        }),
        5 => sketch_edit(SketchChange::DeleteEntity {
            id: *rng.pick(&[PROJECTED, line(3)]),
        }),
        6 | 7 => ModelingTransaction::RenameParameter {
            from: (*rng.pick(&NAMES)).into(),
            to: (*rng.pick(&NAMES)).into(),
        },
        8 | 9 => ModelingTransaction::SetParameter(Parameter::new(
            *rng.pick(&NAMES),
            *rng.pick(&["4", "5"]),
        )),
        10 => pattern(shown.unwrap_or(new), *rng.pick(&[2, 3, 4])),
        11 => sketch_edit(SketchChange::DeletePattern {
            id: shown.unwrap_or(PATTERN),
        }),
        12 => new_step(Uuid::from_u128(2000 + *made), Some(*rng.pick(&steps))),
        15 => sketch_edit(SketchChange::DeletePoint { id: point(0) }),
        16 => draw(Uuid::from_u128(4000 + *made), point(0), point(2)),
        13 | 14 => {
            let before = [None, Some(FILLET), Some(EXTRUDE), Some(SKETCH)];
            put(*rng.pick(&steps), *rng.pick(&before))
        }
        _ => delete_parameter(rng.pick(&NAMES), data),
    };
    vec![one]
}

/// Deletes the parameter `name` as the app does for who sees `data`.
fn delete_parameter(name: &str, data: &PersistentData) -> ModelingTransaction {
    ModelingTransaction::DeleteParameter {
        name: name.into(),
        value: expression::parameter_literal(name, data.parameters()),
        settled: None,
    }
}

/// The names parameters get, few enough that writers free one and use it again.
const NAMES: [&str; 3] = ["w", "h", "width"];

/// Those of `all` the app can write for who sees `data`: each changes something or sets a value
/// that is there, and draws on what is there.
fn possible(all: Vec<ModelingTransaction>, mut data: PersistentData) -> Vec<ModelingTransaction> {
    let mut possible = Vec::new();
    for args in all {
        let missing = |object: &Value| !ModelingModule::exists(&data, object);
        let draws = !ModelingModule::builds_on(&args).is_empty();
        if draws && ModelingModule::edits(&args).iter().any(missing) {
            continue;
        }
        // Nor does it delete a parameter without leaving the value it has.
        if let ModelingTransaction::DeleteParameter { name, value, .. } = &args {
            if *value != expression::parameter_literal(name, data.parameters()) {
                continue;
            }
        }
        // Nor does it type a name before the parameter is there.
        let known = |name: &String| data.parameters().iter().any(|p| p.name == *name);
        if let ModelingTransaction::SetExpression {
            expression: Some(typed),
            ..
        } = &args
        {
            if !expression::names(&typed.text).iter().all(known) {
                continue;
            }
        }
        // Nor does it make the polygon or the fillet again under its id.
        let shape = [POLYGON, CORNER].map(|id| json!({"step": SKETCH, "sketch": id}));
        let sets = ModelingModule::sets(&args);
        if sets
            .iter()
            .any(|object| shape.contains(object) && missing(object))
        {
            continue;
        }
        let before = data.clone();
        data.apply(args.clone());
        let sets = match &args {
            ModelingTransaction::SetParameter(_) => true,
            ModelingTransaction::Edit { step_id, change } => {
                !matches!(change, ModelingChange::Sketch(_))
                    && data.steps().iter().any(|s| s.id == *step_id)
            }
            _ => false,
        };
        if sets || data != before {
            possible.push(args);
        }
    }
    possible
}

/// One random action of `peer`, also one the app can't write when it is `careless`.
fn act(
    peer: &mut Peer,
    reg: &ModuleRegistry,
    rng: &mut Rng,
    told: &mut Told,
    made: &mut u128,
    careless: bool,
) {
    match rng.below(10) {
        of @ 0..=5 => {
            let count = if of == 5 { 2 + rng.below(3) } else { 1 };
            let data = peer.data(reg);
            let mut all: Vec<_> = (0..count).flat_map(|_| edit(rng, made, &data)).collect();
            if !careless {
                all = possible(all, data);
            }
            if !all.is_empty() {
                write(peer, reg, Some(told), all);
            }
        }
        8 if edit_copy(peer, reg, rng, made) => {}
        6 => peer.project.undo_in(peer.part),
        7 => peer.project.redo_in(peer.part),
        _ => arrange(peer, reg, rng),
    }
}

/// Edits a copy of the part, telling whether `peer` has one.
fn edit_copy(peer: &mut Peer, reg: &ModuleRegistry, rng: &mut Rng, made: &mut u128) -> bool {
    let view = peer.project.create_view(reg).unwrap();
    let mut copies = view.documents().map(|d| d.primary());
    let is_copy = |id: &DataId| {
        let data = view.open_data_by_id::<ModelingModule>(*id);
        *id != peer.part && data.is_some_and(|data| !data.persistent.steps().is_empty())
    };
    let Some(copy) = copies.find(is_copy) else {
        return false;
    };
    let part = std::mem::replace(&mut peer.part, copy);
    let data = peer.data(reg);
    let all = possible(edit(rng, made, &data), data);
    if !all.is_empty() {
        write(peer, reg, None, all);
    }
    peer.part = part;
    true
}

/// `to` receives a random part of what `from` holds, in a random order, at once or one entry
/// at a time, and shows what a full replay does after each.
fn deliver(to: &mut Peer, from: &Peer, reg: &ModuleRegistry, rng: &mut Rng) {
    let known: BTreeSet<LogKey> = to.project.log().iter().map(LogEntry::key).collect();
    let mut entries: Vec<_> = from
        .project
        .log()
        .iter()
        .filter(|entry| !known.contains(&entry.key()) && rng.below(4) > 0)
        .cloned()
        .collect();
    let at_once = rng.below(2) == 0;
    // Live editing brings them in the order they were written.
    if at_once || rng.below(2) == 0 {
        for i in (1..entries.len()).rev() {
            entries.swap(i, rng.below(i + 1));
        }
    }
    let size = if at_once { entries.len().max(1) } else { 1 };
    for some in entries.chunks(size) {
        assert_eq!(to.project.receive(some, reg).refused, 0);
        assert_replays(to, reg);
    }
}

/// `peer` shows what a full replay of its log does.
fn assert_replays(peer: &Peer, reg: &ModuleRegistry) {
    let fresh = peer.snapshot();
    assert_eq!(peer.data(reg), fresh.data(reg));
    assert_eq!(all_data(peer, reg), all_data(&fresh, reg));
    assert_eq!(places(peer, reg), places(&fresh, reg));
    assert_eq!(peer.reports(reg), fresh.reports(reg));
}

/// The data of every document a peer shows.
fn all_data(peer: &Peer, reg: &ModuleRegistry) -> BTreeMap<DocumentId, PersistentData> {
    let view = peer.project.create_view(reg).unwrap();
    let data = |id| view.open_data_by_id::<ModelingModule>(id).unwrap();
    let documents = view.documents();
    let all = documents.map(|d| (d.id, data(d.primary()).persistent.clone()));
    all.collect()
}

/// The documents and folders a peer shows.
fn places(peer: &Peer, reg: &ModuleRegistry) -> (Vec<(DocumentId, Option<Path>)>, Vec<Path>) {
    let view = peer.project.create_view(reg).unwrap();
    let mut documents: Vec<_> = view
        .documents()
        .map(|d| (d.id, d.path().cloned()))
        .collect();
    documents.sort_by_key(|(id, _)| *id);
    (documents, view.folders().into_iter().collect())
}

/// The bracket with a polygon and a rounded corner in its sketch.
fn shaped(reg: &ModuleRegistry) -> Peer {
    let mut base = bracket(reg);
    let corner = corner_of(&base.sketch(reg), point(2), CornerSize::Radius(2.0));
    let drawn = hexagon().into_iter().chain(corner).map(sketch_edit);
    write(&mut base, reg, None, drawn.collect());
    base
}

/// Random actions of `count` peers. The outcome of a `careless` run is only compared.
fn run(seed: u64, count: u128, careless: bool) {
    let reg = modules::registry();
    let mut rng = Rng(seed);
    let first = shaped(&reg);
    let mut told = Told::new(&first, &reg);
    let mut peers: Vec<Peer> = (2..=count).map(|n| first.fork(n)).collect();
    peers.push(first);
    let mut made = 0;
    for _ in 0..40 {
        let i = rng.below(peers.len());
        if rng.below(3) == 0 {
            let j = (i + 1 + rng.below(peers.len() - 1)) % peers.len();
            let from = peers[j].snapshot();
            deliver(&mut peers[i], &from, &reg, &mut rng);
        } else {
            act(
                &mut peers[i],
                &reg,
                &mut rng,
                &mut told,
                &mut made,
                careless,
            );
            assert_replays(&peers[i], &reg);
        }
    }
    let all: Vec<_> = peers
        .iter()
        .flat_map(|p| p.project.log().to_vec())
        .collect();
    for peer in &mut peers {
        assert_eq!(peer.project.receive(&all, &reg).refused, 0);
    }

    let context = format!("seed {seed} with {count} peers");
    for peer in &peers {
        assert_replays(peer, &reg);
    }
    let first = &peers[0];
    if !careless {
        let wrong = told.wrong(first, &reg, &first.lost(&reg));
        if !wrong.is_empty() {
            for e in first.project.log() {
                eprintln!(
                    "{} {:?} seen {:?}: {}",
                    e.key().lamport,
                    e.key().session,
                    e.seen(),
                    serde_json::to_string(e.payload())
                        .unwrap()
                        .chars()
                        .take(600)
                        .collect::<String>()
                );
            }
            eprintln!("{:#?}", first.lost(&reg));
        }
        assert!(wrong.is_empty(), "{context}: {wrong:#?}");
    }
    let (documents, _) = places(first, &reg);
    let paths: BTreeSet<_> = documents.iter().map(|(_, path)| path).collect();
    assert_eq!(paths.len(), documents.len(), "{context}: {documents:?}");
    for other in &peers[1..] {
        assert_eq!(
            first.project.log().len(),
            other.project.log().len(),
            "{context}"
        );
        assert_eq!(all_data(first, &reg), all_data(other, &reg), "{context}");
        assert_eq!(places(first, &reg), places(other, &reg), "{context}");
        assert_eq!(first.items(&reg), other.items(&reg), "{context}");
        assert_eq!(first.lost(&reg), other.lost(&reg), "{context}");
        assert_eq!(first.reports(&reg), other.reports(&reg), "{context}");
    }
}

#[test]
fn two_peers_editing_apart_end_alike_in_every_delivery_order() {
    for seed in 0..60 {
        run(seed, 2, seed % 3 == 0);
    }
}

#[test]
fn three_peers_editing_apart_end_alike_in_every_delivery_order() {
    for seed in 100..160 {
        run(seed, 3, seed % 3 == 0);
    }
}

/// One action of a writer in [`two_edits_each_end_the_same_whoever_holds_the_higher_keys`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Depth(f64),
    DepthFromW,
    SetW(&'static str),
    AddW,
    RenameW(&'static str),
    DeleteW,
    AddGap(&'static str),
    DepthFromGap,
    RenameGap,
    DeleteGap,
    RenameHeightToGap,
    RenameHeightToW,
    Pattern(u32),
    DeletePattern,
    DeleteCurve(u128),
    DeletePoint,
    DrawFromPoint,
    HoldDrawn,
    Radius(f64),
    DeleteFillet,
    FilletLast,
    BeforeFillet,
    TailBeforeFillet,
    TailBeforeExtrude,
    DeleteTail,
    Sides(u32),
    TakeSides,
    DeleteSides,
    MoveCorner,
    Corner(f64),
    ReleaseCorner,
    DeleteCorner,
    Duplicate,
    Create(&'static str),
    CreateFolder(&'static str),
    MoveFolder(&'static str, &'static str),
    DeleteFolder(&'static str),
    MovePlate(&'static str),
    RenamePlate(&'static str),
}

const ACTIONS: [Action; 55] = [
    Action::Depth(8.0),
    Action::Depth(12.0),
    Action::DepthFromW,
    Action::SetW("11"),
    Action::SetW("12"),
    Action::AddW,
    Action::RenameW("width"),
    Action::RenameW("wide"),
    Action::DeleteW,
    Action::AddGap("7"),
    Action::AddGap("5"),
    Action::DepthFromGap,
    Action::RenameGap,
    Action::DeleteGap,
    Action::RenameHeightToGap,
    Action::RenameHeightToW,
    Action::Pattern(4),
    Action::Pattern(5),
    Action::DeletePattern,
    Action::DeleteCurve(0),
    Action::DeleteCurve(1),
    Action::DeletePoint,
    Action::DrawFromPoint,
    Action::HoldDrawn,
    Action::Radius(2.0),
    Action::DeleteFillet,
    Action::FilletLast,
    Action::BeforeFillet,
    Action::TailBeforeFillet,
    Action::TailBeforeExtrude,
    Action::DeleteTail,
    Action::Sides(4),
    Action::Sides(8),
    Action::TakeSides,
    Action::DeleteSides,
    Action::MoveCorner,
    Action::Corner(3.0),
    Action::Corner(4.0),
    Action::ReleaseCorner,
    Action::DeleteCorner,
    Action::Duplicate,
    Action::Create("/Parts/Plate"),
    Action::Create("/Old/Pin"),
    Action::Create("/Stuff/Plate"),
    Action::CreateFolder("/Parts"),
    Action::CreateFolder("/Old/Sub"),
    Action::MoveFolder("/Old", "/Parts"),
    Action::MoveFolder("/Old", "/Stuff/Old"),
    Action::MoveFolder("/Stuff", "/Parts"),
    Action::DeleteFolder("/Old"),
    Action::DeleteFolder("/Stuff"),
    Action::DeleteFolder("/Parts"),
    Action::MovePlate("/Stuff"),
    Action::MovePlate("/"),
    Action::RenamePlate("Pin"),
];

impl Action {
    /// What the action decides, where of two writers' picks the keys choose one.
    fn decides(self) -> &'static [&'static str] {
        match self {
            Self::Depth(_) | Self::DepthFromW | Self::DepthFromGap => &["depth"],
            Self::SetW(_) => &["w"],
            Self::RenameW(_) => &["name of w"],
            Self::AddGap(_) => &["gap"],
            Self::RenameHeightToGap => &["gap", "name of h"],
            Self::RenameHeightToW => &["free w", "name of h"],
            Self::AddW => &["free w"],
            Self::Pattern(_) => &["pattern"],
            Self::Sides(_) => &["sides"],
            Self::TakeSides | Self::MoveCorner => &["corners"],
            Self::Corner(_) => &["corner"],
            Self::BeforeFillet | Self::TailBeforeFillet | Self::TailBeforeExtrude => &["place"],
            Self::MoveFolder("/Old", _) => &["/Old"],
            Self::MovePlate(_) => &["folder of the plate"],
            _ => &[],
        }
    }

    fn plan(self, view: &ProjectView, cb: &mut ChangeBuilder, plate: DocumentId) {
        let path = |text: &str| Path::new(text.into()).unwrap();
        match self {
            Self::Create(at) => {
                let _ = view.create_document::<ModelingModule>(cb, at.try_into().unwrap());
            }
            Self::CreateFolder(at) => {
                let _ = view.create_folder(cb, path(at));
            }
            Self::MoveFolder(from, to) => {
                let _ = view.move_folder(cb, &path(from), path(to));
            }
            Self::DeleteFolder(at) if view.folders().contains(&path(at)) => {
                view.delete_folder(cb, &path(at));
            }
            Self::MovePlate(to) => {
                if let Some(plate) = view.open_document(plate) {
                    let to = if to == "/" {
                        FolderPath::Root
                    } else {
                        FolderPath::Path(path(to))
                    };
                    let _ = plate.move_to_folder(cb, to);
                }
            }
            Self::RenamePlate(name) => {
                if let Some(plate) = view.open_document(plate) {
                    plate.rename(cb, name);
                }
            }
            _ => {}
        }
    }

    /// The transaction on the part, for a writer who sees `data`.
    fn transaction(self, data: &PersistentData, writer: u128) -> Option<ModelingTransaction> {
        let parameter = |name: &str| data.parameters().iter().any(|p| p.name == name);
        let w = ["w", "width", "wide"]
            .into_iter()
            .find(|name| parameter(name));
        let has = |id: Uuid| data.steps().iter().any(|s| s.id == id);
        let (tail, made) = (Uuid::from_u128(4), Uuid::from_u128(300 + writer));
        let drawn = Uuid::from_u128(400 + writer);
        Some(match self {
            Self::Depth(value) => depth(value),
            Self::DepthFromW => typed_depth(&format!("{} * 2", w?)),
            Self::SetW(value) => ModelingTransaction::SetParameter(Parameter::new(w?, value)),
            Self::AddW if !parameter("w") => {
                ModelingTransaction::SetParameter(Parameter::new("w", "99"))
            }
            Self::RenameW(to) if !parameter(to) => ModelingTransaction::RenameParameter {
                from: w?.into(),
                to: to.into(),
            },
            Self::DeleteW => delete_parameter(w?, data),
            Self::AddGap(value) => ModelingTransaction::SetParameter(Parameter::new("gap", value)),
            Self::DepthFromGap if parameter("gap") => typed_depth("gap"),
            Self::RenameGap if parameter("gap") => ModelingTransaction::RenameParameter {
                from: "gap".into(),
                to: "space".into(),
            },
            Self::DeleteGap if parameter("gap") => delete_parameter("gap", data),
            Self::RenameHeightToGap if parameter("h") => ModelingTransaction::RenameParameter {
                from: "h".into(),
                to: "gap".into(),
            },
            Self::RenameHeightToW if parameter("h") && !parameter("w") => {
                ModelingTransaction::RenameParameter {
                    from: "h".into(),
                    to: "w".into(),
                }
            }
            Self::Pattern(count) => {
                pattern_of(data)?;
                pattern(PATTERN, count)
            }
            Self::DeletePattern => sketch_edit(SketchChange::DeletePattern { id: PATTERN }),
            Self::DeleteCurve(i) => sketch_edit(SketchChange::DeleteEntity { id: line(i) }),
            Self::DeletePoint => sketch_edit(SketchChange::DeletePoint { id: point(1) }),
            Self::DrawFromPoint => {
                drawn_on(data, point(1))?;
                draw(drawn, point(1), point(3))
            }
            // The corner's own line stands in for one the writer did not draw.
            Self::HoldDrawn => {
                let on = drawn_on(data, drawn).or_else(|| drawn_on(data, line(1)))?;
                sketch_edit(SketchChange::AddConstraint {
                    id: Uuid::from_u128(500 + writer),
                    constraint: SketchConstraint::Horizontal { line: on },
                })
            }
            Self::Radius(radius) if has(FILLET) => ModelingTransaction::Edit {
                step_id: FILLET,
                change: ModelingChange::Fillet(FilletChange::SetRadius(radius)),
            },
            Self::DeleteFillet if has(FILLET) => delete_step(FILLET),
            Self::FilletLast if has(FILLET) => put(FILLET, None),
            Self::BeforeFillet if has(FILLET) && !has(made) => new_step(made, Some(FILLET)),
            Self::TailBeforeFillet if has(FILLET) && has(tail) => put(tail, Some(FILLET)),
            Self::TailBeforeExtrude if has(tail) => put(tail, Some(EXTRUDE)),
            Self::DeleteTail if has(tail) => delete_step(tail),
            _ => return None,
        })
    }

    /// The changes to the polygon or the fillet of the sketch, for a writer who sees `data`.
    fn shapes(self, data: &PersistentData, writer: u128) -> Vec<SketchChange> {
        let Some(sketch) = sketch_of(data) else {
            return Vec::new();
        };
        let (polygons, fillet) = (sketch.polygon(POLYGON), sketch.fillet(CORNER));
        match self {
            Self::Sides(sides) if polygons.is_some() => vec![polygon(sides)],
            Self::TakeSides => take_control(sketch, 600 + 100 * writer),
            Self::DeleteSides if polygons.is_some() => {
                vec![SketchChange::DeletePolygon { id: POLYGON }]
            }
            Self::MoveCorner => move_corner(sketch, 5.0),
            Self::Corner(radius) => set_corner(sketch, radius),
            Self::ReleaseCorner if fillet.is_some() => {
                vec![SketchChange::ReleaseFillet { id: CORNER }]
            }
            Self::DeleteCorner if fillet.is_some() => {
                vec![SketchChange::DeleteFillet { id: CORNER }]
            }
            _ => Vec::new(),
        }
    }

    /// The transactions on the part of all `actions`, each for what the ones before it left.
    fn transactions(
        actions: &[Self],
        mut data: PersistentData,
        writer: u128,
    ) -> Vec<ModelingTransaction> {
        let mut all = Vec::new();
        for action in actions {
            let shapes = action.shapes(&data, writer).into_iter().map(sketch_edit);
            let shapes = shapes.chain(action.transaction(&data, writer));
            // A depth set in the app takes the place of its expression.
            let typed =
                matches!(action, Self::Depth(_)).then(|| ModelingTransaction::SetExpression {
                    step_id: EXTRUDE,
                    input: Input::Number(Number::Depth),
                    expression: None,
                    settled: None,
                });
            for args in typed.into_iter().chain(shapes) {
                data.apply(args.clone());
                all.push(args);
            }
        }
        all
    }

    /// Writes `actions` as one entry when the view of `peer` allows them, returning the entry
    /// and the documents it made.
    fn write(
        actions: &[Self],
        peer: &mut Peer,
        reg: &ModuleRegistry,
        told: &mut Told,
        writer: u128,
        plate: DocumentId,
    ) -> Option<(LogKey, Vec<DocumentId>)> {
        let known = |peer: &Peer| -> BTreeSet<DocumentId> {
            places(peer, reg).0.into_iter().map(|(id, _)| id).collect()
        };
        let (before, entries) = (known(peer), peer.project.log().len());
        let all = Self::transactions(actions, peer.data(reg), writer);
        if actions == [Self::Duplicate] {
            let view = peer.project.create_view(reg).unwrap();
            let is_part = |d: &DocumentId| view.open_document(*d).unwrap().primary() == peer.part;
            let part = view.documents().map(|d| d.id).find(is_part).unwrap();
            let to = Path::new("/Copy".into()).unwrap();
            peer.project.duplicate_document(part, to, reg).unwrap();
        } else if all.is_empty() {
            let view = peer.project.create_view(reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            for action in actions {
                action.plan(&view, &mut cb, plate);
            }
            let _ = peer.project.apply_changes(cb, reg);
        } else {
            write(peer, reg, Some(told), all);
        }
        let made = known(peer).difference(&before).copied().collect();
        (peer.project.log().len() > entries).then(|| (peer.last(), made))
    }

    const fn is_of_the_part(self) -> bool {
        !matches!(
            self,
            Self::Create(_)
                | Self::Duplicate
                | Self::CreateFolder(_)
                | Self::MoveFolder(..)
                | Self::DeleteFolder(_)
                | Self::MovePlate(_)
                | Self::RenamePlate(_)
        )
    }
}

/// A line from one point of the sketch to another.
fn draw(id: Uuid, start: Uuid, end: Uuid) -> ModelingTransaction {
    let entity = SketchEntity::Line { start, end };
    sketch_edit(SketchChange::AddEntity { id, entity })
}

/// The point or curve `id` when the sketch has it.
fn drawn_on(data: &PersistentData, id: Uuid) -> Option<Uuid> {
    let sketch = sketch_of(data)?;
    let points = sketch.points.iter().map(|(id, _)| *id);
    let curves = sketch.entities.iter().map(|(id, _)| *id);
    points.chain(curves).find(|other| *other == id)
}

fn pattern_of(data: &PersistentData) -> Option<Uuid> {
    sketch_of(data)?.patterns.first().map(|(id, _)| *id)
}

/// What a merge left, with the ids and keys of one run named by who wrote what.
#[derive(Debug, PartialEq)]
struct Outcome {
    steps: Vec<Value>,
    /// Each with its name, text and value, sorted.
    parameters: Vec<[String; 3]>,
    /// The depth of the extrude the build reads.
    depth: Result<f64, String>,
    /// Each document by who made it, with its path without a number.
    documents: BTreeMap<String, String>,
    folders: Vec<Path>,
    /// The data of the documents both writers did not have.
    copies: BTreeMap<String, Value>,
    /// The entries with an edit that has no effect, with whether it is of a parameter.
    lost: BTreeSet<(String, bool)>,
}

impl Outcome {
    /// Leaves out what the actions of both writers decide, where the keys choose one, and the
    /// order in which a sketch lists what they drew.
    fn without(mut self, decided: &BTreeSet<&str>) -> Self {
        for step in &mut self.steps {
            for list in ["points", "entities", "constraints"] {
                if let Some(Value::Array(all)) = step["operation"]["Sketch"].get_mut(list) {
                    all.sort_by_key(|drawn| drawn[0].to_string());
                }
            }
        }
        let any = |of: &[&str]| of.iter().any(|name| decided.contains(name));
        if any(&["corners"]) {
            // Where the corners stand of a polygon that one side dragged and the other took
            // control of.
            for step in &mut self.steps {
                let sketch = step["operation"].get_mut("Sketch");
                let Some(Value::Object(sketch)) = sketch else {
                    continue;
                };
                for list in ["points", "entities"] {
                    for drawn in sketch[list].as_array_mut().unwrap() {
                        for at in ["/1/pos", "/1/Circle/radius"] {
                            if let Some(at) = drawn.pointer_mut(at) {
                                *at = Value::Null;
                            }
                        }
                    }
                }
            }
        }
        let names = any(&["name of w", "name of h", "gap", "free w"]);
        if any(&["sides"]) {
            // Fewer sides take what holds the others along.
            self.lost.clear();
        }
        if any(&["place"]) {
            self.steps.sort_by_key(|step| step["id"].to_string());
        }
        for step in &mut self.steps {
            if step["id"] == json!(EXTRUDE) && (names || any(&["w", "depth"])) {
                step["expressions"] = Value::Null;
                if any(&["w", "depth"]) {
                    step["operation"] = Value::Null;
                }
            }
            if step["id"] == json!(SKETCH) && any(&["pattern", "sides", "corner"]) {
                step["operation"] = Value::Null;
            }
        }
        for [name, text, value] in &mut self.parameters {
            if name.starts_with("gap") && any(&["value of gap"]) {
                text.clear();
                value.clear();
            }
            if names {
                name.clear();
                text.clear();
            }
            if any(&["w"]) {
                text.clear();
                value.clear();
            }
        }
        self.parameters.sort();
        // The later of two renames to one name has no effect.
        self.lost
            .retain(|(_, of_parameter)| !(names && *of_parameter));
        if any(&["w", "depth", "value of gap"]) {
            self.depth = Ok(0.0);
        }
        if any(&["/Old", "folder of the plate"]) {
            self.documents.values_mut().for_each(String::clear);
            self.folders.clear();
        }
        self
    }
}

/// The outcome of `alex` and `robin` writing apart on `base`, with their keys one after the
/// other, or in turns when `first` is `None`. With `at_once` a writer whose actions are all of
/// the part writes them as one entry.
fn outcome(
    base: &Peer,
    reg: &ModuleRegistry,
    actions: [&[Action]; 2],
    first: Option<usize>,
    at_once: bool,
    plate: DocumentId,
) -> Outcome {
    let mut told = Told::new(base, reg);
    let mut peers = [base.fork(1), base.fork(2)];
    if let Some(first) = first {
        for i in 0..6 {
            let pad = Parameter::new(format!("pad_{i}"), "1");
            let pad = ModelingTransaction::SetParameter(pad);
            write(&mut peers[1 - first], reg, Some(&mut told), vec![pad]);
        }
    }
    let mut documents: BTreeMap<DocumentId, String> = places(base, reg)
        .0
        .into_iter()
        .map(|(id, path)| (id, path.unwrap().to_string()))
        .collect();
    let mut entries = BTreeMap::new();
    for (writer, actions) in actions.into_iter().enumerate() {
        let one = at_once && actions.iter().all(|action| action.is_of_the_part());
        for (n, some) in actions
            .chunks(if one { actions.len() } else { 1 })
            .enumerate()
        {
            let peer = &mut peers[writer];
            let written = Action::write(some, peer, reg, &mut told, writer as u128, plate);
            let Some((key, made)) = written else { continue };
            entries.insert(key, format!("{writer}.{n}"));
            for (i, id) in made.into_iter().enumerate() {
                documents.insert(id, format!("made by {writer}.{n}.{i}"));
            }
        }
    }
    let [alex, robin] = &mut peers;
    alex.receive(robin, reg);
    robin.receive(alex, reg);
    if first.is_none() {
        assert_alike(alex, robin, reg);
    }
    assert_eq!(alex.data(reg), robin.data(reg));
    let lost = alex.lost(reg);
    let wrong = told.wrong(alex, reg, &lost);
    assert!(wrong.is_empty(), "{actions:?} {first:?}: {wrong:#?}");
    let data = alex.data(reg);
    let (shown, folders) = places(alex, reg);
    Outcome {
        steps: data
            .steps()
            .iter()
            .map(|step| serde_json::to_value(step).unwrap())
            .collect(),
        parameters: data
            .parameters()
            .iter()
            .filter(|p| !p.name.starts_with("pad_"))
            .map(|p| {
                let value = expression::parameter_value(&p.name, data.parameters());
                let value = format!("{value:?}");
                [p.name.clone(), p.expression.text.clone(), value]
            })
            .collect(),
        depth: resolved_depth(&data),
        copies: all_data(alex, reg)
            .into_iter()
            .filter(|(id, _)| documents[id].starts_with("made"))
            .map(|(id, data)| {
                let mut data = json!(data);
                let parameters = data["parameters"].as_array_mut().unwrap();
                parameters.retain(|p| !p["name"].as_str().unwrap().starts_with("pad_"));
                parameters.iter_mut().for_each(|p| p["id"] = Value::Null);
                (documents[&id].clone(), data)
            })
            .collect(),
        documents: shown
            .into_iter()
            .map(|(id, path)| {
                let path = path.unwrap().to_string();
                let unnumbered = ["(2)", "(3)", "(4)", "(5)"]
                    .iter()
                    .find_map(|number| path.strip_suffix(number)?.strip_suffix(' '));
                let path = unnumbered.unwrap_or(&path).to_string();
                (documents[&id].clone(), path)
            })
            .collect(),
        folders,
        lost: lost
            .into_iter()
            .map(|lost| {
                let of_parameter = lost.object.get("parameter").is_some();
                (entries[&lost.entry].clone(), of_parameter)
            })
            .collect(),
    }
}

/// The bracket with a pattern, a sketch at the end, the parameter `h`, a depth typed with `w`
/// and a `Plate` each in the folders `/Old` and `/Stuff`.
fn workshop(reg: &ModuleRegistry) -> (Peer, DocumentId) {
    let mut base = shaped(reg);
    let height = ModelingTransaction::SetParameter(Parameter::new("h", "w + 1"));
    for args in [
        pattern(PATTERN, 3),
        new_step(Uuid::from_u128(4), None),
        height,
        typed_depth("w"),
    ] {
        base.commit(reg, args);
    }
    let (plate, _) = new_part(&mut base, reg, "/Old/Plate");
    new_part(&mut base, reg, "/Stuff/Plate");
    (base, plate)
}

/// The parts of the outcome of `actions` that depend on whose keys are higher, leaving out
/// what both writers decide.
fn differences(
    base: &Peer,
    reg: &ModuleRegistry,
    actions: [&[Action]; 2],
    at_once: bool,
    plate: DocumentId,
) -> Vec<String> {
    let decides = |of: &[Action]| -> BTreeSet<&str> {
        of.iter().flat_map(|a| a.decides()).copied().collect()
    };
    let mut both = &decides(actions[0]) & &decides(actions[1]);
    let each = |does: fn(&Action) -> bool| actions.map(|of| of.iter().any(does));
    let deletes = each(|action| matches!(action, Action::DeleteW));
    if deletes == [true; 2] && each(|action| matches!(action, Action::SetW(_))) != [false; 2] {
        both.insert("w");
    }
    let adds = each(|action| matches!(action, Action::AddGap(_)));
    // One without a parameter `gap` deletes or renames none.
    let parts = actions.map(|of| {
        use Action::{AddGap, DeleteGap, RenameGap, RenameHeightToGap};
        let added = of.iter().skip_while(|action| !matches!(action, AddGap(_)));
        let mut parts = added.filter(|action| matches!(action, DeleteGap | RenameGap));
        parts.next().is_some() || of.contains(&RenameHeightToGap)
    });
    if adds == [true; 2] && parts == [false; 2] {
        both.insert("value of gap");
    }
    // An edit of a line or a fillet whose own writer then deletes an end of the line, the fillet
    // or a curve it trims is listed in some key orders.
    let cut = |of: &[Action]| {
        use Action::{Corner, DeleteCorner, DeleteCurve, DeletePoint, HoldDrawn};
        matches!(
            of,
            [HoldDrawn, DeletePoint] | [Corner(_), DeletePoint | DeleteCurve(1) | DeleteCorner]
        )
    };
    let [one, other, turns] = [Some(0), Some(1), None].map(|first| {
        let outcome = outcome(base, reg, actions, first, at_once, plate);
        let mut outcome = outcome.without(&both);
        if actions.into_iter().any(cut) {
            outcome.lost.clear();
        }
        outcome
    });
    [("reversed", other), ("in turns", turns)]
        .iter()
        .filter(|(_, other)| one != *other)
        .map(|(order, other)| {
            let mut parts = String::new();
            if one.steps != other.steps {
                let ids = |of: &Outcome| -> Vec<String> {
                    of.steps.iter().map(|step| step["id"].to_string()).collect()
                };
                parts += &format!("\n  steps {:?}\n  or {:?}", ids(&one), ids(other));
                for (a, b) in one.steps.iter().zip(&other.steps) {
                    if a["id"] == b["id"] && a != b {
                        parts += &format!("\n  step {a}\n  or {b}");
                    }
                }
            }
            if one.parameters != other.parameters {
                let (a, b) = (&one.parameters, &other.parameters);
                parts += &format!("\n  parameters {a:?}\n  or {b:?}");
            }
            if (&one.documents, &one.folders) != (&other.documents, &other.folders) {
                let a = (&one.documents, &one.folders);
                let b = (&other.documents, &other.folders);
                parts += &format!("\n  places {a:?}\n  or {b:?}");
            }
            if one.depth != other.depth || one.copies != other.copies {
                parts += &format!("\n  depth {:?} or {:?}", one.depth, other.depth);
                parts += &format!("\n  copies {:?}\n  or {:?}", one.copies, other.copies);
            }
            if one.lost != other.lost {
                parts += &format!("\n  lost {:?} or {:?}", one.lost, other.lost);
            }
            format!("{actions:?} at once {at_once} {order}:{parts}")
        })
        .collect()
}

/// Every quarter of the pairs of actions, which run beside each other.
fn one_edit_each(quarter: usize) {
    let reg = modules::registry();
    let (base, plate) = workshop(&reg);
    let pairs = ACTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, a)| ACTIONS[i..].iter().map(move |b| (a, b)));
    let mut differ = Vec::new();
    for (a, b) in pairs.skip(quarter).step_by(4) {
        differ.extend(differences(&base, &reg, [&[*a], &[*b]], false, plate));
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

#[test]
fn one_edit_each_ends_the_same_whoever_holds_the_higher_key() {
    one_edit_each(0);
}

#[test]
fn one_edit_each_ends_the_same_whoever_holds_the_higher_key_2() {
    one_edit_each(1);
}

#[test]
fn one_edit_each_ends_the_same_whoever_holds_the_higher_key_3() {
    one_edit_each(2);
}

#[test]
fn one_edit_each_ends_the_same_whoever_holds_the_higher_key_4() {
    one_edit_each(3);
}

/// Sequences that once ended differently, beside the random ones.
#[rustfmt::skip]
const SEQUENCES: [[[Action; 2]; 2]; 40] = {
    use Action::{
        AddGap, BeforeFillet, Corner, DeleteCorner, DeletePattern, MoveCorner, ReleaseCorner, RenameGap, Sides, TakeSides, Create, CreateFolder, DeleteCurve, DeleteFillet, DeleteFolder,
        DeleteGap, DeleteSides, DeleteTail, DeleteW, Depth, DepthFromGap, DepthFromW, FilletLast, MoveFolder, MovePlate, Pattern, Radius,
        RenameHeightToGap, RenameHeightToW, RenameW, SetW, TailBeforeFillet,
    };
    [
        [[Create("/Stuff/Plate"), DeleteFolder("/Old")], [MoveFolder("/Old", "/Parts"), CreateFolder("/Old/Sub")]],
        [[DeleteFolder("/Stuff"), MoveFolder("/Old", "/Stuff/Old")], [Create("/Old/Pin"), SetW("12")]],
        [[DeleteFolder("/Stuff"), MoveFolder("/Old", "/Stuff/Old")], [CreateFolder("/Old/Sub"), MoveFolder("/Stuff", "/Parts")]],
        [[DeleteFolder("/Stuff"), DeleteFolder("/Old")], [MoveFolder("/Old", "/Stuff/Old"), CreateFolder("/Old/Sub")]],
        [[CreateFolder("/Parts"), DeleteFolder("/Stuff")], [MoveFolder("/Stuff", "/Parts"), Pattern(4)]],
        [[MoveFolder("/Stuff", "/Parts"), MovePlate("/Stuff")], [Radius(2.0), MoveFolder("/Stuff", "/Parts")]],
        [[DeleteFolder("/Stuff"), Create("/Stuff/Plate")], [FilletLast, MoveFolder("/Stuff", "/Parts")]],
        [[DeleteFolder("/Parts"), MoveFolder("/Stuff", "/Parts")], [MoveFolder("/Stuff", "/Parts"), MovePlate("/Stuff")]],
        [[FilletLast, MoveFolder("/Old", "/Stuff/Old")], [DeleteFolder("/Old"), Create("/Old/Pin")]],
        [[RenameW("wide"), MoveFolder("/Old", "/Parts")], [Create("/Parts/Plate"), DeleteFolder("/Old")]],
        [[TailBeforeFillet, BeforeFillet], [Pattern(5), FilletLast]],
        [[TailBeforeFillet, DeleteCurve(1)], [FilletLast, DeleteTail]],
        [[RenameW("width"), DeleteW], [DeleteW, AddGap("7")]],
        [[SetW("12"), DeleteW], [Depth(8.0), DeleteW]],
        [[SetW("11"), DeleteW], [RenameW("wide"), DeleteW]],
        [[RenameW("wide"), SetW("12")], [DeleteCurve(1), DeleteW]],
        [[RenameHeightToGap, DeleteW], [RenameW("width"), DepthFromW]],
        [[FilletLast, BeforeFillet], [MoveFolder("/Old", "/Stuff/Old"), FilletLast]],
        [[FilletLast, BeforeFillet], [DeleteFillet, SetW("12")]],
        [[MoveFolder("/Old", "/Parts"), DeleteFolder("/Stuff")], [CreateFolder("/Old/Sub"), MoveFolder("/Stuff", "/Parts")]],
        [[Create("/Old/Pin"), MoveFolder("/Old", "/Stuff/Old")], [DeleteFolder("/Old"), FilletLast]],
        [[MoveFolder("/Stuff", "/Parts"), Create("/Old/Pin")], [MoveFolder("/Old", "/Stuff/Old"), DeleteFolder("/Stuff")]],
        [[DeleteFolder("/Stuff"), MoveFolder("/Old", "/Parts")], [MoveFolder("/Stuff", "/Parts"), CreateFolder("/Old/Sub")]],
        [[CreateFolder("/Old/Sub"), MoveFolder("/Old", "/Stuff/Old")], [MoveFolder("/Stuff", "/Parts"), DeleteFolder("/Old")]],
        [[CreateFolder("/Old/Sub"), DeleteFolder("/Old")], [MoveFolder("/Old", "/Parts"), MovePlate("/Stuff")]],
        [[DeleteW, RenameHeightToW], [Depth(8.0), DeleteW]],
        [[DeleteW, RenameHeightToW], [RenameW("wide"), SetW("12")]],
        [[RenameW("width"), RenameHeightToW], [RenameW("wide"), SetW("12")]],
        [[RenameW("width"), RenameHeightToW], [Depth(8.0), DeleteW]],
        [[DeleteW, Radius(2.0)], [RenameW("width"), DeleteW]],
        [[AddGap("7"), DeleteGap], [AddGap("5"), DepthFromGap]],
        [[AddGap("7"), RenameGap], [AddGap("5"), DepthFromGap]],
        [[RenameHeightToGap, SetW("12")], [AddGap("5"), DepthFromGap]],
        [[AddGap("7"), DeleteGap], [RenameHeightToGap, DepthFromGap]],
        [[TakeSides, Depth(8.0)], [Sides(8), Sides(4)]],
        [[Sides(4), TakeSides], [Sides(8), DeleteSides]],
        [[ReleaseCorner, SetW("12")], [Corner(3.0), Corner(4.0)]],
        [[DeleteCurve(1), DeletePattern], [Corner(3.0), ReleaseCorner]],
        [[TakeSides, MoveCorner], [Sides(8), Sides(4)]],
        [[DeleteCurve(1), SetW("12")], [Corner(3.0), DeleteCorner]],
    ]
};

#[test]
fn sequences_that_once_differed_end_the_same_whoever_holds_the_higher_keys() {
    let reg = modules::registry();
    let (base, plate) = workshop(&reg);
    let mut differ = Vec::new();
    for [a, b] in &SEQUENCES {
        for at_once in [false, true] {
            differ.extend(differences(&base, &reg, [a, b], at_once, plate));
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

fn two_edits_each(seed: u64) {
    let reg = modules::registry();
    let (base, plate) = workshop(&reg);
    let mut rng = Rng(seed);
    let mut differ = Vec::new();
    for _ in 0..150 {
        let mut two = || [*rng.pick(&ACTIONS), *rng.pick(&ACTIONS)];
        let (a, b) = (two(), two());
        let at_once = rng.below(2) == 0;
        differ.extend(differences(&base, &reg, [&a, &b], at_once, plate));
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

#[test]
fn two_edits_each_end_the_same_whoever_holds_the_higher_keys() {
    two_edits_each(7);
}

#[test]
fn two_other_edits_each_end_the_same_whoever_holds_the_higher_keys() {
    two_edits_each(8);
}
