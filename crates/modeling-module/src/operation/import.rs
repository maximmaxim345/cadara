//! Import steps: the solids of a file attached to the project.

use crate::step_error::ImportError;
use occara::step::{
    Location, Occurrence, ReadWatch, Srgb, StepReadError, StepTree, TreeContent, TreeProduct,
};
use project::Attachment;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Import {
    /// The STEP file, stored as a project attachment.
    pub attachment: project::AttachmentId,
    /// Name of the imported file.
    pub file_name: String,
    /// Places mirrored and scaled parts as the file means them, where steps saved before it
    /// keep them unmirrored and scaled by the inverse, as the kernel reads them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub placed_as_written: bool,
    /// The part of the file the step brings in, `None` for every solid where the file places it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<FilePart>,
}

/// A product of an imported file, a part or an assembly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilePart {
    /// Its name, empty when the file gives none.
    pub product: String,
    /// How many products of the same name the file holds before it.
    pub nth: u32,
    #[serde(default, skip_serializing_if = "Scale::is_one")]
    pub scale: Scale,
}

impl FilePart {
    /// The product it names in `tree`.
    pub(crate) fn of<'t>(&self, tree: &'t StepTree) -> Option<&'t TreeProduct> {
        tree.product(&self.product, usize::try_from(self.nth).ok()?)
    }
}

/// The factor a product is scaled by, negative when it is also mirrored through its origin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Scale(f64);

impl Scale {
    /// How far a factor lies from 1 or -1 by rounding alone.
    const ROUNDING: f64 = 1e-9;

    /// `factor`, as 1 or -1 where it differs from them by rounding.
    #[must_use]
    pub fn new(factor: f64) -> Self {
        let whole = factor.signum();
        Self(if (factor - whole).abs() <= Self::ROUNDING {
            whole
        } else {
            factor
        })
    }

    #[must_use]
    pub const fn factor(self) -> f64 {
        self.0
    }

    #[must_use]
    pub fn mirrors(self) -> bool {
        self.0 < 0.0
    }

    /// Whether it changes the size, mirrored or not.
    #[must_use]
    pub fn resizes(self) -> bool {
        Self(self.0.abs()) != Self::default()
    }

    #[must_use]
    pub fn is_one(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for Scale {
    fn default() -> Self {
        Self(1.0)
    }
}

impl Eq for Scale {}

impl Hash for Scale {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

/// The products of a file and where it places them, without their shapes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    /// Every product once, in the order the file places them first.
    pub products: Vec<OutlineProduct>,
    /// What the file places outside of any assembly.
    pub roots: Vec<PlacedProduct>,
    /// Extent of all solids along X, Y and Z in mm.
    pub size: [f64; 3],
    /// Shells and faces outside any solid, counted where the file places them.
    pub skipped: usize,
    /// Names of the other files parts of this one lie in.
    pub missing_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutlineProduct {
    /// Empty when the file gives none.
    pub name: String,
    /// How many products of the same name come before it.
    pub nth: u32,
    pub content: OutlineContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OutlineContent {
    /// A part and how many solids it has.
    Part {
        solids: usize,
    },
    Assembly(Vec<PlacedProduct>),
}

/// A product placed once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedProduct {
    /// Empty when the file gives none.
    pub name: String,
    /// Index into [`Outline::products`].
    pub product: usize,
    /// Where the product lies once scaled by `scale`.
    pub location: Location,
    pub scale: Scale,
}

impl Outline {
    fn new(tree: &StepTree) -> Self {
        let count = |n: usize| u32::try_from(n).expect("a file holds fewer products");
        let placed = |occurrences: &[Occurrence]| -> Vec<PlacedProduct> {
            occurrences
                .iter()
                .map(|occurrence| PlacedProduct {
                    name: occurrence.name.clone().unwrap_or_default(),
                    product: occurrence.product,
                    location: occurrence.location,
                    scale: Scale::new(occurrence.scale),
                })
                .collect()
        };
        let products = tree.products.iter().enumerate().map(|(index, product)| {
            let (name, nth) = tree.key(index);
            OutlineProduct {
                name: name.to_owned(),
                nth: count(nth),
                content: match &product.content {
                    TreeContent::Part { solids, .. } => OutlineContent::Part {
                        solids: solids.len(),
                    },
                    TreeContent::Assembly(occurrences) => {
                        OutlineContent::Assembly(placed(occurrences))
                    }
                },
            }
        });
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for (min, max) in tree
            .flat
            .solids
            .iter()
            .filter_map(|solid| solid.shape.bounding_box())
        {
            for axis in 0..3 {
                low[axis] = low[axis].min(min[axis]);
                high[axis] = high[axis].max(max[axis]);
            }
        }
        Self {
            products: products.collect(),
            roots: placed(&tree.roots),
            size: std::array::from_fn(|axis| (high[axis] - low[axis]).max(0.0)),
            skipped: tree.flat.skipped,
            missing_files: tree.missing_files.clone(),
        }
    }
}

impl Import {
    /// What `file`, the attachment of this step, holds as this step reads it.
    pub(crate) fn contents(&self, file: &Attachment) -> Arc<FileContents> {
        let contents = contents(file);
        if self.placed_as_written || !contents.as_ref().as_ref().is_ok_and(|tree| tree.distorts) {
            return contents;
        }
        let old = file.memo(|bytes| {
            let read = occara::step::read_tree_as_kernel(bytes, &ReadWatch::new());
            AsKernel(Arc::new(read))
        });
        Arc::clone(&old.0)
    }
}

/// The contents of a file with mirrored and scaled placements as the kernel reads them.
struct AsKernel(Arc<FileContents>);

/// What reading an imported file gives.
pub type FileContents = Result<StepTree, StepReadError>;

/// What `file` holds, read on the first call and kept as long as `file`.
#[must_use]
pub fn contents(file: &Attachment) -> Arc<FileContents> {
    file.memo(|bytes| occara::step::read_tree(bytes, &ReadWatch::new()))
}

/// Reads `file` ahead of the steps that import it, seen and stopped through `watch`, and says
/// what it holds, or why no step can. `None` when `watch` stopped it, which keeps nothing.
#[must_use]
pub fn read_ahead(file: &Attachment, watch: &ReadWatch) -> Option<Result<Outline, ImportError>> {
    let read = occara::step::read_tree(file, watch);
    if matches!(read, Err(StepReadError::Stopped)) {
        return None;
    }
    let kept = file.memo::<FileContents>(|_| read);
    Some(solids_of(&kept).map(Outline::new))
}

/// The colors `file` gives what it places in the assembly `part`, outside of any for `None`, by
/// the name of the placement and how many of the same name lie before it.
///
/// None while `file` is not read. That is left to its Import steps, so a build can name the one it
/// reads in and leave it out.
#[must_use]
pub fn placement_colors(
    file: &Attachment,
    part: Option<&FilePart>,
) -> HashMap<(String, u32), Srgb> {
    let contents = file.memoized::<FileContents>();
    let Some(Ok(tree)) = contents.as_deref() else {
        return HashMap::new();
    };
    let placed = match part.map(|part| part.of(tree)) {
        None => &tree.roots,
        Some(Some(TreeProduct {
            content: TreeContent::Assembly(placed),
            ..
        })) => placed,
        Some(_) => return HashMap::new(),
    };
    let mut same: HashMap<&str, u32> = HashMap::new();
    let mut colors = HashMap::new();
    for occurrence in placed {
        let name = occurrence.name.as_deref().unwrap_or_default();
        let count = same.entry(name).or_default();
        if let Some(color) = occurrence.color {
            colors.insert((name.to_owned(), *count), color);
        }
        *count += 1;
    }
    colors
}

/// The contents of a file a step can import.
pub(crate) fn solids_of(contents: &FileContents) -> Result<&StepTree, ImportError> {
    let tree = contents.as_ref().map_err(|_| ImportError::Unreadable)?;
    if tree.flat.solids.is_empty() {
        return Err(if tree.missing_files.is_empty() {
            ImportError::NoSolids
        } else {
            ImportError::OtherFiles(tree.missing_files.clone())
        });
    }
    Ok(tree)
}
