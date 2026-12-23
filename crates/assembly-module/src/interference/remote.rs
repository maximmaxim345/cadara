//! A check whose pairs another instance of this same build compares, such as a Web Worker.
//!
//! A message holds its content as JSON after its length, then the shapes as the children of one
//! kernel compound.

use super::{compare_placed, Check, Gap, Overlap, Piece};
use nalgebra::Isometry3;
use occara::shape::{Compound, OperationError, Shape};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

#[derive(Serialize, Deserialize)]
struct Request {
    /// The parts to compare, each by the index of its shape and where it is placed.
    parts: Vec<(usize, Isometry3<f64>)>,
    /// The pairs to compare in turn, by index in `parts`.
    pairs: Vec<(usize, usize)>,
}

/// An [`Overlap`] without its solid, which is the only shape of its message.
#[derive(Serialize, Deserialize)]
enum Found {
    Clear(Gap),
    Contact([f64; 3]),
    Interference { volume: f64 },
    Failed,
}

/// Error of [`serve`].
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("The check is cut short.")]
    Short,
    #[error("The check is not valid: {0}.")]
    Json(#[from] serde_json::Error),
    #[error("The check names a part it does not hold.")]
    Index,
    #[error(transparent)]
    Shapes(#[from] OperationError),
}

fn write<T: Serialize>(content: &T, shapes: &[Shape]) -> Result<Vec<u8>, OperationError> {
    let json = serde_json::to_vec(content).expect("indices and numbers serialize to JSON");
    let mut all = Compound::builder();
    for shape in shapes {
        all.add(shape);
    }
    let shapes = all.build().write_binary()?;
    let mut bytes = Vec::with_capacity(8 + json.len() + shapes.len());
    bytes.extend_from_slice(&(json.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&json);
    bytes.extend_from_slice(&shapes);
    Ok(bytes)
}

fn read<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, Vec<Shape>), ServeError> {
    let (length, rest) = bytes.split_first_chunk::<8>().ok_or(ServeError::Short)?;
    let length = usize::try_from(u64::from_le_bytes(*length)).map_err(|_| ServeError::Short)?;
    let (json, shapes) = rest.split_at_checked(length).ok_or(ServeError::Short)?;
    Ok((
        serde_json::from_slice(json)?,
        Shape::read_binary(shapes)?.children(),
    ))
}

impl Check {
    /// The pairs not compared yet, for [`serve`] of this build to compare, whose replies
    /// [`Self::land`] takes in turn.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel can't write the parts.
    pub fn request(&self) -> Result<Vec<u8>, OperationError> {
        let mut request = Request {
            parts: Vec::new(),
            pairs: Vec::new(),
        };
        // Each shape goes once however often it is placed, and without its triangles, which no comparison reads.
        let mut sources: Vec<&Shape> = Vec::new();
        let mut index = vec![None; self.parts.len()];
        let mut part = |at: usize, request: &mut Request| {
            *index[at].get_or_insert_with(|| {
                let Piece {
                    shape, placement, ..
                } = &self.parts[at];
                let source = sources
                    .iter()
                    .position(|s| s.is_same(shape))
                    .unwrap_or_else(|| {
                        sources.push(shape);
                        sources.len() - 1
                    });
                request.parts.push((source, *placement));
                request.parts.len() - 1
            })
        };
        for &pair in &self.pending[self.compared()..] {
            let (a, b) = self.pairs[pair];
            let pair = (part(a, &mut request), part(b, &mut request));
            request.pairs.push(pair);
        }
        let shapes = sources
            .into_iter()
            .map(Shape::deep_copy)
            .collect::<Result<Vec<_>, _>>()?;
        write(&request, &shapes)
    }

    /// Takes the reply of [`serve`] for the next pair not compared yet, `None` for one that broke
    /// down on it. A pair that lands after the check stopped is dropped.
    pub fn land(&self, reply: Option<&[u8]>) {
        let Some(&pair) = self
            .pending
            .get(self.compared())
            .filter(|_| !self.stopped())
        else {
            return;
        };
        let landed = |reply| {
            let (found, mut shapes) = read(reply).ok()?;
            Some(match found {
                Found::Clear(gap) => Overlap::Clear(gap),
                Found::Contact(at) => Overlap::Contact(at),
                Found::Interference { volume } => Overlap::Interference {
                    volume,
                    solid: shapes.pop()?,
                },
                Found::Failed => Overlap::Failed,
            })
        };
        let overlap = reply.map_or(Overlap::BrokeDown, |reply| {
            landed(reply).unwrap_or(Overlap::Failed)
        });
        self.overlaps()[pair] = Some(overlap);
        self.taken.fetch_add(1, Ordering::SeqCst);
        self.compared.fetch_add(1, Ordering::SeqCst);
    }
}

/// Compares the pairs of `request`, handing the reply of each to `landed` before the next.
///
/// # Errors
/// Returns [`ServeError`] when [`Check::request`] of this build did not write `request`.
pub fn serve(request: &[u8], mut landed: impl FnMut(Vec<u8>)) -> Result<(), ServeError> {
    let (request, shapes): (Request, _) = read(request)?;
    let part = |at: usize| {
        let (shape, placement) = request.parts.get(at).ok_or(ServeError::Index)?;
        Ok::<_, ServeError>((shapes.get(*shape).ok_or(ServeError::Index)?, placement))
    };
    for &(a, b) in &request.pairs {
        let ((a, a_at), (b, b_at)) = (part(a)?, part(b)?);
        let (found, solid) = match compare_placed(a, a_at, b, b_at) {
            Overlap::Clear(gap) => (Found::Clear(gap), None),
            Overlap::Contact(at) => (Found::Contact(at), None),
            Overlap::Interference { volume, solid } => {
                (Found::Interference { volume }, Some(solid))
            }
            Overlap::Failed | Overlap::BrokeDown => (Found::Failed, None),
        };
        landed(write(&found, solid.as_slice())?);
    }
    Ok(())
}
