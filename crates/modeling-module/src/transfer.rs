//! Built models as bytes, to hand them to another instance of the same build.
//!
//! A message holds every shape of its models as the children of one kernel
//! compound, so subshapes shared between them stay shared when read back, and
//! the rest as JSON naming each shape by its index among those children,
//! and what a viewer derived from each model as bytes of their own.
//!
//! Models may cross in several messages, the later ones naming models of the
//! earlier ones. A model placing others crosses without its shape and names,
//! which the reader makes of those it read.

use crate::body::{Body, BodyId};
use crate::built_model::{BuiltModel, Derived, HandleAnchor, PlacedImage, ToolPreview};
use crate::number::Number;
use crate::occurrence::{placed_together, Occurrence};
use crate::operation::sketch::{ResolvedFrame, Sketch};
use crate::step_error::{StepError, StepNote, StepWarning};
use crate::topo::name::{Fingerprint, TopoName};
use crate::topo::registry::{LiveSubshape, NameRegistry};
use nalgebra::Isometry3;
use occara::shape::{Compound, OperationError, Shape};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Where a model sits among those of a [`Writer`], counted over all its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelIndex(usize);

/// Writes built models and the shapes they hold into messages.
#[derive(Debug, Default)]
pub struct Writer {
    /// The shapes of the next message.
    shapes: Vec<Shape>,
    /// The models of the next message.
    models: Vec<Model>,
    /// What a viewer derived from those models, in model order.
    derived: Vec<u8>,
    /// The models of every message, kept alive so their addresses stay theirs.
    kept: Vec<Arc<BuiltModel>>,
    /// Index in `kept` of each written model, by its address.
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
        let occurrences: Vec<PlacedSource> = model
            .occurrences
            .iter()
            .map(|occurrence| PlacedSource {
                id: occurrence.id,
                source: self.model(&occurrence.source),
                placement: occurrence.placement,
                grounded: occurrence.grounded,
                shown: occurrence.shown,
            })
            .collect();
        let derived = model.derived.to_bytes().map(|bytes| {
            self.derived.extend_from_slice(&bytes);
            bytes.len()
        });
        let written = Model {
            derived,
            shape: occurrences.is_empty().then(|| self.shape(&model.shape)),
            names: model
                .names
                .entries()
                .iter()
                .filter(|_| occurrences.is_empty())
                .map(|(name, live)| {
                    let live = live
                        .iter()
                        .map(|live| (self.shape(&live.shape), live.fingerprint))
                        .collect();
                    (name.clone(), live)
                })
                .collect(),
            occurrences,
            errors: model.errors.clone(),
            warnings: model.warnings.clone(),
            notes: model.notes.clone(),
            sketch_frames: model.sketch_frames.clone(),
            sketches: model.sketches.clone(),
            datum_frames: model.datum_frames.clone(),
            images: model.images.clone(),
            bodies: self.bodies(&model.bodies),
            unpreviewed_bodies: model
                .unpreviewed_bodies
                .as_ref()
                .map(|bodies| self.bodies(bodies)),
            origins: model.origins.clone(),
            preview: model.preview.as_ref().map(|preview| Preview {
                added: preview.added.iter().map(|s| self.shape(s)).collect(),
                removed: preview.removed.iter().map(|s| self.shape(s)).collect(),
                handle: preview.handle,
                number_handles: preview.number_handles.clone(),
            }),
        };
        self.models.push(written);
        self.kept.push(Arc::clone(model));
        let index = self.kept.len() - 1;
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
        let content = reader.take(bytes)?;
        Ok((reader, content))
    }

    /// Reads the message the [`Writer`] wrote after those read already, returning its content.
    ///
    /// # Errors
    /// Returns [`ReadError`] when the message is cut short, its JSON is not one
    /// `Writer` writes or the kernel can't read its shapes.
    pub fn take<T: DeserializeOwned>(&mut self, bytes: &[u8]) -> Result<T, ReadError> {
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
        for (model, derived) in message.models.into_iter().zip(derived) {
            let mut model = self.build(model, &shapes).ok_or(ReadError::Index)?;
            if let Some(bytes) = derived {
                model.derived = Derived::read(bytes.to_vec());
            }
            self.models.push(Arc::new(model));
        }
        Ok(message.content)
    }

    #[must_use]
    pub fn model(&self, index: ModelIndex) -> Option<&Arc<BuiltModel>> {
        self.models.get(index.0)
    }

    fn build(&self, model: Model, shapes: &[Shape]) -> Option<BuiltModel> {
        let shape = |index: usize| shapes.get(index).cloned();
        let mut occurrences = model
            .occurrences
            .into_iter()
            .map(|placed| {
                Some(Occurrence {
                    id: placed.id,
                    source: Arc::clone(self.model(placed.source)?),
                    placement: placed.placement,
                    grounded: placed.grounded,
                    shown: placed.shown,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let written = model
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
                Some((name, live))
            })
            .collect::<Option<_>>()?;
        let (whole, names) = if let Some(index) = model.shape {
            (shape(index)?, NameRegistry::from_entries(written).into())
        } else {
            let shown = |all: &[Occurrence]| all.iter().filter(|o| o.shown).count();
            let built = shown(&occurrences);
            let placed = placed_together(&mut occurrences);
            // The build placed them all, so one that fails here would vanish without a word.
            (shown(&occurrences) == built).then_some(placed)?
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
            }),
            None => None,
        };
        Some(BuiltModel {
            shape: whole,
            occurrences,
            names,
            errors: model.errors,
            warnings: model.warnings,
            notes: model.notes,
            sketch_frames: model.sketch_frames,
            sketches: model.sketches,
            datum_frames: model.datum_frames,
            images: model.images,
            bodies,
            unpreviewed_bodies,
            origins: model.origins,
            preview,
            derived: Derived::default(),
        })
    }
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
    /// `None` for a model placing others.
    shape: Option<usize>,
    occurrences: Vec<PlacedSource>,
    names: Vec<(TopoName, Vec<(usize, Fingerprint)>)>,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    sketch_frames: Vec<(Uuid, ResolvedFrame)>,
    sketches: Vec<(Uuid, Sketch)>,
    datum_frames: Vec<(Uuid, ResolvedFrame)>,
    images: Vec<(Uuid, PlacedImage)>,
    bodies: Vec<WrittenBody>,
    unpreviewed_bodies: Option<Vec<WrittenBody>>,
    origins: crate::body::Origins,
    preview: Option<Preview>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PlacedSource {
    id: Uuid,
    source: ModelIndex,
    placement: Isometry3<f64>,
    grounded: bool,
    shown: bool,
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
}

/// Text the code names as a literal, an alias working around serde's derive, which borrows every field spelled `&str`.
pub type Label = &'static str;

/// Reads a [`Label`], keeping one copy of each for the rest of the run.
pub(crate) fn label<'de, D: Deserializer<'de>>(deserializer: D) -> Result<&'static str, D::Error> {
    static LABELS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let label = String::deserialize(deserializer)?;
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
    Ok(known)
}
