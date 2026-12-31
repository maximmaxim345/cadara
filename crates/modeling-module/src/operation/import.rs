//! Import steps: the solids of a file attached to the project.

use crate::step_error::ImportError;
use occara::geom::{Point, Transformation};
use occara::shape::{Compound, Shape};
use occara::step::{
    self, Location, Occurrence, ReadWatch, Srgb, StepModel, StepSolid, StepTree, TreeContent,
    TreeProduct, TreeSolid,
};
use project::{Attachment, AttachmentId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

texts::area!(words, "import");

mod away;
mod kept;
pub(crate) mod names;
mod revision;
pub(crate) mod stl;

use crate::expression::LengthUnit;
pub use away::{answer, Away, AWAY};
pub use kept::{unkept, KeepError, Unkept, KEPT_FROM};
pub use names::ImportNames;
pub use revision::{compare, not_compared, FaceCounts, Replacement, Revision};
pub use stl::TRIANGLES;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Import {
    /// The file, stored as a project attachment.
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
    /// The [`ImportNames`] of the file, stored as a project attachment once the file was replaced,
    /// `None` for names by position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<project::AttachmentId>,
    #[serde(default, skip_serializing_if = "FileFormat::is_step")]
    pub format: FileFormat,
}

/// How the bytes of an imported file are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileFormat {
    #[default]
    Step,
    /// Triangles without a unit, which the user gives.
    Stl(LengthUnit),
}

impl FileFormat {
    #[must_use]
    pub fn is_step(&self) -> bool {
        *self == Self::Step
    }

    /// The format `file` looks like, in millimeters without a unit.
    fn of(file: &[u8]) -> Self {
        if stl::is_stl(file) {
            Self::Stl(LengthUnit::Millimeter)
        } else {
            Self::Step
        }
    }

    /// The format of a file like this one in place of one of the format `before`, whose unit it keeps.
    #[must_use]
    pub const fn in_place_of(self, before: Self) -> Self {
        match (self, before) {
            (Self::Stl(_), Self::Stl(_)) => before,
            _ => self,
        }
    }

    /// What `file` of this format holds, read on the first call and held as long as `file`.
    #[must_use]
    pub fn contents(self, file: &Attachment) -> Arc<FileContents> {
        match self {
            Self::Step => contents(file),
            Self::Stl(LengthUnit::Millimeter) => stl_contents::<0>(file),
            Self::Stl(LengthUnit::Centimeter) => stl_contents::<1>(file),
            Self::Stl(LengthUnit::Meter) => stl_contents::<2>(file),
            Self::Stl(LengthUnit::Inch) => stl_contents::<3>(file),
        }
    }
}

/// The contents of an STL file in the unit at `UNIT` of [`LengthUnit::ALL`].
struct AsStl<const UNIT: usize>(Arc<FileContents>);

fn stl_contents<const UNIT: usize>(file: &Attachment) -> Arc<FileContents> {
    let read = file.memo(|bytes| AsStl::<UNIT>::read(bytes, &ReadWatch::new()));
    Arc::clone(&read.0)
}

impl<const UNIT: usize> AsStl<UNIT> {
    fn read(bytes: &[u8], watch: &ReadWatch) -> Self {
        let read = stl::solids(bytes, LengthUnit::ALL[UNIT].millimeters(), watch);
        Self(Arc::new(read.map(of_solids)))
    }
}

/// `solids` as a file with one part without a name, which left `skipped` surfaces out.
fn of_solids((solids, skipped): (Vec<Shape>, usize)) -> StepTree {
    let unnamed = |shape: &Shape| StepSolid {
        shape: shape.clone(),
        name: None,
        color: None,
    };
    StepTree {
        roots: vec![Occurrence {
            name: None,
            product: 0,
            location: Location::default(),
            scale: 1.0,
            color: None,
        }],
        flat: StepModel {
            solids: solids.iter().map(unnamed).collect(),
            skipped,
        },
        products: vec![TreeProduct {
            name: None,
            content: TreeContent::Part {
                solids: solids
                    .into_iter()
                    .map(|shape| TreeSolid { shape, color: None })
                    .collect(),
                skipped,
            },
        }],
        missing_files: Vec::new(),
        unmade: Vec::new(),
        misplaced: Vec::new(),
        distorts: false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImportChange {
    /// Takes the file, part and names of another import as a whole, so two people replacing a
    /// file at once never mix them.
    ReplaceFile(Import),
}

impl ImportChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::ReplaceFile(_) => "Replace file",
        }
    }
}

impl crate::operation::Operation for Import {
    type Change = ImportChange;

    fn apply_change(&mut self, change: ImportChange) {
        match change {
            ImportChange::ReplaceFile(import) => *self = import,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<ImportChange> {
        if self == target {
            vec![]
        } else {
            vec![ImportChange::ReplaceFile(target.clone())]
        }
    }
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
    /// Least X, Y and Z of all solids in mm.
    pub corner: [f64; 3],
    /// Shells and faces outside any solid, counted where the file places them.
    pub skipped: usize,
    /// Names of the other files parts of this one lie in.
    pub missing_files: Vec<String>,
    /// What comes in without a shape, by the names of the parts.
    pub damaged: Vec<Damage>,
    /// Names of the products at the origin of what places them, as the file is damaged where it
    /// says their place. Empty for those without one.
    pub misplaced: Vec<String>,
    /// How the file was read. One without a unit was read in millimeters, as `size` and `corner` are.
    pub format: FileFormat,
    /// How many of the solids have a shape, counted where the file places them.
    pub bodies: usize,
    /// How many faces all solids have.
    pub faces: usize,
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
    /// A part, how many solids it has and how many of them are damaged.
    Part {
        solids: usize,
        damaged: usize,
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
    fn new(tree: &StepTree, format: FileFormat) -> Self {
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
                        damaged: solids.iter().filter(|solid| solid.is_damaged()).count(),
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
            corner: low.map(|least| if least.is_finite() { least } else { 0.0 }),
            skipped: tree.flat.skipped,
            missing_files: tree.missing_files.clone(),
            damaged: Damage::of(&tree.flat.solids, &tree.unmade),
            misplaced: tree.misplaced.clone(),
            format,
            bodies: usable(&tree.flat.solids).count(),
            faces: tree
                .flat
                .solids
                .iter()
                .map(|solid| solid.shape.faces().count())
                .sum(),
        }
    }

    /// This outline, for a file that is new to the project.
    ///
    /// # Errors
    /// Returns [`ImportError::Numbers`] when all its parts are damaged.
    pub fn for_import(self) -> Result<Self, ImportError> {
        let damaged = |part: &OutlineProduct| matches!(part.content, OutlineContent::Part { solids, damaged } if solids == damaged);
        if self.parts().next().is_some() && self.parts().all(damaged) {
            return Err(ImportError::Numbers);
        }
        Ok(self)
    }

    /// What is wrong with the parts of the file, a line for each kind.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        damages(&self.damaged, &self.misplaced)
    }

    /// This outline of a file without a unit, when its lengths are in `unit`.
    #[must_use]
    pub fn in_unit(self, unit: LengthUnit) -> Self {
        let FileFormat::Stl(read) = self.format else {
            return self;
        };
        let scaled = |lengths: [f64; 3]| {
            lengths.map(|length| length / read.millimeters() * unit.millimeters())
        };
        Self {
            size: scaled(self.size),
            corner: scaled(self.corner),
            format: FileFormat::Stl(unit),
            ..self
        }
    }

    /// What of this file takes the place of `part` of another one: the part of the same name,
    /// else the only part there is. `None` when neither exists.
    #[must_use]
    pub fn counterpart(&self, part: &FilePart) -> Option<FilePart> {
        let named = |product: &OutlineProduct| FilePart {
            product: product.name.clone(),
            nth: product.nth,
            scale: part.scale,
        };
        let same = self
            .parts()
            .find(|product| (&product.name, product.nth) == (&part.product, part.nth));
        let mut parts = self.parts();
        let only = parts.next().filter(|_| parts.next().is_none());
        same.or(only).map(named)
    }

    /// The parts of the file a step can import.
    pub fn parts(&self) -> impl Iterator<Item = &OutlineProduct> {
        self.products.iter().filter(
            |product| matches!(product.content, OutlineContent::Part { solids, .. } if solids > 0),
        )
    }
}

impl Import {
    /// What `file`, the attachment of this step, holds as this step reads it.
    pub(crate) fn contents(&self, file: &Attachment) -> Arc<FileContents> {
        let contents = self.format.contents(file);
        if self.placed_as_written || !contents.as_ref().as_ref().is_ok_and(|tree| tree.distorts) {
            return contents;
        }
        let old = file.memo(|_| {
            let read = unless_cut_off(file, || away::read(file, true, &ReadWatch::new()));
            AsKernel(Arc::new(read))
        });
        file.forget_memo(|old: &AsKernel| may_pass(&old.0));
        Arc::clone(&old.0)
    }
}

/// The contents of a file with mirrored and scaled placements as the kernel reads them.
struct AsKernel(Arc<FileContents>);

/// What reading an imported file gives.
pub type FileContents = Result<StepTree, ImportError>;

fn may_pass(contents: &FileContents) -> bool {
    contents.as_ref().is_err_and(ImportError::may_pass)
}

/// The files whose read was cut off as memory ran out. A read of one is likely cut off again, so no
/// step starts one for a change of its part.
static CUT_OFF: Mutex<BTreeSet<AttachmentId>> = Mutex::new(BTreeSet::new());

fn cut_off() -> MutexGuard<'static, BTreeSet<AttachmentId>> {
    CUT_OFF.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Has steps read the files again whose read was cut off, as when the user opens a document.
pub fn try_again() {
    cut_off().clear();
}

/// Whether reading `file` was cut off, and nobody asked for another try since.
pub(crate) fn was_cut_off(file: AttachmentId) -> bool {
    cut_off().contains(&file)
}

/// What `read` gives for `file`, not called when an earlier read was cut off.
fn unless_cut_off(file: &Attachment, read: impl FnOnce() -> FileContents) -> FileContents {
    if was_cut_off(file.id()) {
        return Err(ImportError::NoMemory);
    }
    let read = read();
    if matches!(read, Err(ImportError::NoMemory)) {
        cut_off().insert(file.id());
    }
    read
}

/// What the STEP file `file` holds, read on the first call, or loaded when a session before kept what it read,
/// and held as long as `file`, but for an error that may pass.
#[must_use]
pub fn contents(file: &Attachment) -> Arc<FileContents> {
    let read = || unless_cut_off(file, || away::read(file, false, &ReadWatch::new()));
    let contents = file.memo(|_| kept::load(file).map_or_else(read, Ok));
    // Only now, so another thread finds the kept bytes or the contents at any time.
    file.forget_read();
    file.forget_memo(may_pass);
    contents
}

/// Reads `file` ahead of the steps that import it, seen and stopped through `watch`, and says
/// what it holds, or why no step can.
///
/// `None` when `watch` stopped it, which keeps nothing. A file whose read was cut off is tried
/// again.
#[must_use]
pub fn read_ahead(file: &Attachment, watch: &ReadWatch) -> Option<Result<Outline, ImportError>> {
    let format = FileFormat::of(file);
    let outline =
        |contents: &FileContents| solids_of(contents).map(|tree| Outline::new(tree, format));
    if !format.is_step() {
        let contents = if let Some(contents) = file.memoized::<AsStl<0>>() {
            contents
        } else {
            let read = AsStl::<0>::read(file, watch);
            if watch.stopped() {
                return None;
            }
            file.memo(|_| read)
        };
        return Some(outline(&contents.0));
    }
    let read = if let Some(tree) = kept::load(file) {
        Ok(tree)
    } else if let Some(contents) = file.memoized::<FileContents>() {
        return Some(outline(&contents));
    } else {
        cut_off().remove(&file.id());
        unless_cut_off(file, || away::read(file, false, watch))
    };
    if watch.stopped() {
        return None;
    }
    let contents = file.memo::<FileContents>(|_| read);
    file.forget_read();
    file.forget_memo(may_pass);
    Some(outline(&contents))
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
    let tree = contents.as_ref().map_err(Clone::clone)?;
    if tree.flat.solids.is_empty() {
        return Err(if tree.missing_files.is_empty() {
            ImportError::NoSolids
        } else {
            ImportError::OtherFiles(tree.missing_files.clone())
        });
    }
    Ok(tree)
}

/// `names` of parts of a file as a list, where the empty one stands for the parts without a name.
#[must_use]
pub fn part_names(names: &[String]) -> String {
    let unnamed = words::import_unnamed_parts();
    let names = names.iter().map(|name| match name.as_str() {
        "" => unnamed,
        name => name,
    });
    names.collect::<Vec<_>>().join(", ")
}

/// Bodies of the parts of one name that come in without a shape, as the file is damaged there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Damage {
    /// Empty for parts without a name.
    pub part: String,
    pub missing: usize,
    /// How many bodies the parts have, the missing ones included.
    pub bodies: usize,
}

impl Damage {
    /// The damage in `solids` and of the parts `unmade`, which have none among them, sorted by name.
    pub(crate) fn of(solids: &Solids, unmade: &[String]) -> Vec<Self> {
        let unmade = unmade.iter().map(|part| (part.as_str(), (1, 1)));
        let mut parts: BTreeMap<&str, (usize, usize)> = unmade.collect();
        for solid in solids {
            let name = solid.name.as_deref().unwrap_or_default();
            let (missing, bodies) = parts.entry(name).or_default();
            *missing += usize::from(solid.is_damaged());
            *bodies += 1;
        }
        let damaged = parts.into_iter().filter(|(_, (missing, _))| *missing > 0);
        damaged
            .map(|(part, (missing, bodies))| Self {
                part: part.to_owned(),
                missing,
                bodies,
            })
            .collect()
    }
}

impl std::fmt::Display for Damage {
    /// The name of the part, with how many bodies are missing unless all are.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let part = match self.part.as_str() {
            "" => words::import_unnamed_parts(),
            part => part,
        };
        if self.missing == self.bodies {
            f.write_str(part)
        } else {
            f.write_str(&words::import_damaged_bodies(
                part,
                self.missing,
                self.bodies,
            ))
        }
    }
}

/// `damaged` as a list.
#[must_use]
pub fn damaged_parts(damaged: &[Damage]) -> String {
    let parts: Vec<_> = damaged.iter().map(ToString::to_string).collect();
    parts.join(", ")
}

/// Says which bodies come in without a shape and which parts away from their place.
pub(crate) fn damages(damaged: &[Damage], misplaced: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    if !damaged.is_empty() {
        lines.push(words::import_damaged_parts(damaged_parts(damaged)));
    }
    if !misplaced.is_empty() {
        lines.push(words::import_misplaced_parts(part_names(misplaced)));
    }
    lines
}

/// The solids an import brings in with the names of their parts and their colors.
pub(crate) type Solids = [StepSolid];

/// What [`all_solids`] gives, unless each of them is damaged.
pub(crate) fn solids(
    contents: &FileContents,
    part: Option<&FilePart>,
) -> Result<Vec<StepSolid>, ImportError> {
    let solids = all_solids(contents, part)?;
    if usable(&solids).next().is_none() {
        return Err(ImportError::Numbers);
    }
    Ok(solids)
}

/// Those of `solids` that are not damaged.
fn usable(solids: &Solids) -> impl Iterator<Item = &StepSolid> {
    solids.iter().filter(|solid| !solid.is_damaged())
}

/// The solids of `part` where the part has them, or with `None` every one where the file places it,
/// also the damaged ones ([`StepSolid::is_damaged`]).
fn all_solids(
    contents: &FileContents,
    part: Option<&FilePart>,
) -> Result<Vec<StepSolid>, ImportError> {
    let tree = solids_of(contents)?;
    let Some(part) = part else {
        return Ok(tree.flat.solids.clone());
    };
    let product = part.of(tree).ok_or(ImportError::MissingPart)?;
    let TreeContent::Part { solids, .. } = &product.content else {
        return Err(ImportError::MissingPart);
    };
    if solids.is_empty() {
        return Err(ImportError::NoSolids);
    }
    solids
        .iter()
        .map(|solid| {
            let shape = if solid.is_damaged() || part.scale.is_one() {
                solid.shape.clone()
            } else {
                let scaling =
                    Transformation::scaling(&Point::new(0.0, 0.0, 0.0), part.scale.factor());
                let scaled = solid
                    .shape
                    .transform_op(&scaling)
                    .shape()
                    .map_err(|_| ImportError::Kernel)?;
                // Scaling makes new numbers, which can be too large to work with.
                if step::is_usable(&scaled) {
                    scaled
                } else {
                    Compound::builder().build()
                }
            };
            Ok(StepSolid {
                shape,
                name: product.name.clone(),
                color: solid.color,
            })
        })
        .collect()
}
