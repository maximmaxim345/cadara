//! What a DXF export writes: the outline of a selected flat face, or a sketch.

use super::ExportError;
use crate::ui::numbers::{format_significant, size_text};
use icara::StatusLine;
use model_io::flat::{self, Flat, FlatError, FlatNote};
use model_io::path2;
use modeling_module::body::Body;
use modeling_module::expression::LengthUnit;
use modeling_module::inputs::ProjectInputs;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{NameTag, RefSelector, TopoRef};
use occara::shape::{Face, Shape};
use std::cell::RefCell;
use std::sync::{Arc, Weak};
use uuid::Uuid;

/// The face or sketch selected when the Export dialog opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Face(Box<TopoRef>),
    /// The sketch step.
    Sketch(Uuid),
}

/// The outline a DXF export writes.
#[derive(Debug, Clone)]
pub struct Outline {
    /// The file's name without its extension.
    pub file: String,
    /// The name of the sketch, `None` for a face.
    pub sketch: Option<String>,
    /// How many curves of the sketch are projected model edges.
    pub projected: usize,
    pub flat: Arc<Flat>,
}

/// Why there is no [`Outline`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OutlineError {
    /// The selection holds none, with what to select.
    #[error("{0}")]
    Selection(&'static str),
    #[error("The selected face is gone. Close Export and select another one.")]
    FaceGone,
    #[error("The model holds this sketch no more. Close Export and select another one.")]
    SketchGone,
    #[error("This sketch is suppressed. Unsuppress it to export it.")]
    SketchSuppressed,
    #[error("This sketch holds no curves but construction geometry.")]
    NoCurves,
    #[error(transparent)]
    Flat(#[from] FlatError),
}

/// The last outline read, kept while the dialog draws it again.
#[derive(Debug, Default)]
pub struct OutlineCache(RefCell<Option<Read>>);

#[derive(Debug)]
struct Read {
    model: Weak<BuiltModel>,
    picked: Picked,
    flat: Result<Arc<Flat>, OutlineError>,
}

impl OutlineCache {
    /// What `picked` looks like in `model`.
    ///
    /// # Errors
    /// Returns [`OutlineError`] when the model has it no more or it has no outline.
    pub fn flat(
        &self,
        model: &Arc<BuiltModel>,
        picked: &Picked,
        inputs: &dyn ProjectInputs,
    ) -> Result<Arc<Flat>, OutlineError> {
        let mut cached = self.0.borrow_mut();
        if let Some(read) = cached.as_ref() {
            if std::ptr::eq(read.model.as_ptr(), Arc::as_ptr(model)) && read.picked == *picked {
                return read.flat.clone();
            }
        }
        let flat = read(model, picked, inputs).map(Arc::new);
        *cached = Some(Read {
            model: Arc::downgrade(model),
            picked: picked.clone(),
            flat: flat.clone(),
        });
        flat
    }
}

fn read(
    model: &BuiltModel,
    picked: &Picked,
    inputs: &dyn ProjectInputs,
) -> Result<Flat, OutlineError> {
    match picked {
        Picked::Face(reference) => {
            let (body, face) = part_face(model, reference).ok_or(OutlineError::FaceGone)?;
            let frame = flat::face_frame(&face).ok_or(FlatError::Curved)?;
            Ok(Flat::of_face(body, &face, &frame)?)
        }
        Picked::Sketch(id) => {
            let (_, sketch) = model
                .sketches
                .iter()
                .find(|(sketch, _)| sketch == id)
                .ok_or(OutlineError::SketchGone)?;
            let flat = Flat::of_sketch(sketch, inputs);
            if flat.cut.is_empty() {
                return Err(OutlineError::NoCurves);
            }
            Ok(flat)
        }
    }
}

/// The face `reference` picks and its body, in the part they are modeled in, however an assembly
/// places it.
fn part_face<'a>(model: &'a BuiltModel, reference: &TopoRef) -> Option<(&'a Shape, Face)> {
    if reference.name.tag == NameTag::Inserted {
        let placed = model
            .occurrences
            .iter()
            .find(|o| o.id == reference.name.step)?;
        let own = TopoRef {
            name: reference.name.parents.first()?.clone(),
            selector: RefSelector::Single,
            fingerprint: reference
                .fingerprint
                .transformed(&placed.placement.inverse()),
            adjacency: reference
                .adjacency
                .iter()
                .filter_map(|name| name.parents.first().cloned())
                .collect(),
        };
        return part_face(&placed.source, &own);
    }
    let face = model.names.resolve_single(reference)?;
    let holds = |body: &&Body| {
        body.shape
            .faces()
            .any(|f| Shape::from_face(&f).is_same(face))
    };
    let body = model.bodies.iter().find(holds)?;
    Some((&body.shape, face.as_face()?))
}

impl TryFrom<Outline> for super::Output {
    type Error = ExportError;

    fn try_from(outline: Outline) -> Result<Self, ExportError> {
        Ok(Self::Dxf {
            text: outline.flat.dxf()?,
            name: outline.file,
        })
    }
}

/// `120 x 80 mm`.
pub(super) fn size_line(size: [f64; 2], unit: LengthUnit) -> String {
    let [width, height] = size.map(|size| size_text(unit, size));
    format!("{width} x {height} {}", unit.suffix())
}

impl Outline {
    /// The size of what the file holds in `unit` and how many holes a face has, like
    /// `120 x 80 mm, 4 holes`.
    pub(super) fn summary(&self, unit: LengthUnit) -> String {
        let [low, high] = path2::bounds(self.flat.paths()).unwrap_or_default();
        let size = size_line([0, 1].map(|axis| high[axis] - low[axis]), unit);
        if let Some(sketch) = &self.sketch {
            return format!("{sketch}, {size}");
        }
        match self.flat.cut.len() - 1 {
            0 => size,
            holes => format!("{size}, {}", counted(holes, "hole", "holes")),
        }
    }

    /// What the lines of the file don't show about the part.
    pub(super) fn notes<'a, M>(&self, unit: LengthUnit) -> Vec<StatusLine<'a, M>> {
        let mut lines = flat_notes(&self.flat, unit);
        if self.projected > 0 {
            lines.push(StatusLine::info(format!(
                "{} in the file.",
                counted(self.projected, "projected edge is", "projected edges are")
            )));
        }
        lines
    }
}

/// What a file of `flat` leaves out or shows differently than the part, with lengths in `unit`.
#[must_use]
pub fn flat_notes<'a, M>(flat: &Flat, unit: LengthUnit) -> Vec<StatusLine<'a, M>> {
    let mut lines: Vec<_> = flat.notes.iter().map(|note| line(*note)).collect();
    let sampled = flat.sampled();
    if sampled > 0 {
        lines.push(StatusLine::info(format!(
            "{} written as short lines, at most {} {} off.",
            counted(sampled, "curve is", "curves are"),
            format_significant(path2::CURVE_TOLERANCE / unit.millimeters(), 1),
            unit.suffix()
        )));
    }
    lines
}

fn line<'a, M>(note: FlatNote) -> StatusLine<'a, M> {
    let text = text(note);
    if note.warns() {
        StatusLine::warning(text)
    } else {
        StatusLine::info(text)
    }
}

fn text(note: FlatNote) -> String {
    match note {
        FlatNote::GoesOn => "The part goes on past this face. Only the face is in the file.".into(),
        FlatNote::Blocked(count) => format!(
            "{} before cutting.",
            counted(
                count,
                "hole is not clear all the way. Check it",
                "holes are not clear all the way. Check them"
            )
        ),
        FlatNote::Missing(count) => format!(
            "{} not in the file. Check the part before cutting.",
            counted(
                count,
                "hole through the part is",
                "holes through the part are"
            )
        ),
        FlatNote::Slanted(count) => format!(
            "{} not go straight through. The file has the shape on this face.",
            counted(count, "hole does", "holes do")
        ),
        FlatNote::UnknownDepth => {
            "No flat side lies behind this face. Check that every hole goes through.".into()
        }
        FlatNote::Unchecked => {
            "Some places of the part could not be checked. Check every hole before cutting.".into()
        }
        FlatNote::OtherSide => {
            "The part is larger below this face. The file has its full outline.".into()
        }
        FlatNote::Pockets(count) => format!(
            "{} on the layer POCKET.",
            counted(count, "pocket is", "pockets are")
        ),
        FlatNote::Narrowed(count) => format!(
            "{} wider in places. The file has the narrowest size.",
            counted(count, "hole is", "holes are")
        ),
        FlatNote::Stepped(count) => format!(
            "{} more than one depth. The file has only the rim.",
            counted(count, "pocket has", "pockets have")
        ),
        FlatNote::OtherPockets(count) => format!(
            "{} on the other side left out.",
            counted(count, "pocket", "pockets")
        ),
        FlatNote::OtherSideNotFlat => {
            "The other side is not flat. What is on it is left out.".into()
        }
        FlatNote::RaisedHoles(count) => format!(
            "{} through a raised part left out.",
            counted(count, "hole", "holes")
        ),
        FlatNote::Open(count) => format!(
            "{} as drawn.",
            counted(
                count,
                "line or outline is open. It is cut",
                "lines or outlines are open. They are cut"
            )
        ),
        FlatNote::Raised(count) => format!(
            "{} on the face left out.",
            counted(count, "raised part", "raised parts")
        ),
    }
}

/// `1 hole is` or `3 holes are`.
#[must_use]
pub fn counted(count: usize, one: &str, several: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { several })
}
