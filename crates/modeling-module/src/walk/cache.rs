//! The walk state after each step of a part's last walk.

use super::given_names::{GivenNames, NamesRead};
use super::overlaps::Overlaps;
use super::{Role, SketchOutput, WalkState};
use crate::built_model::{NextSide, PlacedImage, ToolPreview};
use crate::inputs::{ProjectInputs, WalkedStep};
use crate::operation::import::was_cut_off;
use crate::persistent_data::{LostPick, Step, StepError, StepNote, StepWarning};
use crate::step_error::{InputError, LeftOut, WalkError};
use crate::topo::name::TopoRef;
use crate::topo::registry::{NameRegistry, StoredNames};
use occara::shape::{Compound, Shape};
use project::{Attachment, AttachmentId};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
    Weak,
};
use uuid::Uuid;

/// The walk state after each step of a part's last walk, so the next walk
/// takes the leading steps it shares with it from there.
///
/// One walk at a time keeps its steps here. Walks running beside it take
/// copies of the steps they share with the last walk or with the running one.
#[derive(Default)]
pub struct WalkCache {
    /// Written only by the walk holding `walking`, and read by a walk beside it while it copies shapes of it.
    chain: RwLock<Chain>,
    /// Held over a walk and the triangulation of its result, since meshing writes into the shapes walks share.
    walking: Mutex<()>,
    /// How far the walk holding `walking` got.
    ahead: Mutex<Option<Ahead>>,
}

impl std::fmt::Debug for WalkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("WalkCache");
        if let Ok(chain) = self.chain.try_read() {
            debug.field("steps", &chain.links.len());
        }
        debug.finish_non_exhaustive()
    }
}

/// A place at a [`WalkCache`] for one walk and the triangulation of its
/// result: the one walk that keeps its steps, or a walk beside it.
pub struct Walking<'a> {
    cache: &'a WalkCache,
    /// `None` for a walk beside the one keeping its steps.
    keeps: Option<MutexGuard<'a, ()>>,
    /// Held once this walk shares the shapes of the chain without a copy, which meshing its result writes into.
    sharing: RefCell<Option<RwLockWriteGuard<'a, Chain>>>,
    /// The chain of this walk, published once its result is triangulated.
    kept: RefCell<Option<Chain>>,
    /// The walks of other caches it may go on from.
    lent: Vec<Arc<WalkCache>>,
    /// Whether nobody triangulates its result.
    bare: bool,
    /// Counts the steps it applies, for a walk whose inputs don't.
    steps: Option<&'a AtomicU64>,
}

/// The running walk that keeps its steps, for the walks beside it that share steps with it.
struct Ahead {
    plan: Vec<(WalkedStep, Option<bool>, Vec<Uuid>)>,
    suppressed: HashSet<Uuid>,
    reserved: BTreeSet<u32>,
    /// Whether a step so far read `reserved`.
    read_reserved: bool,
    /// How long each walked step took, zero for those taken from the chain.
    took: Vec<web_time::Duration>,
    since: web_time::Instant,
    wanted: Vec<Wanted>,
}

/// A walk beside the running one that waits for its state after so many `steps`.
struct Wanted {
    steps: usize,
    /// Whether both walks reserve the same part numbers.
    reserves_alike: bool,
    news: mpsc::Sender<News>,
    /// Dead once that walk stopped waiting.
    waits: Weak<()>,
}

/// What a waiting walk hears from the running one.
enum News {
    /// It goes on with this step.
    Walks(WalkedStep),
    Handed(Box<Handed>),
}

/// The state after the steps in `links`, with `after` on shapes only the walk taking it holds.
/// `links` and `overlaps` still hold the shapes of the running walk, only to compare with.
struct Handed {
    links: Vec<Link>,
    given: Arc<GivenNames>,
    after: Saved,
    overlaps: Overlaps,
}

/// The state and links [`Walking::take_leading`] gives, on shapes only the walk taking them holds.
struct Taken<'a> {
    links: Vec<Link>,
    state: WalkState<'a>,
}

#[derive(Default)]
struct Chain {
    /// The suppressed steps of the walk, which the errors of steps reading them name.
    suppressed: HashSet<Uuid>,
    /// The part numbers of the walk's steps, which bodies the walk numbers itself skip.
    reserved: BTreeSet<u32>,
    /// The names of the walk's steps and bodies, which some messages hold.
    given: Arc<GivenNames>,
    links: Vec<Link>,
    /// Whether an earlier walk went on past these links, so a model already shown has shapes of later steps too.
    went_on: bool,
    /// The solid pairs the walk tested for overlap, which the next walk reuses for the solids it shares.
    overlaps: Overlaps,
}

/// One walked step: what it read and the walk state after it.
#[derive(Clone)]
pub(super) struct Link {
    step: Step,
    error: Option<InputError>,
    /// What the walk left the step out as, which goes for just the expressions it had then.
    halted: Option<WalkedStep>,
    /// Whether the step was the previewed draft, and then whether a handle of it was dragged.
    previewed: Option<bool>,
    /// The picks of later steps that kept pieces from the step.
    later_picks: Vec<TopoRef>,
    /// Whether the step measured its tool by the coarser triangles a very large body shows, which a pattern can't copy.
    coarse_reach: bool,
    /// The steps in piece marks that still come after this step.
    later_marks: Vec<Uuid>,
    /// The attachments the step read, and whether the project held them.
    attachments: Vec<(AttachmentId, bool)>,
    read_reserved: bool,
    /// Whether reading the file of the step failed in a way that may pass.
    unread: bool,
    /// The names the messages up to here depend on.
    names_read: NamesRead,
    /// `None` for a step before the last one taken from another cache, which only that cache still holds.
    after: Option<Arc<Saved>>,
}

/// What a walk carries from one step to the next.
#[derive(Clone)]
pub(super) struct Saved {
    body: Shape,
    names: StoredNames,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    lost_picks: Vec<LostPick>,
    left_out: Vec<LeftOut>,
    next_sides: Vec<NextSide>,
    sketch_outputs: HashMap<Uuid, Arc<SketchOutput>>,
    datum_frames: HashMap<Uuid, crate::operation::sketch::ResolvedFrame>,
    datum_reach: HashMap<Uuid, Vec<nalgebra::Point3<f64>>>,
    datum_axes: HashMap<Uuid, crate::operation::datum_axis::WorldLine>,
    datum_points: HashMap<Uuid, nalgebra::Point3<f64>>,
    hole_points: crate::holes::HolePoints,
    images: Vec<(Uuid, PlacedImage)>,
    gears: Vec<crate::operation::gear::BuiltGear>,
    snapshots: Vec<(Uuid, Shape)>,
    cut_tools: Vec<super::cut_tools::CutTools>,
    bodies: crate::body::BodyTracker,
    preview: ToolPreview,
    preview_model: super::PreviewModel,
    preview_bodies: Option<Vec<crate::body::Body>>,
    names_read: NamesRead,
}

/// Passes the attachment reads of a walk on, noting each with whether the project held it.
pub(super) struct Recorder<'a> {
    inner: &'a dyn ProjectInputs,
    reads: RefCell<Vec<(AttachmentId, bool)>>,
}

impl<'a> Recorder<'a> {
    pub(super) fn new(inner: &'a dyn ProjectInputs) -> Self {
        Self {
            inner,
            reads: RefCell::default(),
        }
    }

    fn take(&self) -> Vec<(AttachmentId, bool)> {
        std::mem::take(&mut self.reads.borrow_mut())
    }
}

impl ProjectInputs for Recorder<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        let attachment = self.inner.attachment(id);
        self.reads.borrow_mut().push((id, attachment.is_some()));
        attachment
    }

    fn now(&self) -> web_time::Instant {
        self.inner.now()
    }

    fn walking(&self, step: crate::inputs::WalkedStep) {
        self.inner.walking(step);
    }

    fn halted(&self, step: crate::inputs::WalkedStep) -> Option<crate::inputs::Halt> {
        self.inner.halted(step)
    }

    fn ended(&self) -> bool {
        self.inner.ended()
    }
}

/// One planned step with its inputs as the walk reads them.
pub(super) struct Planned<'p, 's> {
    pub(super) step: &'p (Cow<'s, Step>, Option<InputError>),
    pub(super) role: Role,
    pub(super) previewed: Option<bool>,
    pub(super) later_picks: Vec<TopoRef>,
    pub(super) patterned: bool,
    pub(super) later_marks: Vec<Uuid>,
    pub(super) walked: crate::inputs::WalkedStep,
}

impl Chain {
    /// How many of the `shared` leading steps lie before the last one whose state is held here.
    fn held(&self, shared: usize) -> usize {
        let held = self.links[..shared]
            .iter()
            .rposition(|link| link.after.is_some());
        held.map_or(0, |last| last + 1)
    }

    /// How many leading steps of `planned` its walk walked alike.
    fn shared(
        &self,
        state: &WalkState<'_>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> usize {
        if self.suppressed != state.suppressed {
            return 0;
        }
        let same_reserved = self.reserved == *state.bodies.reserved();
        walked_alike(
            &self.links,
            same_reserved,
            [&self.given, state.called.given()],
            planned,
            recorder,
        )
    }
}

/// How many of `links` walked the leading steps of `planned`, `same_reserved` when both walks reserve the same part numbers, `given` the names of both.
fn walked_alike(
    links: &[Link],
    same_reserved: bool,
    given: [&GivenNames; 2],
    planned: &[Planned<'_, '_>],
    recorder: &Recorder<'_>,
) -> usize {
    links
        .iter()
        .zip(planned)
        .take_while(|(link, planned)| {
            let (step, error) = planned.step;
            planned.role == Role::Apply
                && link.step.applies_like(step)
                && link.error == *error
                && link.halted.is_none_or(|walked| walked == planned.walked)
                && link.previewed == planned.previewed
                && link.later_picks == planned.later_picks
                && !(link.coarse_reach && planned.patterned)
                && (same_reserved || !link.read_reserved)
                && given[0].agree(given[1], &link.names_read)
                && link.later_marks == planned.later_marks
                && link
                    .attachments
                    .iter()
                    .all(|(id, held)| recorder.inner.attachment(*id).is_some() == *held)
                && (!link.unread || link.attachments.iter().any(|(id, _)| was_cut_off(*id)))
        })
        .count()
}

/// The steps of `planned` a walk applies, as another walk compares them before they are walked.
fn plan<'p>(
    planned: &'p [Planned<'_, '_>],
) -> impl Iterator<Item = (WalkedStep, Option<bool>, Vec<Uuid>)> + 'p {
    planned
        .iter()
        .take_while(|planned| planned.role == Role::Apply)
        .map(|planned| {
            (
                planned.walked,
                planned.previewed,
                planned.later_marks.clone(),
            )
        })
}

impl Ahead {
    /// How many leading steps of `planned` a walk that `reserves_alike` walks too as far as this
    /// one knows, whatever they are called.
    fn shared(
        &self,
        reserves_alike: bool,
        state: &WalkState<'_>,
        planned: &[Planned<'_, '_>],
    ) -> usize {
        if self.suppressed != state.suppressed || (self.read_reserved && !reserves_alike) {
            return 0;
        }
        self.plan
            .iter()
            .zip(plan(planned))
            .take_while(|(a, b)| *a == b)
            .count()
    }

    /// The step this walk is on, `None` once it walked them all.
    fn walks(&self) -> Option<WalkedStep> {
        self.plan.get(self.took.len()).map(|(step, ..)| *step)
    }
}

impl WalkCache {
    /// Waits for the walk keeping its steps in this cache, and makes later walks go beside this one until the result drops.
    pub fn walk(&self) -> Walking<'_> {
        self.walking(Some(
            self.walking.lock().unwrap_or_else(PoisonError::into_inner),
        ))
    }

    /// A walk keeping its steps in this cache, or one beside the walk that does.
    pub fn join(&self) -> Walking<'_> {
        self.walking(self.try_keep())
    }

    /// A walk that takes the steps it shares and leaves this cache as it is.
    pub const fn beside(&self) -> Walking<'_> {
        self.walking(None)
    }

    /// Whether a walk keeping its steps here began, so one that borrows them finds or waits for them.
    pub fn has_begun(&self) -> bool {
        self.ahead().is_some() || !self.read().links.is_empty()
    }

    /// Whether no walk keeps its steps in this cache now. Never waits.
    pub fn is_free(&self) -> bool {
        self.try_keep().is_some()
    }

    fn try_keep(&self) -> Option<MutexGuard<'_, ()>> {
        match self.walking.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    const fn walking<'a>(&'a self, keeps: Option<MutexGuard<'a, ()>>) -> Walking<'a> {
        Walking {
            cache: self,
            keeps,
            sharing: RefCell::new(None),
            kept: RefCell::new(None),
            lent: Vec::new(),
            bare: false,
            steps: None,
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Chain> {
        self.chain.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Chain> {
        self.chain.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn ahead(&self) -> MutexGuard<'_, Option<Ahead>> {
        self.ahead.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<'a> Walking<'a> {
    /// This walk, adding the steps it applies to `steps`.
    #[must_use]
    pub const fn counting(mut self, steps: &'a AtomicU64) -> Self {
        self.steps = Some(steps);
        self
    }

    pub(super) fn count(&self) {
        if let Some(steps) = self.steps {
            steps.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Walking<'_> {
    /// This walk, going on from one of `lent` where that walked more of its steps than the cache holds.
    #[must_use]
    pub fn borrowing(mut self, lent: Vec<Arc<WalkCache>>) -> Self {
        self.lent = lent;
        self
    }

    /// This walk, whose result nobody triangulates. A later walk ending where it does goes on
    /// from copies, so what this one built is never written into.
    #[must_use]
    pub const fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Whether this walk keeps its steps in the cache.
    pub(super) const fn keeps(&self) -> bool {
        self.keeps.is_some()
    }

    /// Restores `state` after the leading steps of `planned` the last walk,
    /// or the one this walk runs beside, walked alike, returning their number
    /// and, for the walk keeping its steps, their links.
    pub(super) fn resume(
        &self,
        state: &mut WalkState<'_>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> (usize, Vec<Link>) {
        if !self.keeps() {
            return (
                self.take_leading(0, state, planned, recorder).len(),
                Vec::new(),
            );
        }
        let chain = self.cache.read();
        let shared = chain.held(chain.shared(state, planned, recorder));
        let links = chain.links[..shared].to_vec();
        let overlaps = chain.overlaps.clone();
        // A walk ending inside the last one shares edges with later models already shown, which meshing this one would write into.
        let copy = shared < planned.len() || shared < chain.links.len() || chain.went_on;
        drop(chain);
        // Before other walks can wait for this one, so two never wait for each other.
        let taken = self
            .lent
            .iter()
            .fold(None, |best: Option<Taken<'_>>, lent| {
                let held = best.as_ref().map_or(shared, |best| best.links.len());
                lent.lend(held, state, planned, recorder).or(best)
            });
        let borrowed = taken.map(|taken| {
            *state = taken.state;
            // The states held here serve a later walk that leaves these steps sooner.
            let mut all = links.clone();
            all.extend(taken.links.into_iter().skip(shared));
            all
        });
        let shared = borrowed.as_ref().map_or(shared, Vec::len);
        let taken = borrowed.as_ref().unwrap_or(&links);
        let read_reserved = taken.iter().any(|link| link.read_reserved);
        *self.cache.ahead() = Some(Ahead {
            plan: plan(planned).collect(),
            suppressed: state.suppressed.clone(),
            reserved: state.bodies.reserved().clone(),
            read_reserved,
            took: vec![web_time::Duration::ZERO; shared],
            since: web_time::Instant::now(),
            wanted: Vec::new(),
        });
        if let Some(links) = borrowed {
            return (shared, links);
        }
        if let Some(last) = links.last().and_then(|link| link.after.as_ref()) {
            let fresh = state.clone();
            state.restore(last, copy);
            state.overlaps = overlaps;
            if !copy {
                *self.sharing.borrow_mut() = Some(self.cache.write());
            } else if !state.copy_shapes() {
                *state = fresh;
                if let Some(ahead) = &mut *self.cache.ahead() {
                    ahead.took.clear();
                }
                return (0, Vec::new());
            }
        }
        (shared, links)
    }

    /// [`Self::resume`] beside the walk keeping its steps, on copies, since that walk may write into its own shapes.
    /// Returns the links of the steps taken, none and without a copy where those are no more than `held`.
    fn take_leading(
        &self,
        held: usize,
        state: &mut WalkState<'_>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> Vec<Link> {
        let known = self.cache.read().shared(state, planned, recorder);
        let known = known.max(held);
        if let Some(handed) = self.handed(known, state, planned, recorder) {
            let steps = handed.links.len();
            let given = [&*handed.given, state.called.given()];
            if steps > held && walked_alike(&handed.links, true, given, planned, recorder) == steps
            {
                state.restore(&handed.after, false);
                state.overlaps = handed.overlaps;
                return handed.links;
            }
        }
        let chain = self.cache.read();
        let shared = chain.held(chain.shared(state, planned, recorder));
        if shared <= held {
            return Vec::new();
        }
        let links = chain.links[..shared].to_vec();
        let Some(last) = links.last().and_then(|link| link.after.as_ref()) else {
            return Vec::new();
        };
        let fresh = state.clone();
        state.restore(last, true);
        state.overlaps = chain.overlaps.clone();
        // The next chain may only replace this one once its shapes are copied.
        let copied = state.copy_shapes();
        drop(chain);
        if !copied {
            *state = fresh;
            return Vec::new();
        }
        links
    }

    /// The state the running walk hands over after the last step it shares
    /// with `planned`, `None` when it shares no more than `known` steps or
    /// ended. Once that walk has those steps, waits no longer than they took
    /// it. Meanwhile notes the step that walk is on as the one walked, so a
    /// Stop finds it even when that walk notes none any more.
    fn handed(
        &self,
        known: usize,
        state: &WalkState<'_>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> Option<Handed> {
        let mut ahead = self.cache.ahead();
        let running = ahead.as_mut()?;
        let reserves_alike = running.reserved == *state.bodies.reserved();
        let shared = running.shared(reserves_alike, state, planned);
        if shared <= known {
            return None;
        }
        let limit = running
            .took
            .get(..shared)
            .map(|took| took[known..].iter().sum());
        let (news, heard) = mpsc::channel();
        let waits = Arc::new(());
        running.wanted.push(Wanted {
            steps: shared,
            reserves_alike,
            news,
            waits: Arc::downgrade(&waits),
        });
        let walks = running.walks().unwrap_or(planned[known].walked);
        drop(ahead);
        recorder.walking(walks);
        loop {
            let news =
                limit.map_or_else(|| heard.recv().ok(), |limit| heard.recv_timeout(limit).ok());
            match news? {
                News::Walks(_) if recorder.ended() => return None,
                News::Walks(step) => recorder.walking(step),
                News::Handed(handed) => return Some(*handed),
            }
        }
    }

    /// Notes that this walk walked the steps of `links`, and hands the walks
    /// beside it the states they wait for.
    pub(super) fn walked(&self, state: &WalkState<'_>, links: &[Link]) {
        let mut ahead = self.cache.ahead();
        let Some(running) = &mut *ahead else {
            return;
        };
        running.took.push(running.since.elapsed());
        running.read_reserved = state.bodies.read_reserved();
        if running.read_reserved {
            // One that would read others walks on its own.
            running.wanted.retain(|wanted| wanted.reserves_alike);
        }
        let ready: Vec<_> = running
            .wanted
            .extract_if(.., |wanted| wanted.steps <= links.len())
            .collect();
        if let Some(step) = running.walks() {
            for wanted in &running.wanted {
                // The walk that asked may have ended.
                let _ = wanted.news.send(News::Walks(step));
            }
        }
        drop(ahead);
        for wanted in ready {
            if wanted.waits.strong_count() == 0 {
                continue;
            }
            let links = &links[..wanted.steps];
            let mut copy = state.clone();
            match links.last().map(|link| link.after.as_ref()) {
                Some(Some(after)) => copy.restore(after, true),
                // Only another cache holds the state, so the waiting walk walks there itself.
                Some(None) => continue,
                None => {}
            }
            if copy.copy_shapes() {
                let _ = wanted.news.send(News::Handed(Box::new(Handed {
                    links: links.to_vec(),
                    given: Arc::clone(state.called.given()),
                    after: copy.save(),
                    overlaps: copy.overlaps,
                })));
            }
        }
        if let Some(running) = &mut *self.cache.ahead() {
            running.since = web_time::Instant::now();
        }
    }

    /// Keeps the links of the walk that ended in `state`, for other walks to read once the result is triangulated.
    pub(super) fn keep(&self, state: &WalkState<'_>, links: Vec<Link>) {
        if self.sharing.borrow().is_none() && !state.ended_early {
            let chain = self.cache.read();
            let old = links.len().checked_sub(1).and_then(|i| chain.links.get(i));
            // A walk to an earlier step leaves the later ones for the next walk to its end.
            if links.len() < chain.links.len() && links.last().zip(old).is_some_and(same_state) {
                return;
            }
        }
        // A walk that writes into the last one's chain goes on just as far.
        let went_on = self.bare
            || state.ended_early
            || (self.sharing.borrow().is_none() && {
                let chain = self.cache.read();
                let old = links.len().checked_sub(1).and_then(|i| chain.links.get(i));
                links.last().zip(old).is_some_and(same_state) && chain.went_on
            });
        *self.kept.borrow_mut() = Some(Chain {
            suppressed: state.suppressed.clone(),
            reserved: state.bodies.reserved().clone(),
            given: Arc::clone(state.called.given()),
            links,
            went_on,
            overlaps: state.overlaps.clone(),
        });
    }
}

impl Drop for Walking<'_> {
    fn drop(&mut self) {
        if !self.keeps() {
            return;
        }
        let sharing = self.sharing.take();
        if let Some(kept) = self.kept.take() {
            *sharing.unwrap_or_else(|| self.cache.write()) = kept;
        }
        // Walks still waiting find their steps in the chain now.
        self.cache.ahead().take();
    }
}

impl Link {
    /// The link of the step `planned` just applied to `state`, with the attachments `recorder` saw it read.
    pub(super) fn after(
        planned: &Planned<'_, '_>,
        state: &WalkState<'_>,
        recorder: &Recorder<'_>,
    ) -> Self {
        let (step, error) = planned.step;
        let halted = |error: &StepError| {
            error.step == step.id && matches!(error.error, WalkError::Halted(_))
        };
        Self {
            step: step.clone().into_owned(),
            error: error.clone(),
            halted: state.errors.iter().any(halted).then_some(planned.walked),
            previewed: planned.previewed,
            later_picks: planned.later_picks.clone(),
            coarse_reach: state.coarse_reach.get(),
            later_marks: planned.later_marks.clone(),
            attachments: recorder.take(),
            read_reserved: state.bodies.read_reserved(),
            unread: state.errors.iter().any(|error| {
                error.step == planned.step.0.id
                    && matches!(&error.error, WalkError::Import(error) if error.may_pass())
            }),
            names_read: state.called.read(),
            after: Some(Arc::new(state.save())),
        }
    }
}

impl WalkCache {
    /// The steps of `planned` the walk held here walked alike, for a walk of another cache that has `held` of them, `None` when that is no more.
    fn lend<'a>(
        &self,
        held: usize,
        state: &WalkState<'a>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> Option<Taken<'a>> {
        if planned.len() <= held {
            return None;
        }
        let mut state = state.clone();
        let mut links = self
            .beside()
            .take_leading(held, &mut state, planned, recorder);
        for link in &mut links {
            link.after = None;
        }
        links.last_mut()?.after = Some(Arc::new(state.save()));
        Some(Taken { links, state })
    }
}

/// Whether two links hold the very same state.
fn same_state((a, b): (&Link, &Link)) -> bool {
    match (&a.after, &b.after) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Calls `f` on `item` as a shape and keeps what it made of it.
fn through<T>(
    f: &mut dyn FnMut(&mut Shape),
    item: &mut T,
    shape: fn(&T) -> Shape,
    back: fn(&Shape) -> Option<T>,
) {
    let mut as_shape = shape(item);
    f(&mut as_shape);
    if let Some(mapped) = back(&as_shape) {
        *item = mapped;
    }
}

impl WalkState<'_> {
    fn save(&self) -> Saved {
        Saved {
            body: self.body.clone(),
            names: StoredNames::of(&self.names),
            errors: self.errors.clone(),
            warnings: self.warnings.clone(),
            notes: self.notes.clone(),
            lost_picks: self.lost_picks.clone(),
            left_out: self.left_out.clone(),
            next_sides: self.next_sides.clone(),
            sketch_outputs: self.sketch_outputs.clone(),
            datum_frames: self.datum_frames.clone(),
            datum_reach: self.datum_reach.clone(),
            datum_axes: self.datum_axes.clone(),
            datum_points: self.datum_points.clone(),
            hole_points: self.hole_points.clone(),
            images: self.images.clone(),
            gears: self.gears.clone(),
            snapshots: self.snapshots.clone(),
            cut_tools: self.cut_tools.clone(),
            bodies: self.bodies.clone(),
            preview: self.preview.clone(),
            preview_model: self.preview_model.clone(),
            preview_bodies: self.preview_bodies.clone(),
            names_read: self.called.read(),
        }
    }

    /// Moves this state onto copies of its shapes, so the steps applied next
    /// change no shape that a saved walk or a built model holds. `false` when
    /// the kernel fails to copy.
    fn copy_shapes(&mut self) -> bool {
        let mut all = Compound::builder();
        let tool_names = self.cut_tools.iter().map(|tools| &tools.names);
        for shape in std::iter::once(&self.names)
            .chain(tool_names)
            .flat_map(NameRegistry::shapes)
        {
            all.add(shape);
        }
        self.each_shape(&mut |shape| {
            all.add(shape);
        });
        let copy = all.build().copy_op();
        let Ok(copied) = copy.shape() else {
            return false;
        };
        self.names.apply_history(&copy, &copied);
        for tools in &mut self.cut_tools {
            tools.names.apply_history(&copy, &copied);
        }
        self.overlaps.map(|solid| copy.image(solid));
        self.each_shape(&mut |shape| {
            if let Some(image) = copy.image(shape) {
                *shape = image;
            }
        });
        true
    }

    /// Calls `f` on every shape this state holds outside its names.
    fn each_shape(&mut self, f: &mut dyn FnMut(&mut Shape)) {
        f(&mut self.body);
        for (_, snapshot) in &mut self.snapshots {
            f(snapshot);
        }
        for tool in self
            .cut_tools
            .iter_mut()
            .flat_map(|tools| &mut tools.shapes)
        {
            f(tool);
        }
        for body in self.bodies.shapes_mut() {
            f(body);
        }
        for body in self.preview_bodies.iter_mut().flatten() {
            f(&mut body.shape);
        }
        for shape in self
            .preview
            .added
            .iter_mut()
            .chain(&mut self.preview.removed)
        {
            f(shape);
        }
        for output in self.sketch_outputs.values_mut() {
            let output = Arc::make_mut(output);
            for region in &mut output.regions {
                through(f, &mut region.face, Shape::from_face, Shape::as_face);
                through(f, &mut region.outer, Shape::from_wire, Shape::as_wire);
                for boundary in &mut region.boundary_edges {
                    through(f, &mut boundary.edge, Shape::from_edge, Shape::as_edge);
                }
            }
            for edge in output.entity_edges.values_mut() {
                through(f, edge, Shape::from_edge, Shape::as_edge);
            }
        }
    }

    /// Continues from `saved`, keeping the part numbers of this walk's steps. Where it `copies` the
    /// shapes next, [`Self::copy_shapes`] makes the lookups of the names.
    fn restore(&mut self, saved: &Saved, copies: bool) {
        self.body = saved.body.clone();
        self.names = if copies {
            saved.names.names_to_apply()
        } else {
            saved.names.names()
        };
        self.errors.clone_from(&saved.errors);
        self.warnings.clone_from(&saved.warnings);
        self.notes.clone_from(&saved.notes);
        self.lost_picks.clone_from(&saved.lost_picks);
        self.left_out.clone_from(&saved.left_out);
        self.next_sides.clone_from(&saved.next_sides);
        self.sketch_outputs.clone_from(&saved.sketch_outputs);
        self.datum_frames.clone_from(&saved.datum_frames);
        self.datum_reach.clone_from(&saved.datum_reach);
        self.datum_axes.clone_from(&saved.datum_axes);
        self.datum_points.clone_from(&saved.datum_points);
        self.hole_points.clone_from(&saved.hole_points);
        self.images.clone_from(&saved.images);
        self.gears.clone_from(&saved.gears);
        self.snapshots.clone_from(&saved.snapshots);
        self.cut_tools.clone_from(&saved.cut_tools);
        self.bodies = saved.bodies.with_reserved(self.bodies.reserved().clone());
        self.preview.clone_from(&saved.preview);
        self.preview_model.clone_from(&saved.preview_model);
        self.preview_bodies.clone_from(&saved.preview_bodies);
        self.called.go_on_from(&saved.names_read);
    }
}
