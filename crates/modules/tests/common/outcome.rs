//! What a merge has to leave, told from what each entry did in the view of its writer: what
//! nobody removed is there, what somebody removed is gone, and an edit that does not show is a
//! lost edit or lost to one with a higher key.

use crate::peers::{resolved_depth, Peer, CORNER, EXTRUDE, POLYGON, PROJECTED, SKETCH};
use modeling_module::expression;
use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::sketch::{
    projected_point_ids, Sketch, SketchChange, SketchConstraint,
};
use modeling_module::operation::sketch_polygon::{polygon_part, PolygonPart};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use module::DataSection;
use project::{
    Change, EntryDescription, EntryKind, FolderPath, LogEntry, LogKey, LogPayload, LostEdit,
    ModuleRegistry, Path, ViewReport,
};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thing {
    Step(Uuid),
    Parameter(Uuid),
    Constraint(Uuid),
    Curve(Uuid),
    Pattern(Uuid),
    /// The sides of the polygon, also once somebody took control of it.
    Polygon,
    /// The arc of the fillet of the sketch, also once somebody took control of it.
    Fillet,
}

type Things = BTreeMap<Thing, BTreeMap<&'static str, String>>;

/// The sides of the polygon and the arc `arc` of the fillet with its radius.
fn owned(sketch: &Sketch, arc: Option<Uuid>) -> Things {
    let mut owned = Things::new();
    let drawn = |id: Uuid| sketch.entities.iter().any(|(other, _)| *other == id);
    let is_side = |k: &u32| drawn(polygon_part(POLYGON, PolygonPart::Side(*k)));
    let sides = (0..20).filter(is_side).count();
    if sides > 0 {
        let fields = BTreeMap::from([("sides", sides.to_string())]);
        owned.insert(Thing::Polygon, fields);
    }
    if let Some(arc) = arc.filter(|arc| drawn(*arc)) {
        let radius = sketch.constraints.iter().find_map(|(_, c)| match c {
            SketchConstraint::Radius { entity, value } if *entity == arc => Some(value),
            _ => None,
        });
        let fields = radius.map(|radius| ("size", radius.to_string()));
        owned.insert(Thing::Fillet, fields.into_iter().collect());
    }
    owned
}

/// What a part holds with its values, those of an expression left out. The fillet of the sketch
/// draws `arc`.
fn things(data: &PersistentData, arc: Option<Uuid>) -> Things {
    let mut things = Things::new();
    for step in data.steps() {
        let mut fields = BTreeMap::from([("name", step.name.clone())]);
        match &step.operation {
            ModelingOperation::Extrude(extrude) => {
                let typed = !step.expressions.is_empty();
                if let (ExtrudeExtent::Blind { depth }, false) = (&extrude.extent, typed) {
                    fields.insert("depth", depth.to_string());
                }
            }
            ModelingOperation::Fillet(fillet) => {
                fields.insert("radius", fillet.radius.to_string());
            }
            ModelingOperation::Sketch(sketch) if step.id == SKETCH => {
                // Those of the polygon and the fillet have ids of their own.
                let is_drawn = |id: &Uuid| Some(*id) != arc && id.as_u128() < 1_000_000;
                let constraints = sketch.constraints.iter().filter(|(id, _)| is_drawn(id));
                let curves = sketch.entities.iter().filter(|(id, _)| {
                    let polygon = polygon_part(POLYGON, PolygonPart::Corner(0)).as_u128();
                    Some(*id) != arc && id.as_u128() >> 18 != polygon >> 18
                });
                things.extend(owned(sketch, arc));
                things.extend(constraints.map(|(id, constraint)| {
                    let on = serde_json::to_string(constraint).unwrap();
                    (Thing::Constraint(*id), BTreeMap::from([("points", on)]))
                }));
                things.extend(curves.map(|(id, curve)| {
                    let points = curve.points().into_iter().map(|id| id.to_string());
                    let fields = BTreeMap::from([("points", points.collect::<String>())]);
                    (Thing::Curve(*id), fields)
                }));
                things.extend(sketch.patterns.iter().map(|(id, pattern)| {
                    let fields = BTreeMap::from([("kind", format!("{:?}", pattern.kind))]);
                    (Thing::Pattern(*id), fields)
                }));
            }
            _ => {}
        }
        things.insert(Thing::Step(step.id), fields);
    }
    for parameter in data.parameters().iter() {
        let mut fields = BTreeMap::from([("name", parameter.name.clone())]);
        let text = &parameter.expression.text;
        // A text with names in it changes with them.
        if text.parse::<f64>().is_ok() {
            fields.insert("text", text.clone());
        }
        things.insert(Thing::Parameter(parameter.id), fields);
    }
    things
}

/// What one entry did in the view of its writer.
#[derive(Debug, Default)]
struct Did {
    made: Things,
    removed: BTreeSet<Thing>,
    /// The points it deleted, which take every curve and constraint on them along.
    points: BTreeSet<String>,
    /// The values it set, `None` for one an expression gives.
    set: BTreeMap<(Thing, &'static str), Option<String>>,
    /// The names it wrote parameters under.
    named: BTreeSet<String>,
    /// Whether it took a curve the fillet trims.
    trims: bool,
    /// The parameters it gave a value.
    valued: BTreeSet<Thing>,
    /// Whether it typed the depth or removed its expression.
    expression: bool,
    /// For a depth it typed, the depth its writer saw with the parameters that depends on.
    typed: Option<(Result<f64, String>, BTreeSet<Thing>)>,
}

/// The depth an expression gives and the parameters it is made from.
fn typed_depth(data: &PersistentData) -> Option<(Result<f64, String>, BTreeSet<Thing>)> {
    let step = data.steps().iter().find(|step| step.id == EXTRUDE)?;
    let mut names = expression::names(&step.expressions.first()?.1.text);
    let mut uses = BTreeSet::new();
    while let Some(name) = names.pop() {
        let mut parameters = data.parameters().iter();
        if let Some(p) = parameters.find(|p| p.name == name) {
            if uses.insert(Thing::Parameter(p.id)) {
                names.extend(expression::names(&p.expression.text));
            }
        }
    }
    Some((resolved_depth(data), uses))
}

impl Did {
    /// Goes on with the transaction `args`, which turned `before` into `after`.
    fn go_on(&mut self, args: &ModelingTransaction, before: &Things, after: &Things) {
        for (thing, fields) in after {
            let Some(old) = before.get(thing) else {
                // A pattern makes curves of its own.
                let drawn = matches!(args, ModelingTransaction::Edit {
                    change: ModelingChange::Sketch(SketchChange::AddEntity { id, .. }),
                    ..
                } if *thing == Thing::Curve(*id));
                if drawn || !matches!(thing, Thing::Curve(_)) {
                    self.made.insert(*thing, fields.clone());
                }
                continue;
            };
            for (field, value) in fields {
                let changed = old.get(field) != Some(value);
                // An edit to the value it shows can still decide against another one.
                let wrote = match args {
                    ModelingTransaction::SetParameter(p) => {
                        *field == "text" && fields.get("name") == Some(&p.name)
                    }
                    ModelingTransaction::DeleteParameter { .. } => false,
                    ModelingTransaction::RenameParameter { .. } => changed && *field == "name",
                    ModelingTransaction::Edit {
                        change: ModelingChange::Sketch(SketchChange::SetPattern { id, .. }),
                        ..
                    } if *thing == Thing::Pattern(*id) => true,
                    ModelingTransaction::Edit {
                        change: ModelingChange::Sketch(SketchChange::SetPolygon { .. }),
                        ..
                    } if *thing == Thing::Polygon => true,
                    ModelingTransaction::Edit { step_id, .. }
                        if *thing == Thing::Step(*step_id) =>
                    {
                        *field != "name"
                    }
                    _ => changed,
                };
                if !wrote {
                    continue;
                }
                if let Some(made) = self.made.get_mut(thing) {
                    made.insert(field, value.clone());
                } else {
                    self.set.insert((*thing, field), Some(value.clone()));
                }
            }
        }
        for thing in before.keys().filter(|thing| !after.contains_key(thing)) {
            self.set.retain(|(of, _), _| of != thing);
            self.trims |= matches!(thing, Thing::Curve(_)) && after.contains_key(&Thing::Fillet);
            if self.made.remove(thing).is_none() {
                self.removed.insert(*thing);
            }
        }
        match args {
            // It shows once no expression gives the depth.
            ModelingTransaction::Edit {
                step_id,
                change:
                    ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
            } => {
                let typed = !after[&Thing::Step(*step_id)].contains_key("depth");
                let depth = (!typed).then(|| depth.to_string());
                self.set.insert((Thing::Step(*step_id), "depth"), depth);
            }
            ModelingTransaction::Edit {
                change: ModelingChange::Sketch(SketchChange::DeletePoint { id }),
                ..
            } => {
                self.points.insert(id.to_string());
            }
            ModelingTransaction::Edit {
                change: ModelingChange::Sketch(SketchChange::DeleteEntity { id: PROJECTED }),
                ..
            } => {
                let points = projected_point_ids(PROJECTED);
                self.points.extend(points.map(|id| id.to_string()));
            }
            ModelingTransaction::SetParameter(p) => {
                self.named.insert(p.name.clone());
            }
            ModelingTransaction::SetExpression { step_id, .. } => {
                self.set.insert((Thing::Step(*step_id), "depth"), None);
                self.expression |= *step_id == EXTRUDE;
            }
            _ => {}
        }
    }
}

/// What the entries of a run did, beginning with a base every writer had.
#[derive(Debug)]
pub struct Told {
    base: Things,
    /// The arc of the fillet of the sketch.
    arc: Option<Uuid>,
    /// The entries that made the base.
    before: Vec<LogKey>,
    did: BTreeMap<LogKey, Did>,
}

impl Told {
    pub fn new(base: &Peer, reg: &ModuleRegistry) -> Self {
        let fillet = base.sketch(reg).fillet(CORNER).cloned();
        let arc = fillet.map(|fillet| fillet.corners[0].curve);
        Self {
            base: things(&base.data(reg), arc),
            arc,
            before: base.project.log().iter().map(LogEntry::key).collect(),
            did: BTreeMap::new(),
        }
    }

    /// Notes the entry at `key`, whose writer had `data` and wrote `all`.
    pub fn note(&mut self, key: LogKey, all: &[ModelingTransaction], mut data: PersistentData) {
        let mut did = Did::default();
        for args in all {
            let before = things(&data, self.arc);
            data.apply(args.clone());
            did.go_on(args, &before, &things(&data, self.arc));
            if let ModelingTransaction::SetParameter(set) = args {
                let mut parameters = data.parameters().iter();
                let set = parameters.find(|p| p.name == set.name);
                did.valued.extend(set.map(|p| Thing::Parameter(p.id)));
            }
        }
        did.typed = did.expression.then(|| typed_depth(&data)).flatten();
        self.did.insert(key, did);
    }

    /// What of the outcome `peer` shows, with its lost edits `lost`, is wrong.
    pub fn wrong(&self, peer: &Peer, reg: &ModuleRegistry, lost: &[LostEdit]) -> Vec<String> {
        let history = peer.project.history(reg).unwrap();
        let entries = history.entries().iter();
        let effective: BTreeSet<LogKey> = entries
            .filter(|entry| matches!(entry.kind, EntryKind::Edit { undone: false, .. }))
            .map(|entry| entry.key)
            .collect();
        let undone = |entry: &EntryDescription| {
            let edit = matches!(entry.kind, EntryKind::Edit { undone: true, .. });
            edit && self.before.contains(&entry.key)
        };
        // Without one of the entries that made it the base is another one.
        let base = if history.entries().iter().any(undone) {
            &Things::new()
        } else {
            &self.base
        };
        let mut merge = Merge {
            base,
            first: &self.base,
            did: (self.did.iter().filter(|(key, _)| effective.contains(key))).collect(),
            all: &self.did,
            had: had(peer),
            undos: (peer.project.log().iter())
                .filter(|entry| matches!(entry.payload(), LogPayload::Undo))
                .map(LogEntry::key)
                .collect(),
            shown: things(&peer.data(reg), self.arc),
            lost: lost.to_vec(),
            reports: peer.reports(reg),
            wrong: Vec::new(),
        };
        merge.check_there();
        merge.check_shown();
        if !base.is_empty() {
            merge.check_depth(&peer.data(reg));
        }
        merge.check_folders(peer, reg, &effective);
        merge.wrong
    }
}

/// The entries each writer had.
fn had(peer: &Peer) -> BTreeMap<LogKey, BTreeSet<LogKey>> {
    let mut log: Vec<_> = peer.project.log().iter().collect();
    log.sort_by_key(|entry| entry.key());
    let mut had: BTreeMap<LogKey, BTreeSet<LogKey>> = BTreeMap::new();
    for entry in log {
        let mut before = BTreeSet::new();
        for key in entry.seen().expect("an entry of version 2") {
            before.insert(*key);
            before.extend(had[key].iter().copied());
        }
        had.insert(entry.key(), before);
    }
    had
}

/// The entry that set a field and the value, `None` for one an expression gives.
type Write<'a> = (LogKey, Option<&'a String>);

/// The entries in effect at the end of a merge with what the peer shows.
struct Merge<'a> {
    base: &'a Things,
    /// The base, also when an entry that made it is undone.
    first: &'a Things,
    did: BTreeMap<&'a LogKey, &'a Did>,
    /// The entries that made the parameters, also those that are undone.
    all: &'a BTreeMap<LogKey, Did>,
    had: BTreeMap<LogKey, BTreeSet<LogKey>>,
    undos: Vec<LogKey>,
    shown: Things,
    lost: Vec<LostEdit>,
    reports: Vec<ViewReport>,
    wrong: Vec<String>,
}

impl Merge<'_> {
    fn is_lost(&self, key: &LogKey, thing: Thing) -> bool {
        let of = |object: &serde_json::Value, field: &str, id: Uuid| {
            object[field].as_str() == Some(id.to_string().as_str())
        };
        self.lost.iter().any(|lost| {
            let object = &lost.object;
            // Everything in the sketch is lost with its step.
            let whole = of(object, "step", SKETCH) && object.get("sketch").is_none();
            lost.entry == *key
                && match thing {
                    Thing::Curve(_)
                    | Thing::Constraint(_)
                    | Thing::Fillet
                    | Thing::Pattern(_)
                    | Thing::Polygon
                        if whole =>
                    {
                        true
                    }
                    Thing::Step(id) => of(object, "step", id) && object.get("sketch").is_none(),
                    Thing::Parameter(_) => object.get("parameter").is_some(),
                    // Lost with what it was drawn on or holds.
                    // A radius is set with the points and the constraint of the fillet.
                    Thing::Curve(_) | Thing::Constraint(_) | Thing::Fillet => {
                        object.get("sketch").is_some()
                    }
                    Thing::Pattern(id) => of(object, "sketch", id),
                    Thing::Polygon => of(object, "sketch", POLYGON),
                }
        })
    }

    /// Whether the writer of `key` did not see what `maker` made, or can have seen it undone.
    fn is_apart(&self, maker: &LogKey, key: &LogKey) -> bool {
        let had = &self.had[key];
        let mut undos = self.undos.iter();
        !had.contains(maker)
            || undos.any(|by| by.session == maker.session && by > maker && had.contains(by))
    }

    /// The entries that made the parameter `thing`, with the names they wrote parameters under.
    /// `None` stands for the base.
    fn made_under(&self, thing: Thing) -> Vec<(Option<LogKey>, BTreeSet<String>)> {
        let base = self.first.get(&thing).map(|fields| fields["name"].clone());
        let did = self.all.iter();
        let made = did.filter(|(_, did)| did.made.contains_key(&thing));
        base.map(|name| (None, BTreeSet::from([name])))
            .into_iter()
            .chain(made.map(|(key, did)| (Some(*key), did.named.clone())))
            .collect()
    }

    /// The parameters made apart from `thing` under a name it was made under, which are one with
    /// it as long as both have it. One of the base can have been undone for the writer of the
    /// other.
    fn made_as_one(&self, thing: Thing) -> Vec<Thing> {
        let parameters: BTreeSet<Thing> = (self.all.values())
            .flat_map(|did| did.made.keys())
            .chain(self.first.keys())
            .filter(|thing| matches!(thing, Thing::Parameter(_)))
            .copied()
            .collect();
        if !parameters.contains(&thing) {
            return Vec::new();
        }
        let undone = |key: &LogKey| self.undos.iter().any(|by| self.had[key].contains(by));
        let apart = |one: &Option<LogKey>, other: &Option<LogKey>| match (one, other) {
            (Some(one), Some(other)) => self.is_apart(one, other) && self.is_apart(other, one),
            (Some(key), None) | (None, Some(key)) => undone(key),
            (None, None) => false,
        };
        let own = self.made_under(thing);
        let is_twin = |other: &Thing| {
            self.made_under(*other).iter().any(|(key, names)| {
                own.iter()
                    .any(|(by, under)| !names.is_disjoint(under) && apart(by, key))
            })
        };
        let others = parameters.into_iter().filter(|other| *other != thing);
        others.filter(is_twin).collect()
    }

    /// Whether the writer of `key` had an entry that made `thing`, which can have been undone.
    fn received(&self, key: &LogKey, thing: Thing) -> bool {
        let mut made = self.made_under(thing).into_iter();
        made.any(|(maker, _)| {
            maker.is_none_or(|maker| maker == *key || self.had[key].contains(&maker))
        })
    }

    /// Whether one side deleted one of `one` and `other` without knowing both, or each goes on
    /// under a name of its own.
    fn parted(&self, one: Thing, other: Thing) -> bool {
        let alone = |removed: Thing, left: Thing| {
            let mut removals = self.removals(removed);
            removals.any(|by| !self.received(by, left))
        };
        let shown = |thing| self.shown.contains_key(&thing);
        (shown(one) && shown(other)) || alone(one, other) || alone(other, one)
    }

    /// Those of [`Merge::made_as_one`] that still are one with `thing`.
    fn twins(&self, thing: Thing) -> Vec<Thing> {
        let mut all = self.made_as_one(thing);
        all.retain(|other| !self.parted(thing, *other));
        all
    }

    fn removals(&self, thing: Thing) -> impl Iterator<Item = &LogKey> {
        let made = self.did.values().find_map(|did| did.made.get(&thing));
        let on = made
            .or_else(|| self.base.get(&thing))
            .and_then(|fields| fields.get("points"));
        let did = self.did.iter();
        did.filter(move |(_, did)| {
            did.removed.contains(&thing)
                || on.is_some_and(|on| did.points.iter().any(|point| on.contains(point)))
        })
        .map(|(key, _)| *key)
    }

    /// The entries that removed `thing`, also as one with another, which shows for both.
    fn removals_as_one(&self, thing: Thing) -> BTreeSet<LogKey> {
        let mut all: BTreeSet<LogKey> = self.removals(thing).copied().collect();
        for other in self.made_as_one(thing) {
            let had_both = |by: &&LogKey| self.received(by, thing) && self.received(by, other);
            all.extend(self.removals(other).filter(had_both));
        }
        all
    }

    /// Whether the value `key` gave `thing` shows on another one its writer had as one with it.
    fn shows_on_another(&self, key: &LogKey, thing: Thing, field: &str, value: &String) -> bool {
        let others = self.made_as_one(thing).into_iter();
        let mut had =
            others.filter(|other| self.received(key, thing) && self.received(key, *other));
        had.any(|other| self.shown.get(&other).and_then(|fields| fields.get(field)) == Some(value))
    }

    /// What nobody removed is there, what somebody removed and nobody made again is not.
    fn check_there(&mut self) {
        let made = self.did.values().flat_map(|did| did.made.keys());
        let all: BTreeSet<Thing> = self.base.keys().chain(made).copied().collect();
        for thing in all {
            let makers: Vec<LogKey> = self
                .did
                .iter()
                .filter(|(_, did)| did.made.contains_key(&thing))
                .map(|(key, _)| **key)
                .collect();
            let there = self.shown.contains_key(&thing);
            let removed = !self.removals_as_one(thing).is_empty();
            let excused =
                makers.iter().any(|key| self.is_lost(key, thing)) || !self.twins(thing).is_empty();
            if !there && !removed && !excused {
                self.wrong
                    .push(format!("{thing:?} is gone, nobody removed it"));
            }
            // An arc stays where a curve it trims is gone.
            let trimmed = thing == Thing::Fillet && self.did.values().any(|did| did.trims);
            let times = usize::from(self.base.contains_key(&thing)) + makers.len();
            // One entry can remove it and make it again.
            let removed = self.removals(thing).any(|by| !makers.contains(by));
            if there && removed && times == 1 && !trimmed {
                self.wrong
                    .push(format!("{thing:?} is there, though removed"));
            }
        }
    }

    /// Every edit shows, is a lost edit, lost to one with a higher key or made before its own
    /// side removed what it edits.
    fn check_shown(&mut self) {
        let mut writes: BTreeMap<(Thing, &str), Vec<Write>> = BTreeMap::new();
        for (key, did) in &self.did {
            for ((thing, field), value) in &did.set {
                writes
                    .entry((*thing, field))
                    .or_default()
                    .push((**key, value.as_ref()));
            }
            for (thing, fields) in &did.made {
                for (field, value) in fields {
                    writes
                        .entry((*thing, field))
                        .or_default()
                        .push((**key, Some(value)));
                }
            }
        }
        let mut wrong = Vec::new();
        // A deletion or a fillet gives a line another end.
        writes.retain(|(_, field), _| *field != "points");
        for ((thing, field), written) in &writes {
            // A deletion can turn an expression into the number it gave.
            let is_typed = written.iter().any(|(_, value)| value.is_none());
            if is_typed && written.len() > 1 {
                continue;
            }
            let twins = self.twins(*thing);
            let last = |of: &Thing| Some(writes.get(&(*of, field))?.last()?.0);
            // A writer who had two as one reached both, though they part.
            let mut both = Vec::new();
            for other in self.made_as_one(*thing) {
                let of_other = writes.get(&(other, field)).into_iter().flatten();
                let keys = of_other.map(|(key, _)| *key);
                both.extend(
                    keys.filter(|key| self.received(key, *thing) && self.received(key, other)),
                );
            }
            let highest = twins
                .iter()
                .chain([thing])
                .filter_map(last)
                .chain(both)
                .max();
            for (key, value) in written {
                let Some(value) = value else {
                    continue;
                };
                if Some(*key) < highest || self.is_lost(key, *thing) {
                    continue;
                }
                let shown = self.shown.get(thing).map(|fields| fields.get(field));
                let numbered = *field == "name" && self.is_numbered(key, value, shown.flatten());
                let right = match shown {
                    _ if numbered => true,
                    // Another entry can have typed a text with names in it.
                    Some(shown) => shown.is_none_or(|shown| shown == *value),
                    None => {
                        let removals = self.removals_as_one(*thing);
                        let mut by = removals.iter();
                        let made = self.did.values().any(|did| did.made.contains_key(thing));
                        !twins.is_empty()
                            || !(made || self.base.contains_key(thing))
                            || by.any(|by| by == key || self.had[by].contains(key))
                            || self.shows_on_another(key, *thing, field, value)
                    }
                };
                if !right {
                    wrong.push(format!(
                        "{field} {value} of {thing:?} by {key:?} shows as {shown:?}, not lost"
                    ));
                }
            }
        }
        for (thing, fields) in self.base {
            let twins = self.twins(*thing);
            for (field, value) in fields {
                let shown = self.shown.get(thing).and_then(|fields| fields.get(field));
                let mut set = twins.iter().chain([thing]);
                let set = set.any(|of| writes.contains_key(&(*of, field)));
                if *field != "points" && !set && shown.is_some_and(|s| s != value) {
                    wrong.push(format!(
                        "{field} of {thing:?} became {shown:?}, nobody set it"
                    ));
                }
            }
        }
        self.wrong.extend(wrong);
    }

    /// Whether the parameter added as `asked` by `key` got the next free name `shown`, and
    /// somebody else gave a parameter the name.
    fn is_numbered(&self, key: &LogKey, asked: &str, shown: Option<&String>) -> bool {
        let reported = self.reports.iter().any(|report| match report {
            ViewReport::NameNumbered {
                entry,
                asked: name,
                now,
                ..
            } => {
                entry == key
                    && name["parameter"] == *asked
                    && shown.is_some_and(|shown| now["parameter"] == **shown)
            }
            _ => false,
        });
        let is_asked =
            |fields: &BTreeMap<&str, String>| fields.get("name").is_some_and(|name| name == asked);
        let others = self.did.iter().filter(|(by, _)| **by != key);
        let mut set = others.flat_map(|(_, did)| {
            let set = did.set.iter().filter(|((_, field), _)| *field == "name");
            let made = did.made.values().filter_map(|fields| fields.get("name"));
            set.filter_map(|(_, value)| value.as_ref()).chain(made)
        });
        let base = self.base.is_empty() || self.base.values().any(is_asked);
        let taken = base || set.any(|name| name == asked);
        reported && taken
    }

    /// An expression typed for the depth gives what its writer saw, unless somebody gave a
    /// parameter it is made from a value the writer had not seen or without effect.
    fn check_depth(&mut self, data: &PersistentData) {
        let extrude = Thing::Step(EXTRUDE);
        let mut did = self.did.iter().rev();
        let last = did.find(|(_, did)| did.expression);
        let Some((key, Some((Ok(saw), uses)))) = last.map(|(key, did)| (*key, &did.typed)) else {
            return;
        };
        let uses: BTreeSet<Thing> = (uses.iter())
            .flat_map(|thing| self.made_as_one(*thing).into_iter().chain([*thing]))
            .collect();
        let excused = self.did.iter().any(|(by, did)| {
            let valued = did.valued.iter().any(|thing| uses.contains(thing));
            let lost = |thing: &Thing| uses.contains(thing) && self.is_lost(by, *thing);
            valued && (!(*by == key || self.had[key].contains(by)) || did.valued.iter().any(lost))
        });
        // Somebody undid what gave a parameter its value.
        let is_undone = |(by, did): (&LogKey, &Did)| {
            self.had[key].contains(by)
                && !self.did.contains_key(by)
                && !did.valued.is_disjoint(&uses)
        };
        // Of two deletions the lower key's value stands where the parameter was used.
        let twice = uses.iter().any(|thing| self.removals(*thing).count() > 1);
        let excused = excused || twice || self.all.iter().any(is_undone);
        // Without its parameters it is a number, which a later depth replaces.
        let removed = uses
            .iter()
            .any(|thing| self.removals(*thing).next().is_some());
        let later =
            |(by, did): (&&LogKey, &&Did)| **by > *key && did.set.contains_key(&(extrude, "depth"));
        let replaced = removed && self.did.iter().any(later);
        let undone = self
            .undos
            .iter()
            .any(|by| by > key || self.had[key].contains(by));
        let shown = resolved_depth(data);
        let gone = !self.shown.contains_key(&extrude) || self.is_lost(key, extrude);
        if !excused && !replaced && !undone && !gone && shown != Ok(*saw) {
            self.wrong.push(format!(
                "the depth is {shown:?}, though {key:?} typed one of {saw:?}"
            ));
        }
    }

    /// No document lies in a folder somebody deleted, unless one put a new folder there after it
    /// was deleted or moved away, or moved another to its path.
    fn check_folders(&mut self, peer: &Peer, reg: &ModuleRegistry, effective: &BTreeSet<LogKey>) {
        let covers = |folder: &Path, path: &Path| path == folder || path.is_inside(folder);
        let mut deleted: Vec<(LogKey, &Path)> = Vec::new();
        let mut left: Vec<(LogKey, &Path)> = Vec::new();
        let mut put: Vec<(LogKey, bool, Path)> = Vec::new();
        for entry in peer.project.log() {
            let LogPayload::Changes(changes) = entry.payload() else {
                continue;
            };
            let key = entry.key();
            for change in changes.iter().filter(|_| effective.contains(&key)) {
                match change {
                    Change::DeleteFolder(path) => {
                        deleted.push((key, path));
                        left.push((key, path));
                    }
                    Change::CreateFolder(path)
                    | Change::CreateDocument { path, .. }
                    | Change::DuplicateDocument { path, .. } => {
                        put.push((key, false, path.clone()));
                    }
                    Change::MoveDocument {
                        new_folder: FolderPath::Path(path),
                        ..
                    } => put.push((key, false, path.clone())),
                    Change::MoveFolder { old_path, new_path } => {
                        left.push((key, old_path));
                        put.push((key, true, new_path.clone()));
                    }
                    _ => {}
                }
            }
        }
        let view = peer.project.create_view(reg).unwrap();
        for document in view.documents() {
            let Some(path) = document.path() else {
                continue;
            };
            for (by, folder) in &deleted {
                let new = |key: &LogKey| {
                    let mut left = left.iter().filter(|(_, path)| covers(path, folder));
                    left.any(|(by, _)| self.had[key].contains(by))
                };
                let again = |(key, moved, at): &(LogKey, bool, Path)| {
                    let there = covers(folder, at) || (*moved && folder.is_inside(at));
                    there && (*moved || new(key))
                };
                if path.is_inside(folder) && !put.iter().any(again) {
                    self.wrong
                        .push(format!("{path:?} lies in {folder:?}, which {by:?} deleted"));
                }
            }
        }
    }
}
