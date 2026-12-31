mod counterpart;

pub use counterpart::NoCounterpart;

use crate::{Pin, Siblings, Target};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::session_data::{Rollback, ShownSession, Splice};
use modeling_module::topo::name::{Fingerprint, TopoName, TopoRef, NOISE};
use modeling_module::topo::registry::{LiveSubshape, NameRegistry};
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use project::DataId;
use std::cmp::Reverse;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use uuid::Uuid;

/// Where a pin sits in the design as it is now. Worked out from the finished model each time and
/// never saved, so a face that comes back brings its comment back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PinState {
    /// It is about the whole document.
    Document,
    /// On its face or edge, found by its name, at this point in the frame of the part.
    Found { at: [f64; 3] },
    /// On what may be another face or edge, chosen by its neighbors or its position.
    Unsure { at: [f64; 3] },
    /// The face or edge is no longer in the design.
    Gone,
    /// The part it is on is no longer placed.
    PartGone,
    /// It is in the design and not in the view: its part is hidden or its step rolled back.
    NotShown,
    /// Not in the model while a step fails, which can be why.
    NotBuilt,
}

/// The pins of a part looked up in its model with every step built.
///
/// Made once per model and session, then asked for each pin.
pub struct PartPins<'a> {
    built: &'a BuiltModel,
    /// The faces and edges by [`TopoName::unnumbered`], gathered when first asked for.
    alike: OnceLock<Families<'a>>,
    /// The same with every copy of a pattern counted as one.
    copied: OnceLock<Families<'a>>,
    /// The highest place in names a copy of each pattern has, the number of copies but for a grid.
    copies: OnceLock<HashMap<Uuid, u32>>,
    /// The points each Hole step on a sketch drills at with these values, by the hole's number.
    drilled: HashMap<Uuid, Vec<Uuid>>,
    /// Saved middles compared with a family, by where that lies and the hash of the middles.
    /// Pins made on one model hold the same ones.
    compared: Mutex<HashMap<(usize, u64), Arc<Compared>>>,
    /// Boxes around faces and edges by identity hash.
    boxes: Mutex<HashMap<u64, Bounds>>,
    /// The steps that are neither deleted nor suppressed.
    active: HashSet<Uuid>,
    /// The steps the session leaves out of the view.
    rolled_back: HashSet<Uuid>,
    /// The faces and edges of hidden bodies, by identity hash.
    hidden: HashSet<u64>,
}

type Bounds = Option<([f64; 3], [f64; 3])>;

/// The face or edge a pin sits on now.
struct Seat<'a> {
    shape: &'a Shape,
    fingerprint: Fingerprint,
    /// The step that made it.
    step: Uuid,
    sure: bool,
}

impl<'a> PartPins<'a> {
    /// `built` is the model of `part` with every step built, `shown` what the session shows of it.
    #[must_use]
    pub fn new(part: &PersistentData, built: &'a BuiltModel, shown: ShownSession<'_>) -> Self {
        let hidden = shown
            .hidden_parts
            .iter()
            .filter_map(|modeling_module::body::PartId::Body(id)| built.body(id))
            .flat_map(|body| {
                let faces = body.shape.faces().map(|f| Shape::from_face(&f));
                faces.chain(body.shape.edges().map(|e| Shape::from_edge(&e)))
            })
            .map(|sub| sub.identity_hash())
            .collect();
        Self {
            built,
            alike: OnceLock::new(),
            copied: OnceLock::new(),
            copies: OnceLock::new(),
            drilled: counterpart::drilled(part, built),
            compared: Mutex::default(),
            boxes: Mutex::default(),
            active: part
                .steps()
                .iter()
                .filter(|step| !step.suppressed)
                .map(|step| step.id)
                .collect(),
            rolled_back: rolled_back(part, shown),
            hidden,
        }
    }

    #[must_use]
    pub fn state(&self, pin: &Pin) -> PinState {
        let (on, at) = match &pin.on {
            Target::Whole => return PinState::Document,
            Target::Item {
                instance: None,
                on,
                at,
                ..
            } => (on, at),
            // A part places nothing.
            Target::Item { .. } | Target::Placement(_) => return PinState::Gone,
        };
        let Some(seat) = self.seat(&pin.on) else {
            let off = !self.active.contains(&whole(&on.name).step);
            return if off || self.built.errors.is_empty() {
                PinState::Gone
            } else {
                PinState::NotBuilt
            };
        };
        if self.rolled_back.contains(&seat.step)
            || self.hidden.contains(&seat.shape.identity_hash())
        {
            return PinState::NotShown;
        }
        let at = moved(&on.fingerprint, *at, seat.shape, &seat.fingerprint);
        if seat.sure {
            PinState::Found { at }
        } else {
            PinState::Unsure { at }
        }
    }

    /// `pin` with the reference and the point of what it sits on now, as `Looks right` stores it.
    /// `None` when it sits on nothing.
    #[must_use]
    pub fn accepted(&self, pin: &Pin) -> Option<Pin> {
        let Target::Item {
            instance: None,
            on,
            at,
            ..
        } = &pin.on
        else {
            return None;
        };
        let Seat {
            shape, fingerprint, ..
        } = self.seat(&pin.on)?;
        let at = moved(&on.fingerprint, *at, shape, &fingerprint);
        self.pin(pin.data, shape, at)
    }

    /// A pin of `data` at `at` on `shape`, a face or edge of the part, `None` when it has no name.
    #[must_use]
    pub fn pin(&self, data: DataId, shape: &Shape, at: [f64; 3]) -> Option<Pin> {
        let on = self.built.names.reference(shape, &self.built.shape)?;
        let siblings = |name: &TopoName| match self.alike(name) {
            Some(family) if family.live.len() > 1 => {
                family.live.iter().map(|l| l.fingerprint.centroid).collect()
            }
            _ => Siblings::default(),
        };
        let hole = on.name.hole().filter(|hole| *hole != whole(&on.name));
        let numbered = siblings(&on.name);
        let holes = hole.map_or_else(Siblings::default, siblings);
        let copies = self.copies_of(&on.name);
        // A click lands on a triangle, which strays far from a very large round face.
        let at = closest(shape, at).map_or(at, |(_, on)| on);
        Some(Pin {
            data,
            on: Target::Item {
                instance: None,
                on: Box::new(on),
                at,
                numbered,
                holes,
                copies,
            },
        })
    }

    /// The faces or edges named like `name` but for its numbers.
    fn alike(&self, name: &TopoName) -> Option<&Family<'a>> {
        self.alike
            .get_or_init(|| families(&self.built.names, TopoName::unnumbered))
            .get(&name.unnumbered())
    }

    /// The same with those of every copy of the patterns in `name`.
    fn copied(&self, name: &TopoName) -> Option<&Family<'a>> {
        let key = |name: &TopoName| name.unnumbered().first_copy();
        self.copied
            .get_or_init(|| families(&self.built.names, key))
            .get(&key(name))
    }

    /// The highest place in names a copy of each pattern in `name` has, in the order of [`TopoName::copies`].
    fn copies_of(&self, name: &TopoName) -> Vec<u32> {
        let made = || {
            let mut made = HashMap::new();
            for (name, _) in self.built.names.named() {
                for (pattern, copy) in name.copies() {
                    let most = made.entry(pattern).or_insert(copy);
                    *most = copy.max(*most);
                }
            }
            made
        };
        let patterns = name.copies().into_iter();
        patterns
            .map(|(pattern, _)| {
                let made = self.copies.get_or_init(made);
                made.get(&pattern).copied().unwrap_or(0)
            })
            .collect()
    }

    fn compared(&self, then: &[[f64; 3]], family: &Family<'a>) -> Arc<Compared> {
        let mut hasher = DefaultHasher::new();
        for middle in then {
            middle.map(f64::to_bits).hash(&mut hasher);
        }
        let key = (std::ptr::from_ref(family) as usize, hasher.finish());
        let compare = || Arc::new(Compared::new(then, &family.live));
        let mut compared = self.compared.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(compared.entry(key).or_insert_with(compare))
    }

    /// What became of the numbers of `then` in `family`.
    fn order(&self, then: &Siblings, family: &Family<'a>) -> Order {
        match then {
            Siblings::Middles(then) => self.compared(then, family).order,
            Siblings::Count(count) if *count == family.live.len() => Order::Kept,
            Siblings::Count(_) => Order::Changed,
        }
    }

    /// A distance `at` is at least from `live`, without looking at its shape.
    fn at_least(&self, live: &LiveSubshape, at: &[f64; 3]) -> f64 {
        let bounds = *(self.boxes.lock().unwrap_or_else(PoisonError::into_inner))
            .entry(live.shape.identity_hash())
            .or_insert_with(|| live.shape.enclosing_box());
        bounds.map_or(0.0, |(min, max)| {
            let inside = std::array::from_fn(|i| at[i].clamp(min[i], max[i]));
            apart(&inside, at)
        })
    }

    /// The first of `pieces` closest to `at`.
    fn nearest(&self, pieces: &[&'a LiveSubshape], at: &[f64; 3]) -> Option<&'a LiveSubshape> {
        let mut by_box: Vec<(f64, usize)> = pieces
            .iter()
            .enumerate()
            .map(|(i, piece)| (self.at_least(piece, at), i))
            .collect();
        by_box.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = (f64::INFINITY, *by_box.first().map(|(_, i)| i)?);
        for (least, i) in by_box {
            if least > best.0 {
                break;
            }
            let apart = closest(&pieces[i].shape, *at).map_or(f64::INFINITY, |(d, _)| d);
            if (apart, i) < best {
                best = (apart, i);
            }
        }
        Some(pieces[best.1])
    }

    fn holds(&self, live: &LiveSubshape, at: &[f64; 3]) -> bool {
        self.at_least(live, at) <= ON_FACE && on_it(&live.shape, at)
    }

    /// The piece of a cut face touching the most of its stored neighbors, the nearest to the
    /// clicked point among equals. It is sure when the clicked point agrees, or when it alone
    /// touches all of them and no other piece holds the clicked point.
    fn best_piece(
        &self,
        pieces: &[&'a LiveSubshape],
        on: &TopoRef,
        at: &[f64; 3],
    ) -> Option<(&'a LiveSubshape, bool)> {
        let (best, all) = touching(&self.built.names, pieces, on)?;
        let chosen = self.nearest(&best, at)?;
        let closest = self.nearest(pieces, at)?;
        let agrees = chosen.shape.is_same(&closest.shape);
        let alone = best.len() == 1 && all;
        Some((chosen, agrees || alone && !self.holds(closest, at)))
    }

    fn seat(&self, target: &Target) -> Option<Seat<'a>> {
        let Target::Item {
            on,
            at,
            numbered,
            holes,
            copies,
            ..
        } = target
        else {
            return None;
        };
        // The names of the finished model repair onto the faces of any step, so without this a
        // pin of a deleted step could move onto another step's face.
        let step = whole(&on.name).step;
        if !self.active.contains(&step) {
            return None;
        }
        let recopied = *copies != self.copies_of(&on.name);
        let family = if recopied {
            self.copied(&on.name)
        } else {
            self.alike(&on.name)
        };
        let Some(family) = family else {
            // Steps repair a lost name the same way, and only while no step fails is it lost.
            let shape = self
                .built
                .errors
                .is_empty()
                .then(|| self.built.names.repaired(on))??
                .0;
            return Some(Seat {
                shape,
                fingerprint: NameRegistry::fingerprint(shape),
                step: whole(self.built.names.name_of(shape)?).step,
                sure: false,
            });
        };
        let hole = on.name.hole().filter(|_| !holes.is_empty());
        let holes = hole
            .and_then(|hole| self.alike(hole))
            .map_or(Order::Kept, |family| self.order(holes, family));
        let (live, sure) = Numbered {
            pins: self,
            family,
            on,
            at,
            siblings: numbered,
            floor: if recopied { Order::Changed } else { holes },
        }
        .choose()?;
        Some(Seat {
            shape: &live.shape,
            fingerprint: live.fingerprint,
            step,
            sure,
        })
    }
}

/// The name of the face or edge before every split that made a piece of it.
fn whole(name: &TopoName) -> &TopoName {
    std::iter::successors(Some(name), |name| name.before_split())
        .last()
        .unwrap_or(name)
}

/// The faces or edges whose names an edit can swap or split into each other.
#[derive(Default)]
struct Family<'a> {
    /// Each once, in the order of the names.
    live: Vec<&'a LiveSubshape>,
    /// Every name with the place of what it names in `live`, sorted.
    names: Vec<(&'a TopoName, usize)>,
    /// Those of pieces and twins, which another name can stand for.
    parted: Vec<(&'a TopoName, usize)>,
    /// The places by identity hash.
    places: HashMap<u64, Vec<usize>>,
}

type Families<'a> = HashMap<TopoName, Family<'a>>;

/// The faces and edges `names` holds by the `key` of their names.
fn families(names: &NameRegistry, key: impl Fn(&TopoName) -> TopoName) -> Families<'_> {
    let mut families = Families::new();
    let mut sorted: Vec<_> = names.named().collect();
    sorted.sort_by_key(|(name, _)| *name);
    for (name, live) in sorted {
        let family = families.entry(key(name)).or_default();
        for one in live {
            let places = family.places.entry(one.shape.identity_hash()).or_default();
            let known = places
                .iter()
                .find(|place| family.live[**place].shape.is_same(&one.shape));
            let place = known.copied().unwrap_or_else(|| {
                places.push(family.live.len());
                family.live.push(one);
                family.live.len() - 1
            });
            family.names.push((name, place));
            if name.before_split().is_some() || name.holds_twin() {
                family.parted.push((name, place));
            }
        }
    }
    families
}

impl Family<'_> {
    /// The places of what `name` names, or its twins when it names nothing, and of the pieces
    /// splits made of it, each once.
    fn pieces_of(&self, name: &TopoName) -> Vec<usize> {
        let first = self.names.partition_point(|(n, _)| *n < name);
        let own = self.names[first..].iter().take_while(|(n, _)| *n == name);
        let mut pieces: Vec<usize> = own.map(|(_, place)| *place).collect();
        let parted = |is: &dyn Fn(&TopoName) -> bool| -> Vec<usize> {
            let named = self.parted.iter().filter(|(n, _)| *n != name && is(n));
            named.map(|(_, place)| *place).collect()
        };
        if pieces.is_empty() {
            pieces = parted(&|n| n.untwins_to(name));
        }
        pieces.extend(parted(&|n| n.is_piece_of(name)));
        let mut seen = HashSet::new();
        pieces.retain(|place| seen.insert(*place));
        pieces
    }
}

/// Chooses among the faces or edges named like a pinned one but for the numbers in its name.
///
/// A number is a position, among the centers of a hole or in an order, so an edit can give it to
/// another face. It counts while as many are named alike as when the pin was made and each lies
/// about where its number was. Else the one that stayed closest to where it was counts.
struct Numbered<'a, 'p> {
    pins: &'p PartPins<'a>,
    family: &'p Family<'a>,
    on: &'p TopoRef,
    at: &'p [f64; 3],
    /// See [`Target::Item::numbered`].
    siblings: &'p Siblings,
    /// What became of the other numbers in its name, which its own can't be surer than.
    floor: Order,
}

impl<'a> Numbered<'a, '_> {
    /// The face or edge the pin sits on and whether that is sure, `None` when it is gone.
    fn choose(&self) -> Option<(&'a LiveSubshape, bool)> {
        let was = &self.on.fingerprint;
        let live = &self.family.live;
        let own = self.family.pieces_of(&self.on.name);
        let same: Vec<usize> = (0..live.len())
            .filter(|i| live[*i].fingerprint.matches(was))
            .collect();
        if let Some(same) = same.iter().find(|i| own.contains(i)) {
            return Some((live[*same], true));
        }
        let alone = Siblings::Middles(vec![was.centroid]);
        let siblings = if self.siblings.is_empty() {
            &alone
        } else {
            self.siblings
        };
        let then = siblings.middles();
        // One that nothing was named like and that a cut made pieces of.
        let cut = then.len() == 1 && own.len() == live.len();
        let order = if cut {
            self.floor
        } else {
            self.pins.order(siblings, self.family).max(self.floor)
        };
        let mine = then
            .iter()
            .position(|middle| apart(middle, &was.centroid) < NOISE)
            .unwrap_or(then.len());
        if order == Order::Doubtful {
            if let Some(same) = same.first() {
                return Some((live[*same], false));
            }
        }
        if order < Order::Changed && !own.is_empty() {
            let pieces: Vec<_> = own.iter().map(|i| live[*i]).collect();
            let (piece, sure) = match pieces.as_slice() {
                [only] => (*only, true),
                // Pieces of one name are numbered by their place, which says less than their
                // neighbors when all of them moved.
                _ if !cut && own.contains(&mine) => {
                    let kept = match touching(&self.pins.built.names, &pieces, self.on) {
                        Some((best, true)) if best.len() == 1 => best[0],
                        _ => live[mine],
                    };
                    (kept, true)
                }
                _ => self.piece(&pieces)?,
            };
            return Some((piece, sure && order == Order::Kept));
        }
        if let Some(same) = same.first() {
            return Some((live[*same], true));
        }
        if then.is_empty() {
            return Some((self.pins.nearest(live, self.at)?, false));
        }
        let compared = self.pins.compared(then, self.family);
        let was_other = |i: usize| compared.stood[i].iter().any(|then| *then != mine);
        let mut stayed = (0..live.len()).filter(|i| compared.stood[*i] == [mine]);
        if let (Some(only), None) = (stayed.next(), stayed.next()) {
            if self.like_it(live[only]) {
                return Some((live[only], true));
            }
        }
        let left: Vec<&'a LiveSubshape> = (0..live.len())
            .filter(|i| !was_other(*i))
            .map(|i| live[i])
            .collect();
        let holding: Vec<&'a LiveSubshape> =
            left.iter().copied().filter(|l| self.holds(l)).collect();
        if !holding.is_empty() {
            return self.piece(&holding);
        }
        // It moved, or it is gone and this is another one that moved or was added.
        let paired = compared.paired();
        let found = match paired.iter().find(|&&(then, _)| then == mine) {
            Some(&(_, now)) if !was_other(now) => live[now],
            _ => self.pins.nearest(&left, self.at)?,
        };
        Some((found, false))
    }

    /// Whether the clicked point lies on `live` and not only where it crosses the pinned one.
    fn holds(&self, live: &LiveSubshape) -> bool {
        self.like_it(live) && self.pins.holds(live, self.at)
    }

    /// Whether `live` lies on the pinned one's kind of surface or curve, turned the same way.
    fn like_it(&self, live: &LiveSubshape) -> bool {
        let (now, then) = (&live.fingerprint.geometry, &self.on.fingerprint.geometry);
        std::mem::discriminant(now) == std::mem::discriminant(then)
            && match (now.direction(), then.direction()) {
                (Some(now), Some(then)) => apart(&now, &then) < TURNED,
                _ => true,
            }
    }

    fn piece(&self, pieces: &[&'a LiveSubshape]) -> Option<(&'a LiveSubshape, bool)> {
        match pieces {
            [only] => Some((*only, true)),
            _ => self.pins.best_piece(pieces, self.on, self.at),
        }
    }
}

fn apart(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    let squared: f64 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    squared.sqrt()
}

/// Pairs each of the middles `then` with one of `now`, the closest two first, while both last.
fn pairs(then: &[[f64; 3]], now: &[[f64; 3]]) -> Vec<(usize, usize)> {
    let mut taken = vec![false; now.len()];
    // Distances are not negative, so their bits sort like them.
    let closest_free = |i: usize, taken: &[bool]| {
        (now.iter().enumerate())
            .filter(|(j, _)| !taken[*j])
            .map(|(j, now)| (apart(now, &then[i]).to_bits(), i, j))
            .min()
            .map(Reverse)
    };
    let mut next: BinaryHeap<_> = (0..then.len())
        .filter_map(|i| closest_free(i, &taken))
        .collect();
    let mut pairs = Vec::with_capacity(then.len());
    while let Some(Reverse((_, i, j))) = next.pop() {
        if taken[j] {
            next.extend(closest_free(i, &taken));
        } else {
            taken[j] = true;
            pairs.push((i, j));
        }
    }
    pairs
}

/// What became of the numbers of faces since a pin was made.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Order {
    /// Each is the one that had its number.
    Kept,
    /// Some stand where one stood that had another number.
    Doubtful,
    /// They were given anew.
    Changed,
}

/// Saved middles compared with the faces that have their numbers now.
struct Compared {
    order: Order,
    /// Of each face now, the numbers of those that stood exactly there.
    stood: Vec<Vec<usize>>,
    /// The saved middles and the ones now without the directions in which all of them share one
    /// place, as the height of the rims on a flat face. Where they all moved says nothing about
    /// which is which.
    then: Vec<[f64; 3]>,
    now: Vec<[f64; 3]>,
    /// See [`pairs`], made when first asked for.
    paired: OnceLock<Vec<(usize, usize)>>,
}

impl Compared {
    fn new(then: &[[f64; 3]], now: &[&LiveSubshape]) -> Self {
        let now: Vec<[f64; 3]> = now.iter().map(|live| live.fingerprint.centroid).collect();
        let level = |middles: &[[f64; 3]], axis: usize| {
            let first = middles.first().map_or(0.0, |middle| middle[axis]);
            middles.iter().all(|m| (m[axis] - first).abs() < NOISE)
        };
        let mut shared: [bool; 3] =
            std::array::from_fn(|axis| then.len() > 1 && level(then, axis) && level(&now, axis));
        if shared == [true; 3] {
            shared = [false; 3];
        }
        let without = |middles: &[[f64; 3]]| -> Vec<[f64; 3]> {
            let kept = |m: &[f64; 3]| std::array::from_fn(|i| if shared[i] { 0.0 } else { m[i] });
            middles.iter().map(kept).collect()
        };
        let (then, now) = (without(then), without(&now));
        let mut compared = Self {
            order: Order::Changed,
            stood: vec![Vec::new(); now.len()],
            then,
            now,
            paired: OnceLock::new(),
        };
        // The sum of the ways to the closest one, taken or not, is at most the one of `pairs`.
        let mut least = 0.0;
        for (i, then) in compared.then.iter().enumerate() {
            let mut closest = f64::INFINITY;
            for (now, stood) in compared.now.iter().zip(&mut compared.stood) {
                let way = apart(now, then);
                closest = closest.min(way);
                if way < NOISE {
                    stood.push(i);
                }
            }
            least += closest;
        }
        compared.order = compared.order(least);
        compared
    }

    fn paired(&self) -> &[(usize, usize)] {
        self.paired.get_or_init(|| pairs(&self.then, &self.now))
    }

    /// When only a number of the design changed there are as many, moved no farther than to the
    /// closest ones, and few stand exactly where one with another number stood.
    fn order(&self, least: f64) -> Order {
        if self.then.len() != self.now.len() {
            return Order::Changed;
        }
        let way = |i: usize, j: usize| apart(&self.now[j], &self.then[i]);
        let in_order: f64 = (0..self.then.len()).map(|i| way(i, i)).sum();
        let far = |least: f64| in_order > least.mul_add(RENUMBERED, NOISE);
        let mut stood = self.stood.iter().enumerate();
        if !far(least) && stood.all(|(j, stood)| stood.iter().all(|i| *i == j)) {
            return Order::Kept;
        }
        let paired = self.paired();
        let standing = || paired.iter().filter(|(i, j)| way(*i, *j) < NOISE);
        let swapped = standing().any(|&(i, _)| way(i, i) >= NOISE);
        let closest: f64 = paired.iter().map(|&(i, j)| way(i, j)).sum();
        if swapped && 2 * standing().count() > self.then.len() || far(closest) {
            Order::Changed
        } else if swapped {
            Order::Doubtful
        } else {
            Order::Kept
        }
    }
}

/// Farthest the unit directions of a surface or curve that did not turn lie apart.
const TURNED: f64 = 1e-3;

/// How much farther than to the closest ones all have to be moved to count as numbered anew.
const RENUMBERED: f64 = 1.5;

/// The steps whose results `shown` leaves out: those after an open draft or the rollback bar.
fn rolled_back(part: &PersistentData, shown: ShownSession<'_>) -> HashSet<Uuid> {
    let steps = part.steps().iter().map(|step| step.id);
    let after = |id: Uuid| steps.clone().skip_while(move |s| *s != id).skip(1);
    match (shown.draft, shown.rollback) {
        (Some(draft), _) => match draft.splice {
            Splice::Replace => after(draft.step.id).collect(),
            Splice::Insert {
                before: Some(before),
            } => steps.skip_while(|s| *s != before).collect(),
            Splice::Insert { before: None } => HashSet::new(),
        },
        (None, Rollback::After(step)) => after(step).collect(),
        (None, Rollback::Start) => steps.collect(),
        (None, Rollback::End) => HashSet::new(),
    }
}

/// The pieces of a cut face touching the most of its stored neighbors and whether they touch all.
fn touching<'a>(
    names: &NameRegistry,
    pieces: &[&'a LiveSubshape],
    on: &TopoRef,
) -> Option<(Vec<&'a LiveSubshape>, bool)> {
    let scores = names.touched(pieces, &on.adjacency);
    let top = *scores.iter().max()?;
    let best = pieces
        .iter()
        .zip(&scores)
        .filter(|(_, score)| **score == top)
        .map(|(piece, _)| *piece)
        .collect();
    Some((best, top > 0 && top == on.adjacency.len()))
}

/// The distance of `at` from `shape` and the point of `shape` closest to it.
pub fn closest(shape: &Shape, at: [f64; 3]) -> Option<(f64, [f64; 3])> {
    let at = Shape::from_vertex(&Vertex::from_point(&Point::new(at[0], at[1], at[2])));
    let found = shape.distance(&at)?;
    Some((found.value, found.on_self))
}

fn on_it(shape: &Shape, at: &[f64; 3]) -> bool {
    closest(shape, *at).is_some_and(|(apart, _)| apart <= ON_FACE)
}

/// Farthest a point still on its face lies from it, in millimeters. Clicks land on triangles,
/// which stray from curved faces.
const ON_FACE: f64 = 2.0 * modeling_module::VIEW_DEFLECTION;

/// Where the point `at`, clicked on what measured `then`, lies on `shape`, which
/// measures `now`.
///
/// A face of the same size moved as a whole, so its point moved along. On a resized face the
/// point stays while the face still covers it, else it moves as far as the middle of the face.
fn moved(then: &Fingerprint, at: [f64; 3], shape: &Shape, now: &Fingerprint) -> [f64; 3] {
    let resized = (now.size - then.size).abs() > 1e-6 * then.size.max(1.0);
    if resized {
        if let Some((_, here)) = closest(shape, at).filter(|(apart, _)| *apart <= ON_FACE) {
            return here;
        }
    }
    let shifted = std::array::from_fn(|i| at[i] + now.centroid[i] - then.centroid[i]);
    closest(shape, shifted).map_or(shifted, |(_, on)| on)
}
