//! Entries no build wrote: args of every kind made from a seed, and entries of the baselines
//! with their numbers, texts, ids and lists changed. Two peers receive them in different
//! orders. Nothing panics, both refuse, hold aside and show the same, and a saved copy shows
//! it too (`docs/specs/sync.md` section 7).
//!
//! `CADARA_FUZZ_SEED=7 CADARA_FUZZ_ROUNDS=500 cargo nextest run -p modules --test
//! received_entries --run-ignored only --no-capture` runs longer and builds what comes out. It
//! prints each seed first, so a crash of the kernel tells its seed too. What a round writes
//! also depends on the kinds of values the rounds before it made, so a failing one comes back
//! only with the seed and the rounds of the run it failed in.

#[path = "common/made.rs"]
mod made;
#[path = "common/outside_tool.rs"]
mod outside_tool;

use assembly_module::AssemblyModule;
use made::{Maker, Rng, TEXTS};
use model_cache::ModelCache;
use modeling_module::operation::gear::{Gear, GearCenter, GearType};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::step_error::GearError;
use modeling_module::ModelingModule;
use module::{DataSection, Module};
use project::{
    BranchId, Change, DataId, LogEntry, LogKey, LogPayload, ModuleRegistry, Project, ProjectView,
    SessionId, UserId,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use uuid::Uuid;

/// The seed of the first round of the normal run.
const SEED: u64 = 0x5eed_2026_1223;

/// The entries of one round.
const ENTRIES: usize = 60;

/// Set in the process that builds, which its test starts of itself.
const CHILD: &str = "CADARA_FUZZ_CHILD";

/// What that process says once every round went well.
const DONE: &str = "Every round went well.";

/// The most memory the process that builds takes, in MB. A round takes far less.
const MOST_MEMORY: usize = 4_096;

/// The rounds whose build runs, also those left behind.
static BUILDING: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());

/// A baseline with parts and an assembly.
const PARTS_AND_ASSEMBLY: &str = "door-on-two-hinges";

const BASELINES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cadara/tests/data/baselines"
);

type Args<M> = <<M as Module>::PersistentData as DataSection>::Args;
type UserArgs<M> = <<M as Module>::PersistentUserData as DataSection>::Args;

/// Every baseline with its name, in name order.
fn baselines() -> Vec<(String, Vec<u8>)> {
    let files = std::fs::read_dir(BASELINES).unwrap();
    let paths = files.map(|file| file.unwrap().path());
    let mut out: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|e| e == "cadara"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(path).unwrap())
        })
        .collect();
    out.sort();
    out
}

/// Tells the seed of the round a panic ends.
struct Round {
    seed: u64,
    base: String,
}

impl Drop for Round {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("The round with seed {} on {} failed.", self.seed, self.base);
        }
    }
}

/// A peer writing entries by hand, each naming its last one.
struct Stranger {
    user: UserId,
    session: SessionId,
    last: LogKey,
}

impl Stranger {
    fn new(rng: &mut Rng, base: &Project, reg: &ModuleRegistry, to: &mut Delivered) -> Self {
        let last = base.log().last().unwrap().key();
        let mut out = Self {
            user: UserId::from_uuid(id(rng)),
            session: SessionId::from_uuid(id(rng)),
            last,
        };
        out.start(rng, reg, to);
        out
    }

    /// Starts a new session after the last entry the peers took.
    fn start(&mut self, rng: &mut Rng, reg: &ModuleRegistry, to: &mut Delivered) {
        self.session = SessionId::from_uuid(id(rng));
        let start = LogPayload::NewSession {
            user: self.user,
            branch: BranchId::main(),
            root: None,
            name: None,
        };
        assert!(self.write(None, start, None, reg, to));
    }

    /// Writes one entry that saw this peer's last and `other`. Whether the first peer took it.
    fn write(
        &mut self,
        scope: Option<DataId>,
        payload: LogPayload,
        other: Option<LogKey>,
        reg: &ModuleRegistry,
        to: &mut Delivered,
    ) -> bool {
        let seen: BTreeSet<LogKey> = [Some(self.last), other].into_iter().flatten().collect();
        let key = LogKey {
            lamport: seen.last().unwrap().lamport + 1,
            session: self.session,
        };
        let entry = LogEntry::new(key, 0, scope, Some(seen.into_iter().collect()), payload);
        // As a peer reads it: a number JSON can't hold comes out as null.
        let Ok(mut read) = LogEntry::read_all(&serde_json::to_vec(&[entry]).unwrap(), reg) else {
            return false;
        };
        let entry = read.pop().unwrap();
        to.first.receive(std::slice::from_ref(&entry), reg);
        to.entries.push(entry);
        let taken = to.first.log().iter().any(|e| e.key() == key);
        if taken {
            self.last = key;
        }
        taken
    }
}

fn id(rng: &mut Rng) -> Uuid {
    Uuid::from_u64_pair(rng.next(), rng.next())
}

/// The first peer, which receives every entry as it is written, and what it received.
struct Delivered {
    first: Project,
    entries: Vec<LogEntry>,
}

/// Every text of `value` that is an id, and every other text.
fn texts_of(value: &Value, ids: &mut BTreeSet<Uuid>, texts: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => match text.parse() {
            Ok(id) => {
                ids.insert(id);
            }
            Err(_) if text.len() < 200 => {
                texts.insert(text.clone());
            }
            Err(_) => {}
        },
        Value::Array(items) => items.iter().for_each(|v| texts_of(v, ids, texts)),
        Value::Object(fields) => fields.values().for_each(|v| texts_of(v, ids, texts)),
        _ => {}
    }
}

/// The number of values in `value`, itself included.
fn size(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(size).sum(),
        Value::Object(fields) => fields.values().map(size).sum(),
        _ => 0,
    }
}

/// Changes one of the values in `value`, the one `at` counted depth first. Whether it was there.
fn change(value: &mut Value, at: &mut usize, rng: &mut Rng, maker: &Maker) -> bool {
    if *at == 0 {
        spoil(value, rng, maker);
        return true;
    }
    *at -= 1;
    match value {
        Value::Array(items) => items.iter_mut().any(|v| change(v, at, rng, maker)),
        Value::Object(fields) => fields.values_mut().any(|v| change(v, at, rng, maker)),
        _ => false,
    }
}

fn spoil(value: &mut Value, rng: &mut Rng, maker: &Maker) {
    match value {
        Value::Number(number) if number.is_f64() => *value = json!(rng.number()),
        Value::Number(_) => *value = json!(*rng.pick(&[0, 1, 2, 10, 5_000, u32::MAX])),
        Value::Bool(set) => *set = !*set,
        Value::String(text) if text.parse::<Uuid>().is_ok() => {
            *text = rng.pick(&maker.ids).to_string();
        }
        Value::String(text) => match rng.below(4) {
            0 => *text = text.repeat(200),
            1 => *text = rng.pick(&maker.texts).clone(),
            _ => *text = (*rng.pick(&TEXTS)).to_string(),
        },
        Value::Array(items) if !items.is_empty() => {
            let item = rng.pick(items).clone();
            match rng.below(5) {
                0 => items.clear(),
                1 => items.reverse(),
                2 => items.truncate(items.len() / 2),
                3 => items.extend(vec![item; 50]),
                _ => items.push(item),
            }
        }
        _ => *value = Value::Null,
    }
}

/// The args of a transaction of `M` in `value`, changed in one to three places.
fn changed<A: serde::de::DeserializeOwned>(
    value: &Value,
    rng: &mut Rng,
    maker: &Maker,
) -> Option<A> {
    (0..20).find_map(|_| {
        let mut value = value.clone();
        for _ in 0..=rng.below(3) {
            let mut at = 1 + rng.below(size(&value));
            change(&mut value, &mut at, rng, maker);
        }
        serde_json::from_value(value).ok()
    })
}

/// The data of a base with the args its log wrote to it.
struct Target {
    id: DataId,
    assembly: bool,
    written: Vec<Value>,
}

impl Target {
    /// Args for this data, made up or changed from those of its log.
    fn args(&self, rng: &mut Rng, maker: &mut Maker) -> Change {
        if self.assembly {
            self.args_of::<AssemblyModule>(rng, maker)
        } else {
            self.args_of::<ModelingModule>(rng, maker)
        }
    }

    fn args_of<M: Module>(&self, rng: &mut Rng, maker: &mut Maker) -> Change {
        if !self.written.is_empty() && rng.below(2) == 0 {
            if let Some(args) = changed::<Args<M>>(rng.pick(&self.written), rng, maker) {
                return Change::new_transaction::<M>(self.id, args);
            }
        }
        let args = maker.make::<Args<M>>(rng);
        if rng.below(16) == 0 {
            let target = json!([rng.pick(&maker.ids), "name"]);
            return Change::new_choice::<M>(self.id, target, vec![], args);
        }
        Change::new_transaction::<M>(self.id, args)
    }

    fn user_args(&self, rng: &mut Rng, maker: &mut Maker) -> Change {
        if self.assembly {
            let args = maker.make::<UserArgs<AssemblyModule>>(rng);
            Change::new_user_transaction::<AssemblyModule>(self.id, args)
        } else {
            let args = maker.make::<UserArgs<ModelingModule>>(rng);
            Change::new_user_transaction::<ModelingModule>(self.id, args)
        }
    }
}

/// The parts and assemblies of `base`.
fn targets(base: &Project, view: &ProjectView) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    for entry in base.log() {
        let LogPayload::Changes(changes) = entry.payload() else {
            continue;
        };
        for change in changes {
            let Change::Transaction { id, args } = change else {
                continue;
            };
            let assembly = view.open_data_by_id::<AssemblyModule>(*id).is_some();
            if !assembly && view.open_data_by_id::<ModelingModule>(*id).is_none() {
                continue;
            }
            let args = serde_json::to_value(args).unwrap()["data"].take();
            match out.iter_mut().find(|target| target.id == *id) {
                Some(target) => target.written.push(args),
                None => out.push(Target {
                    id: *id,
                    assembly,
                    written: vec![args],
                }),
            }
        }
    }
    out
}

/// What a peer shows, without who looks at it.
fn shown(project: &Project, reg: &ModuleRegistry) -> Value {
    let main = BranchId::main();
    let view = project.create_view(reg).unwrap();
    let mut json = serde_json::to_value(&view).unwrap();
    json.as_object_mut().unwrap().remove("user");
    json!({
        "view": json,
        "reports": format!("{:?}", view.reports()),
        "items": format!("{:?}", project.review_items(reg, main).unwrap()),
        "lost": format!("{:?}", project.lost_edits(reg, main).unwrap()),
    })
}

/// Reads what the panels read of each part and assembly.
fn read_values(view: &ProjectView) {
    for data in view.open_data_by_type::<ModelingModule>() {
        for step in data.persistent.steps() {
            let _ = data.persistent.resolve(step, &[]);
        }
    }
}

fn keys<'a>(entries: impl Iterator<Item = &'a LogEntry>) -> BTreeSet<LogKey> {
    entries.map(LogEntry::key).collect()
}

/// How a round runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Short,
    /// Until every variant of every enum in the args was made.
    EveryKind,
    /// Builds what comes out.
    Built,
}

/// Runs the round of `seed`. How many entries were written and taken.
fn round(seed: u64, maker: &mut Maker, reg: &ModuleRegistry, run: Run) -> (usize, usize) {
    let mut bases = baselines();
    if run == Run::EveryKind {
        bases.retain(|(name, _)| name == PARTS_AND_ASSEMBLY);
    }
    let (name, archive) = &bases[usize::try_from(seed).unwrap() % bases.len()];
    let round = Round {
        seed,
        base: name.clone(),
    };
    if run == Run::Built {
        println!("The round with seed {} on {}", round.seed, round.base);
    }
    let mut rng = Rng(seed);
    let base = outside_tool::open(archive);
    let view = base.create_view(reg).unwrap();
    let targets = targets(&base, &view);
    if run == Run::EveryKind {
        assert!(targets.iter().any(|t| t.assembly) && targets.iter().any(|t| !t.assembly));
    }
    let (mut ids, mut texts) = (BTreeSet::new(), BTreeSet::new());
    for json in [
        serde_json::to_value(&view).unwrap(),
        serde_json::to_value(base.log()).unwrap(),
    ] {
        texts_of(&json, &mut ids, &mut texts);
    }
    maker.ids = ids.into_iter().collect();
    maker.texts = texts.into_iter().collect();

    let mut to = Delivered {
        first: base.fork_replica(UserId::from_uuid(id(&mut rng))),
        entries: Vec::new(),
    };
    let mut strangers = [
        Stranger::new(&mut rng, &base, reg, &mut to),
        Stranger::new(&mut rng, &base, reg, &mut to),
    ];
    let (mut written, mut taken) = (0, 0);
    while written < ENTRIES || run == Run::EveryKind && !maker.missing().is_empty() {
        written += 1;
        assert!(written < 1_000, "Never made: {:?}", maker.missing());
        let target = rng.pick(&targets);
        let payload = match rng.below(8) {
            0 => maker.make::<LogPayload>(&mut rng),
            1 => LogPayload::UserState(vec![target.user_args(&mut rng, maker)]),
            _ => {
                let changes = 0..=rng.below(6);
                LogPayload::Changes(changes.map(|_| target.args(&mut rng, maker)).collect())
            }
        };
        let who = rng.below(2);
        let other = (rng.below(4) == 0).then_some(strangers[1 - who].last);
        let scope = (rng.below(4) > 0).then_some(target.id);
        if strangers[who].write(scope, payload, other, reg, &mut to) {
            taken += 1;
        } else {
            strangers[who].start(&mut rng, reg, &mut to);
        }
        read_values(&to.first.create_view(reg).unwrap());
    }

    let Delivered { first, mut entries } = to;
    for i in (1..entries.len()).rev() {
        entries.swap(i, rng.below(i + 1));
    }
    let mut second = base.fork_replica(UserId::from_uuid(id(&mut rng)));
    let mut rest = entries.as_slice();
    while !rest.is_empty() {
        let (some, more) = rest.split_at((1 + rng.below(20)).min(rest.len()));
        second.receive(some, reg);
        second.create_view(reg).unwrap();
        rest = more;
    }
    assert_eq!(keys(first.log().iter()), keys(second.log().iter()));
    assert_eq!(keys(first.waiting()), keys(second.waiting()));
    let refused = |project: &Project| project.refused().iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(refused(&first), refused(&second));
    let shows = shown(&first, reg);
    assert!(
        shows == shown(&second, reg),
        "The peers show different things."
    );
    let saved = first.to_bytes(reg).unwrap();
    let loaded = Project::from_bytes(&saved, reg).unwrap();
    assert!(
        shows == shown(&loaded, reg),
        "The saved copy shows other things."
    );
    if run == Run::Built {
        build(&round, Arc::new(first.create_view(reg).unwrap()));
    }
    (written, taken)
}

/// A round whose build runs, until it ends or panics.
struct Building(u64);

impl Building {
    fn start(seed: u64) -> Self {
        let mut building = BUILDING.lock().unwrap_or_else(PoisonError::into_inner);
        building.insert(seed);
        Self(seed)
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        let mut building = BUILDING.lock().unwrap_or_else(PoisonError::into_inner);
        building.remove(&self.0);
    }
}

/// The memory this process takes in MB, `None` where the system does not say it. Windows promises
/// memory before it is used and refuses it to every process once all is promised, so there the
/// promised memory counts.
fn memory() -> Option<usize> {
    let stats = memory_stats::memory_stats()?;
    let taken = if cfg!(windows) {
        stats.virtual_mem
    } else {
        stats.physical_mem
    };
    Some(taken / (1024 * 1024))
}

/// Ends this process once it takes more than [`MOST_MEMORY`], and tells the seeds of the builds
/// that ran, since one left behind may be what grew.
fn watch_memory() {
    std::thread::spawn(|| {
        while let Some(taken) = memory() {
            if taken > MOST_MEMORY {
                let building = BUILDING.lock().unwrap_or_else(PoisonError::into_inner);
                println!("The builds with the seeds {building:?} take {taken} MB of memory.");
                std::process::abort();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

/// Builds every document of `view`. One operation of the kernel can take any time, which only
/// the user's Stop ends, so a build that takes a minute is told and left behind.
fn build(round: &Round, view: Arc<ProjectView>) {
    let (told, builds) = std::sync::mpsc::channel();
    let documents = view.documents().count();
    let running = Building::start(round.seed);
    let building = std::thread::spawn(move || {
        let _running = running;
        let cache = ModelCache::new(modules::kinds());
        for document in view.documents() {
            let _ = cache.built(&view, document.primary());
            let _ = told.send(());
        }
    });
    for _ in 0..documents {
        match builds.recv_timeout(Duration::from_secs(60)) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => {
                println!("A build with seed {} did not end in a minute.", round.seed);
                return;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    building.join().unwrap();
}

fn rounds(seeds: impl Iterator<Item = u64>, run: Run) {
    let reg = modules::registry();
    let mut maker = Maker::new(Vec::new(), Vec::new());
    let (mut written, mut taken) = (0, 0);
    for seed in seeds {
        let round = round(seed, &mut maker, &reg, run);
        written += round.0;
        taken += round.1;
    }
    let kinds = maker.count();
    println!("Of {written} entries {taken} were taken, with {kinds} kinds of values.");
    assert!(2 * taken > written, "Too few entries were taken.");
}

#[test]
fn entries_no_build_wrote_end_alike_on_every_peer() {
    rounds(SEED..SEED + 11, Run::Short);
}

#[test]
fn more_entries_no_build_wrote_end_alike_on_every_peer() {
    rounds(SEED + 11..SEED + 21, Run::Short);
}

#[test]
fn args_of_every_kind_end_alike_on_every_peer() {
    rounds(SEED..=SEED, Run::EveryKind);
}

#[test]
#[ignore = "It runs for as many rounds as CADARA_FUZZ_ROUNDS says and builds what comes out."]
fn entries_no_build_wrote_build_or_fail_with_a_reason() {
    if std::env::var_os(CHILD).is_some() {
        let read = |name: &str, or: u64| std::env::var(name).map_or(or, |v| v.parse().unwrap());
        let seed = read("CADARA_FUZZ_SEED", SEED);
        watch_memory();
        rounds(seed..seed + read("CADARA_FUZZ_ROUNDS", 100), Run::Built);
        println!("{DONE}");
        // A build left behind may still run in the kernel, and a process that ends by itself
        // destroys the kernel's statics under it. So the test ends this one.
        let _ = std::io::stdin().read(&mut [0]);
        std::process::abort();
    }
    let name = "entries_no_build_wrote_build_or_fail_with_a_reason";
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([name, "--ignored", "--nocapture"])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let said = BufReader::new(child.stdout.take().unwrap());
    let done = said.lines().map_while(Result::ok).any(|line| {
        println!("{line}");
        line.ends_with(DONE)
    });
    if done {
        child.kill().unwrap();
    }
    let status = child.wait().unwrap();
    assert!(done, "The process that builds ended with {status}.");
}

/// Once such an entry of another person asked for 32 GB, which ended the app.
#[test]
fn a_received_gear_of_too_many_teeth_fails_with_a_reason() {
    let reg = modules::registry();
    let bases = baselines();
    let (_, archive) = bases.iter().find(|(name, _)| name == "Drybox").unwrap();
    let base = outside_tool::open(archive);
    let view = base.create_view(&reg).unwrap();
    let part = targets(&base, &view)
        .into_iter()
        .find(|target| !target.assembly)
        .unwrap()
        .id;
    let step = Uuid::from_u128(1);
    let gear = Gear {
        kind: GearType::Outside,
        center: GearCenter::Origin,
        teeth: 1 << 31,
        module: f64::MIN_POSITIVE,
        width: f64::MAX,
        back: -1e30,
        play: -65.0,
        turn: -20.0,
        new_body: false,
    };
    let create = ModelingTransaction::Create(Create {
        id: step,
        before: None,
        name: "Gear 1".into(),
        operation: ModelingOperation::Gear(gear),
        part_number: None,
        folder: None,
        joins_touching: false,
    });

    let mut rng = Rng(SEED);
    let mut to = Delivered {
        first: base.fork_replica(UserId::from_uuid(id(&mut rng))),
        entries: Vec::new(),
    };
    let mut stranger = Stranger::new(&mut rng, &base, &reg, &mut to);
    let change = Change::new_transaction::<ModelingModule>(part, create);
    let written = LogPayload::Changes(vec![change]);
    assert!(stranger.write(Some(part), written, None, &reg, &mut to));

    let view = Arc::new(to.first.create_view(&reg).unwrap());
    let built = ModelCache::new(modules::kinds())
        .built(&view, part)
        .unwrap();
    let failed: Vec<_> = built.errors.iter().map(|e| (e.step, &e.error)).collect();
    assert_eq!(failed, [(step, &GearError::TooManyTeeth.into())]);
}

/// No baseline holds an entry a peer refuses, so every project written so far can be shared.
#[test]
fn no_baseline_holds_an_entry_past_the_bounds() {
    let reg = modules::registry();
    for (name, archive) in baselines() {
        for entry in outside_tool::open(&archive).log() {
            assert_eq!(entry.past_bounds(&reg), None, "{name} {:?}", entry.key());
        }
    }
}
