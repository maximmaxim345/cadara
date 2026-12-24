//! The walk state after each step of a part's last walk.

use super::overlaps::Overlaps;
use super::{Role, SketchOutput, WalkState};
use crate::built_model::{PlacedImage, ToolPreview};
use crate::inputs::ProjectInputs;
use crate::persistent_data::{Step, StepError, StepNote, StepWarning};
use crate::step_error::InputError;
use crate::topo::registry::NameRegistry;
use occara::shape::{Compound, Shape};
use project::{Attachment, AttachmentId};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

/// The walk state after each step of a part's last walk, so the next walk
/// takes the leading steps it shares with it from there.
#[derive(Default)]
pub struct WalkCache {
    chain: Mutex<Chain>,
    /// Held over a walk and the triangulation of its result, since meshing writes into the shapes walks share.
    walking: Mutex<()>,
}

impl std::fmt::Debug for WalkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WalkCache")
            .field("steps", &self.lock().links.len())
            .finish_non_exhaustive()
    }
}

/// A [`WalkCache`] no other walk uses until this drops.
pub struct Walking<'a> {
    pub(super) cache: &'a WalkCache,
    _guard: MutexGuard<'a, ()>,
}

#[derive(Default)]
struct Chain {
    /// The suppressed steps of the walk, named in the errors of steps reading them.
    suppressed: HashMap<Uuid, String>,
    /// The part numbers of the walk's steps, which bodies the walk numbers itself skip.
    reserved: BTreeSet<u32>,
    links: Vec<Link>,
    /// The solid pairs the walk tested for overlap, which the next walk reuses for the solids it shares.
    overlaps: Overlaps,
}

/// One walked step: what it read and the walk state after it.
#[derive(Clone)]
pub(super) struct Link {
    step: Step,
    error: Option<InputError>,
    /// Whether the step was the previewed draft, and then whether a handle of it was dragged.
    previewed: Option<bool>,
    /// The attachments the step read, and whether the project held them.
    attachments: Vec<(AttachmentId, bool)>,
    after: Arc<Saved>,
}

/// What a walk carries from one step to the next.
#[derive(Clone)]
pub(super) struct Saved {
    body: Shape,
    names: NameRegistry,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
    datum_frames: HashMap<Uuid, crate::operation::sketch::ResolvedFrame>,
    datum_reach: HashMap<Uuid, Vec<nalgebra::Point3<f64>>>,
    datum_axes: HashMap<Uuid, crate::operation::datum_axis::WorldLine>,
    datum_points: HashMap<Uuid, nalgebra::Point3<f64>>,
    images: Vec<(Uuid, PlacedImage)>,
    paths: Vec<(Uuid, crate::operation::path::BuiltPath)>,
    snapshots: Vec<(Uuid, Shape)>,
    bodies: crate::body::BodyTracker,
    preview: ToolPreview,
    preview_model: super::PreviewModel,
    preview_bodies: Option<Vec<crate::body::Body>>,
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
}

/// One planned step with its inputs as the walk reads them.
pub(super) struct Planned<'p, 's> {
    pub(super) step: &'p (Cow<'s, Step>, Option<InputError>),
    pub(super) role: Role,
    pub(super) previewed: Option<bool>,
    pub(super) walked: crate::inputs::WalkedStep,
}

impl WalkCache {
    /// Restores `state` after the leading steps of `planned` the last walk
    /// walked alike, returning their links.
    pub(super) fn resume(
        &self,
        state: &mut WalkState<'_>,
        planned: &[Planned<'_, '_>],
        recorder: &Recorder<'_>,
    ) -> Vec<Link> {
        let chain = self.lock();
        if chain.suppressed != state.suppressed {
            return Vec::new();
        }
        let same_reserved = chain.reserved == *state.bodies.reserved();
        let shared = chain
            .links
            .iter()
            .zip(planned)
            .take_while(|(link, planned)| {
                let (step, error) = planned.step;
                planned.role == Role::Apply
                    && link.step == **step
                    && link.error == *error
                    && link.previewed == planned.previewed
                    && (same_reserved || !link.after.bodies.read_reserved())
                    && link
                        .attachments
                        .iter()
                        .all(|(id, held)| recorder.inner.attachment(*id).is_some() == *held)
            })
            .count();
        let links = chain.links[..shared].to_vec();
        let overlaps = chain.overlaps.clone();
        // A walk ending inside the chain shares edges with later models already shown, which meshing this one would write into.
        let copy = shared < planned.len() || shared < chain.links.len();
        drop(chain);
        if let Some(last) = links.last() {
            let fresh = state.clone();
            state.restore(&last.after);
            state.overlaps = overlaps;
            if copy && !state.copy_shapes() {
                *state = fresh;
                return Vec::new();
            }
        }
        links
    }

    /// Keeps the links of the walk that ended in `state`.
    pub(super) fn keep(&self, state: &WalkState<'_>, links: Vec<Link>) {
        *self.lock() = Chain {
            suppressed: state.suppressed.clone(),
            reserved: state.bodies.reserved().clone(),
            links,
            overlaps: state.overlaps.clone(),
        };
    }

    /// Waits for the walk running on this cache, and keeps other walks waiting until the result drops.
    pub fn walk(&self) -> Walking<'_> {
        Walking {
            cache: self,
            _guard: self
                .walking
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        }
    }

    /// Like [`Self::walk`], `None` while another walk runs on this cache.
    pub fn try_walk(&self) -> Option<Walking<'_>> {
        let guard = match self.walking.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        Some(Walking {
            cache: self,
            _guard: guard,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Chain> {
        self.chain
            .lock()
            .expect("no walk panics while holding the lock")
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
        Self {
            step: step.clone().into_owned(),
            error: error.clone(),
            previewed: planned.previewed,
            attachments: recorder.take(),
            after: Arc::new(state.save()),
        }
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
            names: self.names.clone(),
            errors: self.errors.clone(),
            warnings: self.warnings.clone(),
            notes: self.notes.clone(),
            sketch_outputs: self.sketch_outputs.clone(),
            datum_frames: self.datum_frames.clone(),
            datum_reach: self.datum_reach.clone(),
            datum_axes: self.datum_axes.clone(),
            datum_points: self.datum_points.clone(),
            images: self.images.clone(),
            paths: self.paths.clone(),
            snapshots: self.snapshots.clone(),
            bodies: self.bodies.clone(),
            preview: self.preview.clone(),
            preview_model: self.preview_model.clone(),
            preview_bodies: self.preview_bodies.clone(),
        }
    }

    /// Moves this state onto copies of its shapes, so the steps applied next
    /// change no shape that a saved walk or a built model holds. `false` when
    /// the kernel fails to copy.
    fn copy_shapes(&mut self) -> bool {
        let mut all = Compound::builder();
        for shape in self.names.shapes() {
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
        for body in self.bodies.shapes_mut() {
            f(body);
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

    /// Continues from `saved`, keeping the part numbers of this walk's steps.
    fn restore(&mut self, saved: &Saved) {
        self.body = saved.body.clone();
        self.names.clone_from(&saved.names);
        self.errors.clone_from(&saved.errors);
        self.warnings.clone_from(&saved.warnings);
        self.notes.clone_from(&saved.notes);
        self.sketch_outputs.clone_from(&saved.sketch_outputs);
        self.datum_frames.clone_from(&saved.datum_frames);
        self.datum_reach.clone_from(&saved.datum_reach);
        self.datum_axes.clone_from(&saved.datum_axes);
        self.datum_points.clone_from(&saved.datum_points);
        self.images.clone_from(&saved.images);
        self.paths.clone_from(&saved.paths);
        self.snapshots.clone_from(&saved.snapshots);
        self.bodies = saved.bodies.with_reserved(self.bodies.reserved().clone());
        self.preview.clone_from(&saved.preview);
        self.preview_model.clone_from(&saved.preview_model);
        self.preview_bodies.clone_from(&saved.preview_bodies);
    }
}
