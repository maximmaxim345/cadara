//! Built models as bytes, to hand them to another instance of the same build.
//!
//! A message holds every shape of its models as the children of one kernel
//! compound, so subshapes shared between them stay shared when read back, and
//! a model placing others only where, so it shares theirs. It holds
//! the rest as JSON naming each shape by its index among those children,
//! and what a viewer derived from each model as bytes of their own.

use crate::body::{Body, BodyId};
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
use crate::step_error::{LostPick, StepError, StepNote, StepWarning};
use crate::topo::name::{Fingerprint, TopoName};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use nalgebra::Isometry3;
use occara::shape::{Compound, OperationError, Shape};
use project::DataId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::ops::Not;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Where a model sits in a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelIndex(usize);

/// Writes built models and the shapes they hold into one message.
#[derive(Debug, Default)]
pub struct Writer {
    shapes: Vec<Shape>,
    models: Vec<Model>,
    /// What a viewer derived from the written models, in model order.
    derived: Vec<u8>,
    /// The models written, kept alive so their addresses stay theirs.
    kept: Vec<Arc<BuiltModel>>,
    /// Index in `models` of each written model, by its address.
    written: HashMap<usize, usize>,
}

impl Writer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes `model` and the sources it places, each model once however often it is passed.
    pub fn model(&mut self, model: &Arc<BuiltModel>) -> ModelIndex {
        let address = Arc::as_ptr(model).addr();
        if let Some(&index) = self.written.get(&address) {
            return ModelIndex(index);
        }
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
                copy: occurrence.copy,
                document: occurrence.document.as_ref().map(|m| self.model(m)),
            })
            .collect();
        let derived = model.derived.to_bytes().map(|bytes| {
            self.derived.extend_from_slice(&bytes);
            bytes.len()
        });
        let placing = !model.occurrences.is_empty();
        let names = if placing {
            Vec::new()
        } else {
            let entries = model.names.entries().iter();
            entries
                .map(|(name, live)| {
                    let live = live
                        .iter()
                        .map(|live| (self.shape(&live.shape), live.fingerprint))
                        .collect();
                    (name.as_ref().clone(), live)
                })
                .collect()
        };
        let written = Model {
            derived,
            shape: placing.not().then(|| self.shape(&model.shape)),
            occurrences,
            names,
            lofts: if placing {
                BTreeSet::new()
            } else {
                model.names.lofts().clone()
            },
            errors: model.errors.clone(),
            warnings: model.warnings.clone(),
            notes: model.notes.clone(),
            lost_picks: model.lost_picks.clone(),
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
        };
        self.models.push(written);
        self.kept.push(Arc::clone(model));
        let index = self.models.len() - 1;
        self.written.insert(address, index);
        ModelIndex(index)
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
                shape: self.shape(&body.shape),
                faces: body.faces.clone(),
            })
            .collect()
    }

    /// The message holding `content`, which names the written models by their [`ModelIndex`].
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't write the shapes.
    ///
    /// # Panics
    /// When `content` has no JSON form, such as a map with keys other than strings.
    pub fn finish<T: Serialize>(self, content: &T) -> Result<Vec<u8>, OperationError> {
        let json = serde_json::to_vec(&Message {
            models: self.models,
            content,
        })
        .expect("models and their content serialize to JSON");
        let mut all = Compound::builder();
        for shape in &self.shapes {
            all.add(shape);
        }
        let shapes = all.build().write_binary()?;
        let mut bytes = Vec::with_capacity(8 + json.len() + self.derived.len() + shapes.len());
        bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&json);
        bytes.extend_from_slice(&self.derived);
        bytes.extend_from_slice(&shapes);
        Ok(bytes)
    }
}

/// The models of a message [`Writer::finish`] wrote.
#[derive(Debug)]
pub struct Reader {
    models: Vec<Arc<BuiltModel>>,
}

/// Error of [`Reader::read`].
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("The message is cut short.")]
    Short,
    #[error("The message is not valid: {0}.")]
    Json(#[from] serde_json::Error),
    #[error("The message names a shape or model it does not hold.")]
    Index,
    #[error(transparent)]
    Shapes(#[from] OperationError),
}

impl Reader {
    /// Reads a message that [`Writer::finish`] of this same build wrote, with its content.
    ///
    /// # Errors
    /// Returns [`ReadError`] when the message is cut short, its JSON is not one
    /// `Writer` writes or the kernel can't read its shapes.
    pub fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<(Self, T), ReadError> {
        Self::read_sharing(bytes, |_| HashMap::new())
    }

    /// Like [`Self::read`], but a written model `kept` gives one alike for is that one, also where
    /// other models of the message place it, so models of several messages share their sources.
    ///
    /// # Errors
    /// As [`Self::read`].
    pub fn read_sharing<T: DeserializeOwned>(
        bytes: &[u8],
        kept: impl FnOnce(&T) -> HashMap<ModelIndex, Arc<BuiltModel>>,
    ) -> Result<(Self, T), ReadError> {
        let (length, rest) = bytes.split_first_chunk::<8>().ok_or(ReadError::Short)?;
        let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ReadError::Short)?;
        if rest.len() < length {
            return Err(ReadError::Short);
        }
        let (json, mut rest) = rest.split_at(length);
        let message: Message<T> = serde_json::from_slice(json)?;
        let mut derived = Vec::with_capacity(message.models.len());
        for model in &message.models {
            let (bytes, after) = rest
                .split_at_checked(model.derived.unwrap_or(0))
                .ok_or(ReadError::Short)?;
            derived.push(model.derived.map(|_| bytes));
            rest = after;
        }
        let shapes = Shape::read_binary(rest)?.children();
        let mut compared = HashMap::new();
        let mut kept = kept(&message.content);
        kept.retain(|index, kept| is_alike(&message.models, index.0, kept, &mut compared));
        let mut reader = Self { models: Vec::new() };
        for (index, (model, derived)) in message.models.into_iter().zip(derived).enumerate() {
            if let Some(alike) = kept.remove(&ModelIndex(index)) {
                // The mesh of a part is read again by every assembly placing it.
                if let Some(bytes) = derived.filter(|_| alike.occurrences.is_empty()) {
                    alike.derived.fill(bytes);
                }
                reader.models.push(alike);
                continue;
            }
            let mut model = reader.build(model, &shapes).ok_or(ReadError::Index)?;
            if let Some(bytes) = derived {
                model.derived = Derived::read(bytes.to_vec());
            }
            reader.models.push(Arc::new(model));
        }
        Ok((reader, message.content))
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
                    copy: placed.copy,
                    document: match placed.document {
                        Some(index) => Some(Arc::clone(self.model(index)?)),
                        None => None,
                    },
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let names = model
            .names
            .into_iter()
            .map(|(name, live)| {
                let live = live
                    .into_iter()
                    .map(|(index, fingerprint)| {
                        Some(LiveSubshape {
                            shape: shape(index)?,
                            fingerprint,
                        })
                    })
                    .collect::<Option<_>>()?;
                Some((Arc::new(name), live))
            })
            .collect::<Option<Vec<_>>>()?;
        let (shape_of_all, names) = match model.shape {
            Some(index) => {
                let pieces = model.origins.split_pieces().clone();
                let names =
                    NameRegistry::from_entries(names, model.lofts).with_split_pieces(pieces);
                (shape(index)?, names.into())
            }
            None => placed(&occurrences)?,
        };
        let read_bodies = |bodies: Vec<WrittenBody>| {
            bodies
                .into_iter()
                .map(|body| {
                    Some(Body {
                        id: body.id,
                        number: body.number,
                        label: body.label,
                        shape: shape(body.shape)?,
                        faces: body.faces,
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
    models: Vec<Model>,
    content: T,
}

/// A [`BuiltModel`] with shapes as indices among the message's shapes.
#[derive(Debug, Serialize, Deserialize)]
struct Model {
    /// The length of the bytes a viewer derived from it.
    derived: Option<usize>,
    /// `None` for a model placing others, made of theirs with its names.
    shape: Option<usize>,
    occurrences: Vec<PlacedSource>,
    names: Vec<(TopoName, Vec<(usize, Fingerprint)>)>,
    lofts: BTreeSet<Uuid>,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    lost_picks: Vec<LostPick>,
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

/// Whether `built` holds the same as the written model at `index`, also in the models it places.
/// `compared` holds the answers so far, by index and address.
fn is_alike(
    models: &[Model],
    index: usize,
    built: &Arc<BuiltModel>,
    compared: &mut HashMap<(usize, *const BuiltModel), bool>,
) -> bool {
    let pair = (index, Arc::as_ptr(built));
    if let Some(alike) = compared.get(&pair) {
        return *alike;
    }
    let alike = models.get(index).is_some_and(|model| {
        model.holds_as(built)
            && model
                .occurrences
                .iter()
                .zip(&built.occurrences)
                // Sources are written before what places them.
                .all(|(a, b)| {
                    let mut same = |a: usize, b: &Arc<BuiltModel>| {
                        a < index && is_alike(models, a, b, compared)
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
                    a.id == b.id && a.number == b.number && a.label == b.label && a.faces == b.faces
                })
        };
        self.preview.is_none()
            && built.preview.is_none()
            && self.errors == built.errors
            && self.warnings == built.warnings
            && self.notes == built.notes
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
                })
            // A model placing others has the names of those, which are compared on their own.
            && (!self.occurrences.is_empty() || self.names_as(built))
    }

    fn names_as(&self, built: &BuiltModel) -> bool {
        let names = built.names.entries();
        self.names.len() == names.len()
            && self
                .names
                .iter()
                .zip(names)
                .all(|((name, live), (own, own_live))| {
                    name == own.as_ref()
                        && live.len() == own_live.len()
                        && live
                            .iter()
                            .zip(own_live)
                            .all(|((_, fingerprint), own)| *fingerprint == own.fingerprint)
                })
    }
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
    copy: Option<CopyOf>,
    document: Option<ModelIndex>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WrittenBody {
    id: BodyId,
    number: u32,
    label: Option<String>,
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
