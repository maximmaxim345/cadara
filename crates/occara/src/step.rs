//! Reading STEP files into solids, and writing named products as STEP.

use crate::error::logged;
use crate::shape::Shape;
use crate::{ffi, KernelError};
use std::collections::BTreeSet;
use std::pin::Pin;

/// Changes with the kernel and the code that reads a STEP file, so what an earlier version read
/// can be told from what this one reads.
pub const READER: &str = env!("STEP_READER");
/// Red, green and blue as sRGB codes, as a color picker shows them.
pub type Srgb = [u8; 3];

fn srgb(codes: &[u8]) -> Option<Srgb> {
    codes.try_into().ok()
}

/// The solids of a STEP file, flattened out of its assemblies in file order.
#[derive(Debug, Clone)]
pub struct StepModel {
    /// Those that are damaged have no faces, so the others keep their position in the file. The
    /// kernel hangs or crashes on shapes with numbers that are none or too large.
    pub solids: Vec<StepSolid>,
    /// Shells and faces outside any solid, which are left out.
    pub skipped: usize,
}

/// One solid of a STEP file, placed where its assembly puts it.
#[derive(Debug, Clone)]
pub struct StepSolid {
    pub shape: Shape,
    /// Name of the part the solid belongs to, `None` for unnamed parts.
    pub name: Option<String>,
    /// Color of the outermost colored placement it lies in, else of the solid as [`TreeSolid`] has it.
    pub color: Option<Srgb>,
}

impl StepSolid {
    /// Whether it only stands for a damaged solid of the file.
    #[must_use]
    pub fn is_damaged(&self) -> bool {
        self.shape.faces().next().is_none()
    }
}

/// Error returned when bytes cannot be read as STEP.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepReadError {
    #[error("The file is not a readable STEP file: {0}")]
    Kernel(#[from] KernelError),
    #[error("Reading the file was stopped.")]
    Stopped,
    #[error("Reading the file took more memory than there is.")]
    NoMemory,
}

/// The products of a STEP file and where it places them.
#[derive(Debug, Clone)]
pub struct StepTree {
    /// Every product once, in the order the file places them first.
    pub products: Vec<TreeProduct>,
    /// What the file places outside of any assembly.
    pub roots: Vec<Occurrence>,
    /// Every solid where the file places it, in file order.
    pub flat: StepModel,
    /// Names of the other files parts of this one lie in, without their folders. Their parts are left out.
    pub missing_files: Vec<String>,
    /// Names of the parts the kernel could make no solid of, empty for those without one. They hold
    /// one that [is damaged](TreeSolid::is_damaged), and [`Self::flat`] has none for them.
    pub unmade: Vec<String>,
    /// Names of the products that lie at the origin of what places them, as a number of their
    /// placement is none or too large. Empty for those without one.
    pub misplaced: Vec<String>,
    /// Whether the file mirrors or scales what it places, which [`read_tree_as_kernel`] reads wrong.
    pub distorts: bool,
}

impl StepTree {
    /// The name of the product at `index`, empty when the file gives none, and how many products
    /// before it have the same.
    #[must_use]
    pub fn key(&self, index: usize) -> (&str, usize) {
        let name = self.products[index].name.as_deref().unwrap_or_default();
        let same = |product: &&TreeProduct| product.name.as_deref().unwrap_or_default() == name;
        (name, self.products[..index].iter().filter(same).count())
    }

    /// The product [`Self::key`] gives `name` and `nth` for.
    #[must_use]
    pub fn product(&self, name: &str, nth: usize) -> Option<&TreeProduct> {
        self.products
            .iter()
            .filter(|product| product.name.as_deref().unwrap_or_default() == name)
            .nth(nth)
    }
}

#[derive(Debug, Clone)]
pub struct TreeProduct {
    /// `None` when the file gives no name.
    pub name: Option<String>,
    pub content: TreeContent,
}

#[derive(Debug, Clone)]
pub enum TreeContent {
    Part {
        /// Those that are damaged have no faces.
        solids: Vec<TreeSolid>,
        /// Shells and faces outside any solid.
        skipped: usize,
    },
    Assembly(Vec<Occurrence>),
}

/// One solid of a part, where the part has it.
#[derive(Debug, Clone)]
pub struct TreeSolid {
    pub shape: Shape,
    /// Its own color, else that of the part, else the one most of its surface has.
    pub color: Option<Srgb>,
}

impl TreeSolid {
    /// Whether it only stands for a damaged solid of the file.
    #[must_use]
    pub fn is_damaged(&self) -> bool {
        self.shape.faces().next().is_none()
    }
}

/// A product placed once.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    /// `None` when the file gives no name.
    pub name: Option<String>,
    /// Index into [`StepTree::products`].
    pub product: usize,
    /// Where the product lies once scaled by `scale`.
    pub location: Location,
    /// The factor the product is scaled by before `location` places it, negative when mirrored through its origin.
    pub scale: f64,
    /// Color of all it places, over the colors of the product itself.
    pub color: Option<Srgb>,
}

/// How far a read got, for other threads to see and to stop it.
pub struct ReadWatch(cxx::UniquePtr<ffi::StepWatch>);

impl ReadWatch {
    #[must_use]
    pub fn new() -> Self {
        Self::reporting(|_| {})
    }

    /// A watch that also calls `report` on the reading thread at each new percent.
    #[must_use]
    pub fn reporting(report: fn(u8)) -> Self {
        Self(ffi::StepWatch_new(report))
    }

    /// How much of the file is read, in percent.
    #[must_use]
    pub fn percent(&self) -> u8 {
        ffi::StepWatch_percent(&self.0)
    }

    /// Notes that a read elsewhere, such as in another process, got to `percent`.
    pub fn reach(&self, percent: u8) {
        ffi::StepWatch_reach(&self.0, percent);
    }

    /// Ends the read at its next check, with [`StepReadError::Stopped`].
    pub fn stop(&self) {
        ffi::StepWatch_stop(&self.0);
    }

    #[must_use]
    pub fn stopped(&self) -> bool {
        ffi::StepWatch_stopped(&self.0)
    }
}

impl Default for ReadWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ReadWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadWatch")
            .field("percent", &self.percent())
            .field("stopped", &self.stopped())
            .finish()
    }
}

// SAFETY: the C++ type holds two atomics and a function pointer, none of them tied to a thread.
unsafe impl Send for ReadWatch {}

// SAFETY: threads sharing the C++ type only load and store its atomics.
unsafe impl Sync for ReadWatch {}

/// Whether the kernel can work with every number `shape` holds, unlike with those of a damaged solid.
#[must_use]
pub fn is_usable(shape: &Shape) -> bool {
    logged(ffi::is_usable(&shape.0)).unwrap_or(false)
}

/// Reads the solids of a STEP file, their colors and the names of their parts.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file.
pub fn read(bytes: &[u8]) -> Result<StepModel, StepReadError> {
    Ok(read_tree(bytes, &ReadWatch::new())?.flat)
}

/// Reads the products of a STEP file and where it places them, seen and stopped through `watch`.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file, or `watch` stopped it.
pub fn read_tree(bytes: &[u8], watch: &ReadWatch) -> Result<StepTree, StepReadError> {
    read_with(bytes, watch, false)
}

/// Like [`read_tree`], but with mirrored and scaled placements as the kernel reads them: without
/// the mirror and with the inverse scale, left in the locations of the solids.
///
/// # Errors
/// Returns [`StepReadError`] when OCCT cannot read or transfer the file, or `watch` stopped it.
pub fn read_tree_as_kernel(bytes: &[u8], watch: &ReadWatch) -> Result<StepTree, StepReadError> {
    read_with(bytes, watch, true)
}

fn read_with(bytes: &[u8], watch: &ReadWatch, as_kernel: bool) -> Result<StepTree, StepReadError> {
    let tree = ffi::StepTree_read(bytes, &watch.0, as_kernel).map_err(|e| {
        if watch.stopped() {
            StepReadError::Stopped
        } else if ["std::bad_alloc", "Standard_OutOfMemory"]
            .iter()
            .any(|error| e.what().starts_with(error))
        {
            StepReadError::NoMemory
        } else {
            KernelError::from(e).into()
        }
    })?;
    let count = ffi::StepTree_products(&tree);
    let products = (0..count)
        .map(|index| {
            let content = if ffi::StepTree_is_assembly(&tree, index)? {
                TreeContent::Assembly(occurrences(&tree, index)?)
            } else {
                TreeContent::Part {
                    solids: ffi::StepTree_solids(&tree, index)?
                        .iter()
                        .enumerate()
                        .map(|(solid, shape)| {
                            Ok(TreeSolid {
                                shape: Shape(ffi::Shape_clone(shape)),
                                color: srgb(&ffi::StepTree_solid_color(&tree, index, solid)?),
                            })
                        })
                        .collect::<Result<_, cxx::Exception>>()?,
                    skipped: ffi::StepTree_skipped(&tree, index)?,
                }
            };
            Ok(TreeProduct {
                name: given_name(ffi::StepTree_product_name(&tree, index)?)
                    .filter(|name| !is_kind(name)),
                content,
            })
        })
        .collect::<Result<_, cxx::Exception>>()
        .map_err(KernelError::from)?;
    let model = ffi::StepTree_flat(&tree).map_err(KernelError::from)?;
    let solids = ffi::StepModel_solids(&model)
        .iter()
        .enumerate()
        .map(|(index, shape)| StepSolid {
            shape: Shape(ffi::Shape_clone(shape)),
            name: logged(ffi::StepModel_name(&model, index)).and_then(given_name),
            color: logged(ffi::StepModel_color(&model, index)).and_then(|color| srgb(&color)),
        })
        .collect();
    Ok(StepTree {
        products,
        roots: occurrences(&tree, count).map_err(KernelError::from)?,
        flat: StepModel {
            solids,
            skipped: ffi::StepModel_skipped(&model),
        },
        distorts: ffi::StepTree_distorts(&tree),
        unmade: given_names(ffi::StepModel_unmade(&model)),
        misplaced: given_names(ffi::StepModel_misplaced(&model)),
        missing_files: ffi::StepTree_missing_files(&tree)
            .iter()
            .filter_map(|file| file.rsplit(['/', '\\']).next())
            .map(str::to_owned)
            .collect(),
    })
}

/// Each of `names` once, all without one as the empty name.
fn given_names(names: Vec<String>) -> Vec<String> {
    let names = names.into_iter();
    let given: BTreeSet<_> = names
        .map(|name| given_name(name).unwrap_or_default())
        .collect();
    given.into_iter().collect()
}

/// What the product at `parent` places, or the file for the number of products.
fn occurrences(tree: &ffi::StepTree, parent: usize) -> Result<Vec<Occurrence>, cxx::Exception> {
    (0..ffi::StepTree_occurrences(tree, parent)?)
        .map(|index| {
            let placement = ffi::StepTree_occurrence_placement(tree, parent, index)?;
            Ok(Occurrence {
                name: given_name(ffi::StepTree_occurrence_name(tree, parent, index)?),
                product: ffi::StepTree_occurrence_product(tree, parent, index)?,
                location: std::array::from_fn(|row| {
                    std::array::from_fn(|column| placement[row * 4 + column])
                }),
                scale: placement[12],
                color: srgb(&ffi::StepTree_occurrence_color(tree, parent, index)?),
            })
        })
        .collect()
}

/// Whether `name` is the kind of a shape, which the kernel names a product after that the file
/// doesn't name. Bodies keep it in [`StepModel`], since saved imports show it.
fn is_kind(name: &str) -> bool {
    matches!(name, "SOLID" | "COMPOUND" | "COMPSOLID" | "SHELL")
}

/// `name`, unless it is empty or one OCCT's writer gives to unnamed parts and placements.
fn given_name(name: String) -> Option<String> {
    let placeholder = name.starts_with("Open CASCADE STEP translator") || name.starts_with("=>[");
    (!name.is_empty() && !placeholder).then_some(name)
}

/// Rows of a 3x4 rigid placement, its last column the translation.
pub type Location = [[f64; 4]; 3];

pub const IDENTITY: Location = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A named product of a STEP file: the part of one shape, or an assembly of placed products.
#[derive(Debug, Clone)]
pub struct Product {
    pub name: String,
    pub content: Content,
}

/// What a part is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// Not written to STEP files.
    pub name: String,
    /// Linear Rec.709, each channel 0 to 1.
    pub color: [f64; 3],
}

#[derive(Debug, Clone)]
pub enum Content {
    Part(Shape, Option<Material>),
    /// The bodies of one part in the part's own frame, which `placed` puts into an assembly.
    /// `None` for a part no assembly places.
    Bodies {
        placed: Option<Location>,
        bodies: Vec<Product>,
    },
    Assembly(Vec<(Location, Product)>),
}

impl Product {
    /// The parts inside this product, each with the location placing it in this product.
    #[must_use]
    pub fn parts(&self) -> Vec<(Location, &str, &Shape, Option<&Material>)> {
        match &self.content {
            Content::Part(shape, material) => {
                vec![(IDENTITY, self.name.as_str(), shape, material.as_ref())]
            }
            Content::Bodies { placed, bodies } => {
                let placed = placed.unwrap_or(IDENTITY);
                bodies
                    .iter()
                    .flat_map(Self::parts)
                    .map(|(inner, name, shape, material)| {
                        (compose(&placed, &inner), name, shape, material)
                    })
                    .collect()
            }
            Content::Assembly(components) => components
                .iter()
                .flat_map(|(location, product)| {
                    product
                        .parts()
                        .into_iter()
                        .map(|(inner, name, shape, material)| {
                            (compose(location, &inner), name, shape, material)
                        })
                })
                .collect(),
        }
    }

    /// This product moved by `location`: an assembly with its products moved, bodies placed there,
    /// or an assembly of the same name placing the part.
    #[must_use]
    pub fn placed(self, location: &Location) -> Self {
        let name = self.name.clone();
        let components = match self.content {
            Content::Bodies { placed, bodies } => {
                let placed = placed.map_or(*location, |inner| compose(location, &inner));
                return Self {
                    name,
                    content: Content::Bodies {
                        placed: Some(placed),
                        bodies,
                    },
                };
            }
            _ if *location == IDENTITY => return self,
            Content::Part(..) => vec![(*location, self)],
            Content::Assembly(components) => components
                .into_iter()
                .map(|(inner, product)| (compose(location, &inner), product))
                .collect(),
        };
        Self {
            name,
            content: Content::Assembly(components),
        }
    }
}

/// The placement `inner` followed by `outer`.
#[must_use]
pub fn compose(outer: &Location, inner: &Location) -> Location {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let rotated: f64 = (0..3).map(|k| outer[row][k] * inner[k][column]).sum();
            if column == 3 {
                rotated + outer[row][3]
            } else {
                rotated
            }
        })
    })
}

/// Error returned when products cannot be written as STEP.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepWriteError {
    #[error("The model could not be written as a STEP file: {0}")]
    Kernel(#[from] KernelError),
    /// The kernel reads or writes one file at a time, and a read may take long.
    #[error("A STEP file is being read. Try again once it is read, or stop it.")]
    Reading,
}

/// The STEP file of `product`, each product named, each part in the color of its
/// material and each assembly placing its products.
///
/// # Errors
/// Returns [`StepWriteError`] when a location is not rigid, a color is out of range, OCCT cannot
/// write the products or another thread reads a STEP file.
pub fn write(product: &Product) -> Result<Vec<u8>, StepWriteError> {
    let mut writer = ffi::StepWriter_new();
    add(writer.pin_mut(), product)?;
    let file = ffi::StepWriter_write(&writer).map_err(KernelError::from)?;
    if file.is_empty() {
        return Err(StepWriteError::Reading);
    }
    Ok(file)
}

/// ISO 10303-21 directives for non-ASCII characters and literal backslashes.
/// A doubled backslash before X2 still starts a directive in the STEP reader.
fn part21(text: &str) -> String {
    text.chars()
        .map(|c| match u32::from(c) {
            0..=0x7F if c != '\\' => c.to_string(),
            code @ ..=0xFFFF => format!("\\X2\\{code:04X}\\X0\\"),
            code => format!("\\X4\\{code:08X}\\X0\\"),
        })
        .collect()
}

fn add(writer: Pin<&mut ffi::StepWriter>, product: &Product) -> Result<usize, StepWriteError> {
    match &product.content {
        Content::Part(shape, material) => Ok(ffi::StepWriter_part(
            writer,
            &part21(&product.name),
            &shape.0,
            material
                .as_ref()
                .map_or(&[][..], |material| &material.color),
        )),
        Content::Bodies { placed, bodies } => {
            let placed = placed.unwrap_or(IDENTITY);
            let components = bodies.iter().map(|body| (&placed, body));
            assembly(writer, &product.name, components)
        }
        Content::Assembly(components) => {
            let components = components
                .iter()
                .map(|(location, placed)| (location, placed));
            assembly(writer, &product.name, components)
        }
    }
}

fn assembly<'a>(
    mut writer: Pin<&mut ffi::StepWriter>,
    name: &str,
    components: impl Iterator<Item = (&'a Location, &'a Product)>,
) -> Result<usize, StepWriteError> {
    let assembly = ffi::StepWriter_assembly(writer.as_mut(), &part21(name));
    for (location, placed) in components {
        let placed = add(writer.as_mut(), placed)?;
        ffi::StepWriter_place(writer.as_mut(), assembly, placed, location.as_flattened())
            .map_err(KernelError::from)?;
    }
    Ok(assembly)
}
