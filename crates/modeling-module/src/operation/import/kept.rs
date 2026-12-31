//! What reading a STEP file gave as bytes, which a later session loads instead of reading the
//! file again, and which the process that reads it for the app sends back. A read by another
//! version of the reader or of another file counts as none.

use super::FileContents;
use occara::shape::{Compound, Shape};
use occara::step::{
    Location, Occurrence, Srgb, StepModel, StepSolid, StepTree, TreeContent, TreeProduct,
    TreeSolid, READER,
};
use project::{Attachment, AttachmentId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Files smaller than this read fast enough to be read again in every session.
pub const KEPT_FROM: usize = 1 << 20;

/// Raised when [`Kept`] changes, so older bytes count as none.
const FORMAT: u32 = 4;

/// A [`StepTree`] without its shapes, which follow as the children of one compound: the solids of
/// each product, then those of the whole file.
#[derive(Serialize, Deserialize)]
struct Kept {
    products: Vec<(Option<String>, Content)>,
    roots: Vec<Placed>,
    /// The name and color of each solid of the whole file.
    solids: Vec<(Option<String>, Option<Srgb>)>,
    skipped: usize,
    missing_files: Vec<String>,
    damaged: Vec<String>,
    misplaced: Vec<String>,
    distorts: bool,
}

#[derive(Serialize, Deserialize)]
enum Content {
    /// The color of each solid.
    Part {
        solids: Vec<Option<Srgb>>,
        skipped: usize,
    },
    Assembly(Vec<Placed>),
}

/// An [`Occurrence`].
#[derive(Serialize, Deserialize)]
struct Placed {
    name: Option<String>,
    product: usize,
    location: Location,
    scale: f64,
    color: Option<Srgb>,
}

/// What the kept read of `file` starts with, before the hash of the rest.
fn head(file: AttachmentId) -> String {
    format!("CADara read {FORMAT} {READER} {file}\n")
}

/// Marks a file whose read was kept or loaded, so nobody writes it again.
struct Settled;

/// What was read from a file and is not kept yet.
pub struct Unkept {
    file: AttachmentId,
    contents: Arc<FileContents>,
}

impl Unkept {
    /// The bytes for [`Attachment::keep_read`] in a later session.
    ///
    /// # Errors
    /// Returns [`KeepError`] when the kernel can't write the shapes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, KeepError> {
        let contents = self.contents.as_ref().as_ref();
        let tree = contents.map_err(|_| KeepError::Unread)?;
        write(self.file, tree)
    }
}

/// What was read from `file` here, given out once. `None` when nothing was, when a session before
/// kept it and for a file smaller than [`KEPT_FROM`].
#[must_use]
pub fn unkept(file: &Attachment) -> Option<Unkept> {
    if file.len() < KEPT_FROM || file.memoized::<Settled>().is_some() {
        return None;
    }
    let contents = file.memoized::<FileContents>()?;
    file.memo(|_| Settled);
    contents.is_ok().then(|| Unkept {
        file: file.id(),
        contents,
    })
}

/// The contents of `file` from the bytes a session before kept, `None` without any and when they
/// are damaged, of another version or of another file.
pub(super) fn load(file: &Attachment) -> Option<StepTree> {
    let tree = read(file.id(), &file.kept_read()?);
    if tree.is_some() {
        file.memo(|_| Settled);
    }
    tree
}

pub(super) fn write(file: AttachmentId, tree: &StepTree) -> Result<Vec<u8>, KeepError> {
    let mut shapes = Compound::builder();
    let products = tree.products.iter().map(|product| {
        let content = match &product.content {
            TreeContent::Part { solids, skipped } => {
                for solid in solids {
                    shapes.add(&solid.shape);
                }
                Content::Part {
                    solids: solids.iter().map(|solid| solid.color).collect(),
                    skipped: *skipped,
                }
            }
            TreeContent::Assembly(occurrences) => Content::Assembly(placed(occurrences)),
        };
        (product.name.clone(), content)
    });
    let products = products.collect();
    for solid in &tree.flat.solids {
        shapes.add(&solid.shape);
    }
    let kept = Kept {
        products,
        roots: placed(&tree.roots),
        solids: (tree.flat.solids.iter())
            .map(|solid| (solid.name.clone(), solid.color))
            .collect(),
        skipped: tree.flat.skipped,
        missing_files: tree.missing_files.clone(),
        damaged: tree.damaged.clone(),
        misplaced: tree.misplaced.clone(),
        distorts: tree.distorts,
    };
    let json = serde_json::to_vec(&kept)?;
    let mut rest = (json.len() as u64).to_le_bytes().to_vec();
    rest.extend_from_slice(&json);
    rest.extend_from_slice(&shapes.build().write_binary()?);
    let mut bytes = head(file).into_bytes();
    bytes.extend_from_slice(AttachmentId::of(&rest).to_string().as_bytes());
    bytes.extend_from_slice(&rest);
    Ok(bytes)
}

/// Error of [`Unkept::to_bytes`].
#[derive(Debug, thiserror::Error)]
pub enum KeepError {
    #[error("The file holds nothing to keep.")]
    Unread,
    #[error("What was read could not be written: {0}")]
    Json(#[from] serde_json::Error),
    #[error("The shapes could not be written: {0}")]
    Shapes(#[from] occara::shape::OperationError),
}

fn placed(occurrences: &[Occurrence]) -> Vec<Placed> {
    let occurrences = occurrences.iter().cloned();
    occurrences
        .map(|occurrence| Placed {
            name: occurrence.name,
            product: occurrence.product,
            location: occurrence.location,
            scale: occurrence.scale,
            color: occurrence.color,
        })
        .collect()
}

/// The contents [`write()`] made these bytes of, `None` as for [`load`].
pub(super) fn read(file: AttachmentId, bytes: &[u8]) -> Option<StepTree> {
    let (hash, rest) = bytes
        .strip_prefix(head(file).as_bytes())?
        .split_first_chunk::<64>()?;
    // The kernel trusts the shapes it reads, so damaged ones could crash it.
    if AttachmentId::of(rest).to_string().as_bytes() != hash {
        return None;
    }
    let (length, rest) = rest.split_first_chunk::<8>()?;
    let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
    let (json, shapes) = rest.split_at_checked(length)?;
    let kept: Kept = serde_json::from_slice(json).ok()?;
    let mut shapes = Shape::read_binary(shapes).ok()?.children().into_iter();
    let products = kept.products.into_iter().map(|(name, content)| {
        let content = match content {
            Content::Part { solids, skipped } => TreeContent::Part {
                // The colors end the zip, which else takes one shape too many.
                solids: (solids.into_iter().zip(shapes.by_ref()))
                    .map(|(color, shape)| TreeSolid { shape, color })
                    .collect(),
                skipped,
            },
            Content::Assembly(placed) => TreeContent::Assembly(occurrences(placed)),
        };
        TreeProduct { name, content }
    });
    let products = products.collect();
    if shapes.len() != kept.solids.len() {
        return None;
    }
    let solids = shapes.zip(kept.solids);
    Some(StepTree {
        products,
        roots: occurrences(kept.roots),
        flat: StepModel {
            solids: solids
                .map(|(shape, (name, color))| StepSolid { shape, name, color })
                .collect(),
            skipped: kept.skipped,
        },
        missing_files: kept.missing_files,
        damaged: kept.damaged,
        misplaced: kept.misplaced,
        distorts: kept.distorts,
    })
}

fn occurrences(placed: Vec<Placed>) -> Vec<Occurrence> {
    let placed = placed.into_iter();
    placed
        .map(|placed| Occurrence {
            name: placed.name,
            product: placed.product,
            location: placed.location,
            scale: placed.scale,
            color: placed.color,
        })
        .collect()
}
