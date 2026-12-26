//! The look-up of pins on the parts an assembly places, also those inside its placed assemblies.

use crate::{PartPins, Pin, PinState, Siblings, Target};
use assembly_module::AssemblyModule;
use modeling_module::body::PartId;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::session_data::{Rollback, ShownSession};
use modeling_module::topo::name::{NameTag, RefSelector, TopoName, TopoRef};
use modeling_module::ModelingModule;
use nalgebra::{Isometry3, Point3};
use project::{DataId, ProjectView};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Weak};
use uuid::Uuid;

/// The pins of an assembly looked up in its model. It keeps what it found in each part, so a
/// part that only moved is not asked again.
#[derive(Debug, Default)]
pub struct AssemblyPins {
    kept: HashMap<Uuid, Kept>,
}

/// Where one pin sits in the frame of its part.
#[derive(Debug)]
struct Kept {
    built: Weak<BuiltModel>,
    /// Every step of the part and whether it is suppressed.
    steps: Vec<(Uuid, bool)>,
    on: Target,
    state: PinState,
}

/// A placed part or assembly as the model holds it.
struct Seat<'a> {
    built: &'a Arc<BuiltModel>,
    placement: Isometry3<f64>,
    shown: bool,
}

impl AssemblyPins {
    /// Where each of `pins`, given with its thread, sits in `built`, the model of `assembly` that
    /// landed last. While a newer one builds, `built` is not `settled`: a pin goes where `built`
    /// has its part, and is left out when nothing is known about it yet.
    pub fn look_up<'p>(
        &mut self,
        view: &ProjectView,
        assembly: DataId,
        built: &BuiltModel,
        settled: bool,
        pins: impl Iterator<Item = (Uuid, &'p Pin)>,
    ) -> HashMap<Uuid, PinState> {
        let mut last = std::mem::take(&mut self.kept);
        let mut parts = HashMap::new();
        pins.filter_map(|(thread, pin)| {
            let Some(path) = placements(&pin.on) else {
                return Some((thread, PinState::Document));
            };
            let data = source(view, assembly, &path);
            let seat = Seat::at(built, &path);
            let kept = last.remove(&thread).filter(|kept| kept.on == pin.on);
            if settled {
                let Some(data) = data else {
                    return Some((thread, PinState::PartGone));
                };
                let Some(seat) = seat else {
                    return Some((thread, PinState::NotBuilt));
                };
                let steps = steps(view, data);
                let kept = kept
                    .filter(|kept| kept.is_in(&seat) && kept.steps == steps)
                    .unwrap_or_else(|| Kept::new(view, data, &seat, pin, &mut parts));
                let state = seat.place(kept.state);
                self.kept.insert(thread, kept);
                return Some((thread, state));
            }
            let fresh = match (&kept, &seat, data) {
                (Some(kept), Some(seat), _) if kept.is_in(seat) => None,
                (_, Some(seat), Some(data)) => Some(Kept::new(view, data, seat, pin, &mut parts))
                    .filter(|kept| matches!(kept.state, PinState::Found { .. })),
                _ => None,
            };
            let kept = fresh.or(kept)?;
            let state = seat.map(|seat| (thread, seat.place(kept.state)));
            self.kept.insert(thread, kept);
            state
        })
        .collect()
    }
}

impl Kept {
    fn new<'a>(
        view: &ProjectView,
        data: DataId,
        seat: &Seat<'a>,
        pin: &Pin,
        parts: &mut HashMap<*const BuiltModel, Option<PartPins<'a>>>,
    ) -> Self {
        Self {
            built: Arc::downgrade(seat.built),
            steps: steps(view, data),
            on: pin.on.clone(),
            state: in_part(view, data, seat, pin, parts),
        }
    }

    /// Whether it was looked up in the model at `seat`.
    fn is_in(&self, seat: &Seat<'_>) -> bool {
        std::ptr::eq(self.built.as_ptr(), Arc::as_ptr(seat.built))
    }
}

/// A pin of `assembly` at `at` on the face or edge `on`, both as its model `built` names and
/// places them. `None` when no part of the assembly has it.
#[must_use]
pub fn pin_on_part(
    view: &ProjectView,
    assembly: DataId,
    built: &BuiltModel,
    on: &TopoRef,
    at: [f64; 3],
) -> Option<Pin> {
    let (path, name) = levels(&on.name);
    let data = source(view, assembly, &path)?;
    let seat = Seat::at(built, &path)?;
    let back = seat.placement.inverse();
    let pin = Pin {
        data: assembly,
        on: Target::Item {
            instance: None,
            on: Box::new(TopoRef {
                name: name.clone(),
                selector: RefSelector::Single,
                fingerprint: on.fingerprint.transformed(&back),
                adjacency: on.adjacency.iter().map(|n| levels(n).1.clone()).collect(),
            }),
            at: (back * Point3::from(at)).into(),
            numbered: Siblings::default(),
            holes: Siblings::default(),
            copies: Vec::new(),
        },
    };
    let part = part_pins(view, data, &seat)?;
    let pin = match part.state(&pin) {
        PinState::Found { .. } => part.accepted(&pin).unwrap_or(pin),
        _ => pin,
    };
    Some(on_placed(pin, &path))
}

/// Whether the face or edge `on` of `built` lies on a copy a pattern of placed parts makes, also
/// inside a placed assembly. No pin goes there.
#[must_use]
pub fn on_pattern_copy(built: &BuiltModel, on: &TopoRef) -> bool {
    let mut within = built;
    for id in levels(&on.name).0 {
        let Some(placed) = within.occurrences.iter().find(|o| o.id == id) else {
            return false;
        };
        if placed.copy.is_some() {
            return true;
        }
        within = &placed.source;
    }
    false
}

/// `pin` of `assembly` with the reference and the point of what it sits on now, as `Looks right`
/// stores it. `None` when it sits on nothing.
#[must_use]
pub fn accepted_on_part(
    view: &ProjectView,
    assembly: DataId,
    built: &BuiltModel,
    pin: &Pin,
) -> Option<Pin> {
    let path = placements(&pin.on)?;
    let data = source(view, assembly, &path)?;
    let seat = Seat::at(built, &path)?;
    let accepted = part_pins(view, data, &seat)?.accepted(&on_its_part(pin)?)?;
    Some(on_placed(accepted, &path))
}

/// The placements that lead to the part `on` sits on, the one in the assembly first. `None` on
/// the whole document.
#[must_use]
pub fn placements(on: &Target) -> Option<Vec<Uuid>> {
    match on {
        Target::Whole => None,
        Target::Placement(instance) => Some(vec![*instance]),
        Target::Item { instance, on, .. } => {
            Some(instance.iter().copied().chain(levels(&on.name).0).collect())
        }
    }
}

/// The placements `name` counts, outermost first, and the name in the part they lead to.
fn levels(name: &TopoName) -> (Vec<Uuid>, &TopoName) {
    let mut path = Vec::new();
    let mut inner = name;
    while let (NameTag::Inserted, Some(placed)) = (&inner.tag, inner.parents.first()) {
        path.push(inner.step);
        inner = placed;
    }
    (path, inner)
}

/// The part or assembly the placements at `path` in `assembly` lead to, `None` once one is gone.
fn source(view: &ProjectView, assembly: DataId, path: &[Uuid]) -> Option<DataId> {
    let mut source = None;
    for id in path {
        let within = view.open_data_by_id::<AssemblyModule>(source.unwrap_or(assembly))?;
        let placed = within.persistent.instance(*id)?.source;
        view.module_of(placed)?;
        source = Some(placed);
    }
    source
}

impl<'a> Seat<'a> {
    /// What the placements at `path` lead to in `built`, `None` when it lacks one of them.
    fn at(built: &'a BuiltModel, path: &[Uuid]) -> Option<Self> {
        let mut seat: Option<Self> = None;
        for id in path {
            let within = seat.as_ref().map_or(built, |seat| &**seat.built);
            let placed = within.occurrences.iter().find(|o| o.id == *id)?;
            let (outer, shown) = seat.map_or_else(
                || (Isometry3::identity(), true),
                |seat| (seat.placement, seat.shown),
            );
            seat = Some(Self {
                built: &placed.source,
                placement: outer * placed.placement,
                shown: shown && placed.shown,
            });
        }
        seat
    }

    /// `state` in the frame of the part, in the frame of the assembly.
    fn place(&self, state: PinState) -> PinState {
        let place = |at: [f64; 3]| (self.placement * Point3::from(at)).into();
        match state {
            PinState::Found { .. } | PinState::Unsure { .. } if !self.shown => PinState::NotShown,
            PinState::Found { at } => PinState::Found { at: place(at) },
            PinState::Unsure { at } => PinState::Unsure { at: place(at) },
            state => state,
        }
    }
}

fn steps(view: &ProjectView, part: DataId) -> Vec<(Uuid, bool)> {
    view.open_data_by_id::<ModelingModule>(part)
        .map_or_else(Vec::new, |part| {
            let steps = part.persistent.steps().iter();
            steps.map(|step| (step.id, step.suppressed)).collect()
        })
}

fn in_part<'a>(
    view: &ProjectView,
    data: DataId,
    seat: &Seat<'a>,
    pin: &Pin,
    parts: &mut HashMap<*const BuiltModel, Option<PartPins<'a>>>,
) -> PinState {
    if matches!(pin.on, Target::Placement(_)) {
        return top(seat.built).map_or(PinState::NotBuilt, |at| PinState::Found { at });
    }
    let part = parts
        .entry(Arc::as_ptr(seat.built))
        .or_insert_with(|| part_pins(view, data, seat));
    match (part, on_its_part(pin)) {
        (Some(part), Some(pin)) => part.state(&pin),
        _ => PinState::Gone,
    }
}

/// `None` when `data` is no part.
fn part_pins<'a>(view: &ProjectView, data: DataId, seat: &Seat<'a>) -> Option<PartPins<'a>> {
    static NOTHING_HIDDEN: BTreeSet<PartId> = BTreeSet::new();
    let part = view.open_data_by_id::<ModelingModule>(data)?;
    let whole = ShownSession {
        draft: None,
        rollback: Rollback::End,
        hidden_parts: &NOTHING_HIDDEN,
        handle_drag: false,
    };
    Some(PartPins::new(part.persistent, seat.built, whole))
}

/// `pin` as one of the part it sits on.
fn on_its_part(pin: &Pin) -> Option<Pin> {
    let mut pin = pin.clone();
    let Target::Item { instance, on, .. } = &mut pin.on else {
        return None;
    };
    *instance = None;
    on.name = levels(&on.name).1.clone();
    for neighbor in &mut on.adjacency {
        *neighbor = levels(neighbor).1.clone();
    }
    Some(pin)
}

/// `pin` of a part as one of the assembly that places the part at `path`.
fn on_placed(mut pin: Pin, path: &[Uuid]) -> Pin {
    if let (Target::Item { instance, on, .. }, [first, inner @ ..]) = (&mut pin.on, path) {
        let placed = |name: &TopoName| {
            inner
                .iter()
                .rev()
                .fold(name.clone(), |name, step| TopoName {
                    step: *step,
                    kind: name.kind,
                    tag: NameTag::Inserted,
                    parents: vec![name],
                })
        };
        *instance = Some(*first);
        on.name = placed(&on.name);
        on.adjacency = on.adjacency.iter().map(placed).collect();
    }
    pin
}

/// The point of `built` closest to the middle of the top of the box around it.
fn top(built: &BuiltModel) -> Option<[f64; 3]> {
    let (min, max) = built.shape.bounding_box()?;
    let middle = [
        f64::midpoint(min[0], max[0]),
        f64::midpoint(min[1], max[1]),
        max[2],
    ];
    crate::look_up::closest(&built.shape, middle).map(|(_, at)| at)
}
