//! Built models as bytes, to hand them to another instance of the same build.
//!
//! A message holds every shape of its models as the children of one kernel
//! compound, so subshapes shared between them stay shared when read back, and
//! a model placing others only where, so it shares theirs. It holds
//! the rest as JSON naming each shape by its index among those children,
//! and what a viewer derived from each model as bytes of their own.
//!
//! Models may cross in several messages, the later ones naming models of the
//! earlier ones. A model placing others crosses without its shape and names,
//! which the reader makes of those it read. A model keeps one id in every
//! message, and one the reader still holds from an earlier answer ([`Held`])
//! crosses as that id.

use crate::assembly_fault::AssemblyFault;
use crate::body::{Body, BodyId, FileColor};
use crate::built_model::{
    BuiltModel, Derived, HandleAnchor, Lookups, ModelBounds, NextSide, PlacedImage, ToolPreview,
    WallThread,
};
use crate::holes::{HolePoints, ModelHoles, Wall, Walls};
use crate::model_names::ModelNames;
use crate::number::Number;
use crate::occurrence::{CopyOf, Occurrence};
use crate::operation::sketch::{ResolvedFrame, Sketch};
use crate::operation::sweep::PathEnd;
use crate::step_error::{LeftOut, LostPick, StepError, StepNote, StepWarning};
use crate::topo::name::{Fingerprint, TopoName};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use nalgebra::Isometry3;
use occara::shape::{Compound, OperationError, Shape};
use project::DataId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use uuid::Uuid;

/// The models that crossed between two sides, each with one id both sides know it by. Each side
/// notes them and keeps none alive.
#[derive(Debug, Default)]
pub struct Crossed {
    models: HashMap<Uuid, Weak<BuiltModel>>,
    /// The id of each by its address, which no other model gets while `models` notes it.
    ids: HashMap<usize, Uuid>,
}

impl Crossed {
    fn note(&mut self, id: Uuid, model: &Arc<BuiltModel>) {
        if let Some(old) = self.models.insert(id, Arc::downgrade(model)) {
            self.ids.remove(&old.as_ptr().addr());
        }
        self.ids.insert(Arc::as_ptr(model).addr(), id);
    }

    fn id_of(&self, model: &Arc<BuiltModel>) -> Option<Uuid> {
        self.ids.get(&Arc::as_ptr(model).addr()).copied()
    }

    fn alive(&self, id: Uuid) -> Option<Arc<BuiltModel>> {
        self.models.get(&id)?.upgrade()
    }

    fn drop_dead(&mut self) {
        self.models.retain(|_, model| model.strong_count() > 0);
        self.ids.retain(|_, id| self.models.contains_key(id));
    }

    /// Those among `shown` and the models they place.
    pub fn held<'a>(&mut self, shown: impl IntoIterator<Item = &'a Arc<BuiltModel>>) -> Held {
        self.drop_dead();
        let mut held = Held::default();
        let mut seen = HashSet::new();
        let mut waiting: Vec<_> = shown.into_iter().collect();
        while let Some(model) = waiting.pop() {
            if !seen.insert(Arc::as_ptr(model)) {
                continue;
            }
            if let Some(id) = self.id_of(model) {
                held.0.push((id, Arc::clone(model)));
            }
            for placed in &model.occurrences {
                waiting.push(&placed.source);
                waiting.extend(placed.drawn.iter().chain(&placed.document));
            }
        }
        held
    }
}

/// Models that crossed before, kept alive while a message may name them by id.
#[derive(Debug, Default)]
pub struct Held(Vec<(Uuid, Arc<BuiltModel>)>);

impl Held {
    #[must_use]
    pub fn ids(&self) -> Vec<Uuid> {
        self.0.iter().map(|(id, _)| *id).collect()
    }
}

/// Where a model sits among those of a [`Writer`], counted over all its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelIndex(usize);

/// Writes built models and the shapes they hold into messages.
#[derive(Debug, Default)]
pub struct Writer {
    /// The shapes of the next message.
    shapes: Vec<Shape>,
    /// The models of the next message.
    models: Vec<Written>,
    /// What a viewer derived from those models, in model order.
    derived: Vec<u8>,
    crossed: Crossed,
    /// The ids of the models the reader holds.
    held: HashSet<Uuid>,
    /// The index of each model of every message.
    written: HashMap<Uuid, usize>,
}

impl Writer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A writer for a reader that holds the models `held` of those that `crossed`, which it names
    /// by their id only. It notes what it writes in `crossed`.
    #[must_use]
    pub fn beside(mut crossed: Crossed, held: Vec<Uuid>) -> Self {
        crossed.drop_dead();
        Self {
            crossed,
            held: held.into_iter().collect(),
            ..Self::default()
        }
    }

    /// What crossed with these messages and before.
    #[must_use]
    pub fn into_crossed(self) -> Crossed {
        self.crossed
    }

    /// Whether the reader has `model` already, which then crosses as its id or not at all.
    #[must_use]
    pub fn has(&self, model: &Arc<BuiltModel>) -> bool {
        let id = self.crossed.id_of(model);
        id.is_some_and(|id| self.held.contains(&id) || self.written.contains_key(&id))
    }

    /// Writes `model` and the sources it places, each model once however often it is passed.
    pub fn model(&mut self, model: &Arc<BuiltModel>) -> ModelIndex {
        let id = self.crossed.id_of(model).unwrap_or_else(|| {
            let id = Uuid::new_v4();
            self.crossed.note(id, model);
            id
        });
        if let Some(&index) = self.written.get(&id) {
            return ModelIndex(index);
        }
        let written = if self.held.contains(&id) {
            Written::Held(id)
        } else {
            Written::Whole(Box::new(self.whole(id, model)))
        };
        self.models.push(written);
        let index = self.written.len();
        self.written.insert(id, index);
        ModelIndex(index)
    }

    fn whole(&mut self, id: Uuid, model: &BuiltModel) -> Model {
        let occurrences = model
            .occurrences
            .iter()
            .map(|occurrence| PlacedSource {
                id: occurrence.id,
                data: occurrence.data,
                source: self.model(&occurrence.source),
                drawn: occurrence.drawn.as_ref().map(|drawn| self.model(drawn)),
                placement: occurrence.placement,
                grounded: occurrence.grounded,
                shown: occurrence.shown,
                file_color: occurrence.file_color.clone(),
                copy: occurrence.copy,
                document: occurrence.document.as_ref().map(|m| self.model(m)),
            })
            .collect();
        let derived = model.derived.to_bytes().map(|bytes| {
            self.derived.extend_from_slice(&bytes);
            bytes.len()
        });
        let own = model.occurrences.is_empty().then(|| OwnShape {
            shape: self.shape(&model.shape),
            names: model
                .names
                .entries()
                .iter()
                .map(|(name, live)| {
                    let live = live
                        .iter()
                        .map(|live| (self.shape(&live.shape), live.fingerprint))
                        .collect();
                    (name.as_ref().clone(), live)
                })
                .collect(),
            lofts: model.names.lofts().clone(),
            damaged: model.names.damaged().clone(),
        });
        Model {
            id,
            derived,
            own,
            occurrences,
            errors: model.errors.clone(),
            warnings: model.warnings.clone(),
            notes: model.notes.clone(),
            lost_picks: model.lost_picks.clone(),
            left_out: model.left_out.clone(),
            faults: model.faults.clone(),
            next_sides: model.next_sides.clone(),
            sketch_frames: model.sketch_frames.clone(),
            sketches: model.sketches.clone(),
            datum_frames: model.datum_frames.clone(),
            gears: model.gears.clone(),
            datum_reach: model.datum_reach.clone(),
            datum_axes: model.datum_axes.clone(),
            datum_points: model.datum_points.clone(),
            images: model.images.clone(),
            threads: model.threads.clone(),
            bodies: self.bodies(&model.bodies),
            unpreviewed_bodies: model
                .unpreviewed_bodies
                .as_ref()
                .map(|bodies| self.bodies(bodies)),
            origins: model.origins.clone(),
            hole_points: model.holes.points.clone(),
            holes: model.holes.found().map(|found| {
                found.map(|found| WrittenHoles {
                    walls: found.all.clone(),
                    parts: (found.parts.iter())
                        .map(|(part, wall)| (self.shape(part), *wall))
                        .collect(),
                })
            }),
            preview: model.preview.as_ref().map(|preview| Preview {
                added: preview.added.iter().map(|s| self.shape(s)).collect(),
                removed: preview.removed.iter().map(|s| self.shape(s)).collect(),
                handle: preview.handle.clone(),
                number_handles: preview.number_handles.clone(),
                align_from: preview.align_from,
                thread: preview.thread,
                path_start: preview.path_start,
            }),
        }
    }

    fn shape(&mut self, shape: &Shape) -> usize {
        self.shapes.push(shape.clone());
        self.shapes.len() - 1
    }

    fn bodies(&mut self, bodies: &[Body]) -> Vec<WrittenBody> {
        bodies
            .iter()
            .map(|body| WrittenBody {
                id: body.id.clone(),
                number: body.number,
                label: body.label.clone(),
                file_color: body.file_color.clone(),
                shape: self.shape(&body.shape),
                faces: body.faces.to_vec(),
            })
            .collect()
    }

    /// The message holding `content` and the models written since the last message. `content`
    /// names models by their [`ModelIndex`], also those of earlier messages.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't write the shapes.
    ///
    /// # Panics
    /// When `content` has no JSON form, such as a map with keys other than strings.
    pub fn message<T: Serialize>(&mut self, content: &T) -> Result<Vec<u8>, OperationError> {
        let json = serde_json::to_vec(&Message {
            models: std::mem::take(&mut self.models),
            content,
        })
        .expect("models and their content serialize to JSON");
        let derived = std::mem::take(&mut self.derived);
        let mut all = Compound::builder();
        for shape in self.shapes.drain(..) {
            all.add(&shape);
        }
        let shapes = all.build().write_binary()?;
        let mut bytes = Vec::with_capacity(8 + json.len() + derived.len() + shapes.len());
        bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&json);
        bytes.extend_from_slice(&derived);
        bytes.extend_from_slice(&shapes);
        Ok(bytes)
    }
}

/// The models of the messages a [`Writer`] wrote.
#[derive(Debug, Default)]
pub struct Reader {
    models: Vec<Arc<BuiltModel>>,
}

/// Error of [`Reader::take`].
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("The message is cut short.")]
    Short,
    #[error("The message is not valid: {0}.")]
    Json(#[from] serde_json::Error),
    #[error("The message names a shape or model it does not hold, or one that can't be placed.")]
    Index,
    #[error("The message names a model that is not held here.")]
    NotHeld,
    #[error(transparent)]
    Shapes(#[from] OperationError),
}

impl Reader {
    /// Reads the first message a [`Writer`] of this same build wrote, with its content.
    ///
    /// # Errors
    /// Returns [`ReadError`] like [`Self::take`].
    pub fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<(Self, T), ReadError> {
        let mut reader = Self::default();
        let content = reader.take(bytes, &mut Crossed::default())?;
        Ok((reader, content))
    }

    /// Reads the message the [`Writer`] wrote after those read already, returning its content. A
    /// model sent whole that is still here from what `crossed` before is taken from here, and the
    /// others are noted there.
    ///
    /// # Errors
    /// Returns [`ReadError`] when the message is cut short, its JSON is not one
    /// `Writer` writes, the kernel can't read or place its shapes or it names a
    /// model by the id of none alive here.
    pub fn take<T: DeserializeOwned>(
        &mut self,
        bytes: &[u8],
        crossed: &mut Crossed,
    ) -> Result<T, ReadError> {
        self.take_sharing(bytes, crossed, |_| HashMap::new())
    }

    /// Like [`Self::take`], but a model sent whole that `kept` gives one alike for is that one, also
    /// where other models of the messages place it, so what several writers wrote shares its sources.
    ///
    /// # Errors
    /// As [`Self::take`].
    pub fn take_sharing<T: DeserializeOwned>(
        &mut self,
        bytes: &[u8],
        crossed: &mut Crossed,
        kept: impl FnOnce(&T) -> HashMap<ModelIndex, Arc<BuiltModel>>,
    ) -> Result<T, ReadError> {
        let (length, rest) = bytes.split_first_chunk::<8>().ok_or(ReadError::Short)?;
        let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ReadError::Short)?;
        if rest.len() < length {
            return Err(ReadError::Short);
        }
        let (json, mut rest) = rest.split_at(length);
        let message: Message<T> = serde_json::from_slice(json)?;
        let mut derived = Vec::with_capacity(message.models.len());
        for model in &message.models {
            let length = match model {
                Written::Held(_) => None,
                Written::Whole(model) => model.derived,
            };
            let (bytes, after) = rest
                .split_at_checked(length.unwrap_or(0))
                .ok_or(ReadError::Short)?;
            derived.push(length.map(|_| bytes));
            rest = after;
        }
        let shapes = Shape::read_binary(rest)?.children();
        let first = self.models.len();
        let mut compared = HashMap::new();
        let mut kept = kept(&message.content);
        let models = (&self.models[..], &message.models[..]);
        kept.retain(|index, kept| is_alike(models, crossed, index.0, kept, &mut compared));
        for (index, (model, derived)) in message.models.into_iter().zip(derived).enumerate() {
            let model = match model {
                Written::Held(id) => crossed.alive(id).ok_or(ReadError::NotHeld)?,
                Written::Whole(model) => {
                    let id = model.id;
                    if let Some(here) = crossed.alive(id) {
                        here
                    } else if let Some(alike) = kept.remove(&ModelIndex(first + index)) {
                        // The mesh of a part is read again by every assembly placing it.
                        if let Some(bytes) = derived.filter(|_| alike.occurrences.is_empty()) {
                            alike.derived.fill(bytes);
                        }
                        crossed.note(id, &alike);
                        alike
                    } else {
                        let mut model = self.build(*model, &shapes).ok_or(ReadError::Index)?;
                        if let Some(bytes) = derived {
                            model.derived = Derived::read(bytes.to_vec());
                        }
                        let model = Arc::new(model);
                        crossed.note(id, &model);
                        model
                    }
                }
            };
            self.models.push(model);
        }
        Ok(message.content)
    }

    #[must_use]
    pub fn model(&self, index: ModelIndex) -> Option<&Arc<BuiltModel>> {
        self.models.get(index.0)
    }

    #[allow(clippy::too_many_lines)]
    fn build(&self, model: Model, shapes: &[Shape]) -> Option<BuiltModel> {
        let shape = |index: usize| shapes.get(index).cloned();
        let occurrences = model
            .occurrences
            .into_iter()
            .map(|placed| {
                Some(Occurrence {
                    id: placed.id,
                    data: placed.data,
                    source: Arc::clone(self.model(placed.source)?),
                    drawn: match placed.drawn {
                        Some(drawn) => Some(Arc::clone(self.model(drawn)?)),
                        None => None,
                    },
                    placement: placed.placement,
                    grounded: placed.grounded,
                    shown: placed.shown,
                    file_color: placed.file_color,
                    copy: placed.copy,
                    document: match placed.document {
                        Some(index) => Some(Arc::clone(self.model(index)?)),
                        None => None,
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let (shape_of_all, names) = if let Some(own) = model.own {
            let live = |(index, fingerprint)| {
                Some(LiveSubshape {
                    shape: shape(index)?,
                    fingerprint,
                })
            };
            let names = own.names.into_iter().map(|(name, all)| {
                let all = all.into_iter().map(live).collect::<Option<_>>()?;
                Some((Arc::new(name), all))
            });
            let pieces = model.origins.split_pieces().clone();
            let names = NameRegistry::from_entries(names.collect::<Option<_>>()?, own.lofts)
                .with_damaged(own.damaged)
                .with_split_pieces(pieces);
            (shape(own.shape)?, names.into())
        } else {
            placed(&occurrences)?
        };
        let read_bodies = |bodies: Vec<WrittenBody>| {
            bodies
                .into_iter()
                .map(|body| {
                    Some(Body {
                        id: body.id,
                        number: body.number,
                        label: body.label,
                        file_color: body.file_color,
                        shape: shape(body.shape)?,
                        faces: body.faces.into(),
                    })
                })
                .collect::<Option<Vec<_>>>()
        };
        let bodies = read_bodies(model.bodies)?;
        let unpreviewed_bodies = match model.unpreviewed_bodies {
            Some(bodies) => Some(read_bodies(bodies)?),
            None => None,
        };
        let preview = match model.preview {
            Some(preview) => Some(ToolPreview {
                added: preview
                    .added
                    .into_iter()
                    .map(shape)
                    .collect::<Option<_>>()?,
                removed: preview
                    .removed
                    .into_iter()
                    .map(shape)
                    .collect::<Option<_>>()?,
                handle: preview.handle,
                number_handles: preview.number_handles,
                align_from: preview.align_from,
                thread: preview.thread,
                path_start: preview.path_start,
            }),
            None => None,
        };
        Some(BuiltModel {
            shape: shape_of_all,
            occurrences,
            names,
            errors: model.errors,
            warnings: model.warnings,
            notes: model.notes,
            lost_picks: model.lost_picks,
            left_out: model.left_out,
            faults: model.faults,
            next_sides: model.next_sides,
            sketch_frames: model.sketch_frames,
            sketches: model.sketches,
            datum_frames: model.datum_frames,
            gears: model.gears,
            datum_reach: model.datum_reach,
            datum_axes: model.datum_axes,
            datum_points: model.datum_points,
            images: model.images,
            threads: model.threads,
            bodies,
            unpreviewed_bodies,
            origins: model.origins,
            preview,
            holes: read_holes(model.hole_points, model.holes, shapes),
            bounds: ModelBounds::default(),
            derived: Derived::default(),
            lookups: Lookups::default(),
        })
    }
}

fn read_holes(
    points: HolePoints,
    found: [Option<WrittenHoles>; 2],
    shapes: &[Shape],
) -> ModelHoles {
    let read = |found: WrittenHoles| {
        let parts = found.parts.into_iter();
        let parts = parts.map(|(part, wall)| Some((shapes.get(part).cloned()?, wall)));
        Some(Walls::with_parts(
            found.walls,
            parts.collect::<Option<_>>()?,
        ))
    };
    ModelHoles::with_found(points, found.map(|found| found.and_then(read)))
}

/// The shape and names of a model placing `occurrences`, as its build made them.
fn placed(occurrences: &[Occurrence]) -> Option<(Shape, ModelNames)> {
    let mut shape = Compound::builder();
    let mut placed = Vec::new();
    for occurrence in occurrences.iter().filter(|occurrence| occurrence.shown) {
        let moved = occurrence.placed_shape()?;
        shape.add(&moved);
        placed.push((occurrence.clone(), moved));
    }
    Some((shape.build(), ModelNames::placed(placed)))
}

#[derive(Serialize, Deserialize)]
struct Message<T> {
    models: Vec<Written>,
    content: T,
}

#[derive(Debug, Serialize, Deserialize)]
enum Written {
    /// The id of a model the reader holds.
    Held(Uuid),
    Whole(Box<Model>),
}

/// A [`BuiltModel`] with shapes as indices among the message's shapes.
#[derive(Debug, Serialize, Deserialize)]
struct Model {
    id: Uuid,
    /// The length of the bytes a viewer derived from it.
    derived: Option<usize>,
    /// `None` for one placing others, whose shape and names follow from theirs.
    own: Option<OwnShape>,
    occurrences: Vec<PlacedSource>,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    lost_picks: Vec<LostPick>,
    left_out: Vec<LeftOut>,
    faults: Vec<AssemblyFault>,
    next_sides: Vec<NextSide>,
    sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    sketches: Vec<(Uuid, Sketch)>,
    datum_frames: Vec<(Uuid, ResolvedFrame)>,
    gears: Vec<crate::operation::gear::BuiltGear>,
    datum_reach: Vec<(Uuid, Vec<nalgebra::Point3<f64>>)>,
    datum_axes: Vec<(Uuid, crate::operation::datum_axis::WorldLine)>,
    datum_points: Vec<(Uuid, nalgebra::Point3<f64>)>,
    images: Vec<(Uuid, PlacedImage)>,
    threads: Vec<(Uuid, WallThread)>,
    bodies: Vec<WrittenBody>,
    unpreviewed_bodies: Option<Vec<WrittenBody>>,
    origins: crate::body::Origins,
    hole_points: HolePoints,
    holes: [Option<WrittenHoles>; 2],
    preview: Option<Preview>,
}

/// Whether `built` holds the same as the model at `index`, also in the models it places. The first
/// models are the ones of earlier messages, read already, the others those written in this one.
/// `compared` holds the answers so far, by index and address.
fn is_alike(
    (read, written): (&[Arc<BuiltModel>], &[Written]),
    crossed: &Crossed,
    index: usize,
    built: &Arc<BuiltModel>,
    compared: &mut HashMap<(usize, *const BuiltModel), bool>,
) -> bool {
    let Some(at) = index.checked_sub(read.len()) else {
        return Arc::ptr_eq(&read[index], built);
    };
    let pair = (index, Arc::as_ptr(built));
    if let Some(alike) = compared.get(&pair) {
        return *alike;
    }
    let alike = written.get(at).is_some_and(|model| {
        let model = match model {
            Written::Held(id) => return crossed.alive(*id).is_some_and(|m| Arc::ptr_eq(&m, built)),
            Written::Whole(model) => model,
        };
        model.holds_as(built)
            && model
                .occurrences
                .iter()
                .zip(&built.occurrences)
                // Sources are written before what places them.
                .all(|(a, b)| {
                    let mut same = |a: usize, b: &Arc<BuiltModel>| {
                        a < index && is_alike((read, written), crossed, a, b, compared)
                    };
                    same(a.source.0, &b.source)
                        && match (a.drawn, &b.drawn) {
                            (None, None) => true,
                            (Some(a), Some(b)) => same(a.0, b),
                            _ => false,
                        }
                })
    });
    compared.insert(pair, alike);
    alike
}

impl Model {
    /// Whether `built` holds the same, the models placed left out and its subshapes compared by
    /// name and fingerprint. Never for a model with a preview.
    fn holds_as(&self, built: &BuiltModel) -> bool {
        let bodies = |written: &[WrittenBody], bodies: &[Body]| {
            written.len() == bodies.len()
                && written.iter().zip(bodies).all(|(a, b)| {
                    a.id == b.id
                        && a.number == b.number
                        && a.label == b.label
                        && a.file_color == b.file_color
                        && *a.faces == *b.faces
                })
        };
        self.preview.is_none()
            && built.preview.is_none()
            && self.errors == built.errors
            && self.warnings == built.warnings
            && self.notes == built.notes
            && self.left_out == built.left_out
            && self.faults == built.faults
            && self.next_sides == built.next_sides
            && bodies(&self.bodies, &built.bodies)
            && match (&self.unpreviewed_bodies, &built.unpreviewed_bodies) {
                (None, None) => true,
                (Some(a), Some(b)) => bodies(a, b),
                _ => false,
            }
            && self.origins == built.origins
            && self.sketch_frames == built.sketch_frames
            && self.sketches == built.sketches
            && self.datum_frames == built.datum_frames
            && self.datum_reach == built.datum_reach
            && self.datum_axes == built.datum_axes
            && self.datum_points == built.datum_points
            && self.threads == built.threads
            && self.images == built.images
            && self.occurrences.len() == built.occurrences.len()
            && self
                .occurrences
                .iter()
                .zip(&built.occurrences)
                .all(|(a, b)| {
                    a.id == b.id
                        && a.placement == b.placement
                        && a.grounded == b.grounded
                        && a.shown == b.shown
                        && a.file_color == b.file_color
                })
            // A model placing others has the names of those, which are compared on their own.
            && (!self.occurrences.is_empty() || self.names_as(built))
    }

    fn names_as(&self, built: &BuiltModel) -> bool {
        let names = built.names.entries();
        let own = self.own.as_ref().map_or(&[][..], |own| &own.names);
        own.len() == names.len()
            && own
                .iter()
                .zip(names)
                .all(|((name, live), (own, own_live))| {
                    name == own.as_ref()
                        && live.len() == own_live.len()
                        && live
                            .iter()
                            .zip(own_live.iter())
                            .all(|((_, fingerprint), own)| *fingerprint == own.fingerprint)
                })
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct OwnShape {
    shape: usize,
    names: Vec<(TopoName, Vec<(usize, Fingerprint)>)>,
    /// The loft steps, see [`NameRegistry::lofts`].
    lofts: BTreeSet<Uuid>,
    /// See [`NameRegistry::damaged`].
    damaged: BTreeMap<Uuid, BTreeSet<u32>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WrittenHoles {
    walls: Vec<Wall>,
    parts: Vec<(usize, usize)>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PlacedSource {
    id: Uuid,
    data: DataId,
    source: ModelIndex,
    drawn: Option<ModelIndex>,
    placement: Isometry3<f64>,
    grounded: bool,
    shown: bool,
    file_color: Option<FileColor>,
    copy: Option<CopyOf>,
    document: Option<ModelIndex>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WrittenBody {
    id: BodyId,
    number: u32,
    label: Option<String>,
    file_color: Option<FileColor>,
    shape: usize,
    faces: Vec<TopoName>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Preview {
    added: Vec<usize>,
    removed: Vec<usize>,
    handle: Option<HandleAnchor>,
    number_handles: Vec<(Number, HandleAnchor)>,
    align_from: Option<[f64; 3]>,
    thread: Option<WallThread>,
    path_start: Option<PathEnd>,
}

/// Text the code names as a literal, an alias working around serde's derive, which borrows every field spelled `&str`.
pub type Label = &'static str;

/// Reads a [`Label`].
pub(crate) fn label<'de, D: Deserializer<'de>>(deserializer: D) -> Result<&'static str, D::Error> {
    String::deserialize(deserializer).map(keep)
}

/// `label` as a [`Label`], keeping one copy of each for the rest of the run.
pub(crate) fn keep(label: String) -> Label {
    static LABELS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut labels = LABELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let known = labels.get(label.as_str()).copied();
    let known = known.unwrap_or_else(|| {
        let leaked: &'static str = Box::leak(label.into_boxed_str());
        labels.insert(leaked);
        leaked
    });
    drop(labels);
    known
}
