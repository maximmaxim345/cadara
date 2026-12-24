//! STEP, STL, 3MF and OBJ files of solids, DXF files of a flat face or a sketch, and the Export dialog of the Part and Assembly workspaces.

mod dialog;
pub mod files;
mod job;
mod objects;
mod outline;
mod picture;
mod print;
pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod slicer;

pub use dialog::{DialogMessage, ExportDialog, Exportable, Listed, Output};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use job::finish_files;
pub use job::{running, Job, Making, Progress};
#[cfg(target_arch = "wasm32")]
pub use job::{Away, AWAY};
pub use outline::{Outline, OutlineCache, OutlineError, Picked};
pub use print::{laying, PrintMessage, Solids};

use model_io::mesh_export::{self, Refinement, ShadedTriangles, Triangles, TrianglesError};
use occara::shape::Shape;
use occara::step::{Content, Location, Product};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Format {
    #[default]
    Step,
    Stl,
    ThreeMf,
    Obj,
    /// The outline of a flat face or a sketch, no solid.
    Dxf,
}

impl Format {
    /// The format named by its file extension.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        [Self::Step, Self::Stl, Self::ThreeMf, Self::Obj, Self::Dxf]
            .into_iter()
            .find(|f| f.extension() == extension)
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
            Self::Obj => "obj",
            Self::Dxf => "dxf",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Step => "STEP",
            Self::Stl => "STL",
            Self::ThreeMf => "3MF",
            Self::Obj => "OBJ",
            Self::Dxf => "DXF",
        }
    }
}

/// The files an export of several parts writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Files {
    /// Every part in one file.
    #[default]
    One,
    PerPart,
}

/// What an Export dialog writes besides which solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Choices {
    pub format: Format,
    pub refinement: Refinement,
    pub files: Files,
}

/// Why an export produced no file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("There is no solid to export.")]
    Empty,
    #[error("A DXF file holds a flat face or a sketch.")]
    NoOutline,
    #[error(transparent)]
    Outline(#[from] OutlineError),
    #[error(transparent)]
    Step(#[from] occara::step::StepWriteError),
    #[error(transparent)]
    Mesh(#[from] TrianglesError),
    #[error("The model is still building. Export again once it shows.")]
    Building,
    #[error("The model failed to build.")]
    Failed,
    #[error("Writing the file failed: {0}")]
    Write(#[from] std::io::Error),
    #[error("{part}: {source}")]
    Part { part: String, source: Box<Self> },
    #[error("Only {written} of {files} files were written, {file} could not be: {source}")]
    Partly {
        written: usize,
        files: usize,
        file: String,
        source: std::io::Error,
    },
    /// Another export makes these files.
    #[error("{}", .0.busy())]
    Busy(Making),
    #[error("The export was stopped.")]
    Stopped,
    #[error("Something went wrong inside CADara.")]
    Crashed,
    /// What an export another instance of the program ran said.
    #[error("{0}")]
    Remote(String),
    #[error("A solid could not be handed to the export: {0}")]
    Shapes(#[from] occara::shape::OperationError),
    #[error("The zip file could not be made: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[cfg(not(target_arch = "wasm32"))]
    #[error(
        "{file} could not be written: {source}. Close it in your slicer if it is open there, or \
         use Export to save it elsewhere."
    )]
    Print {
        file: String,
        source: std::io::Error,
    },
    #[cfg(not(target_arch = "wasm32"))]
    #[error(transparent)]
    Slicer(#[from] slicer::SlicerError),
    #[cfg(target_arch = "wasm32")]
    #[error(transparent)]
    Download(#[from] crate::ui::download::DownloadError),
}

/// The `bodies` of a part as one product: the only one, else a product named `name` holding them.
#[must_use]
pub fn bundle(name: String, mut bodies: Vec<Product>) -> Option<Product> {
    match bodies.len() {
        0 => None,
        1 => bodies.pop(),
        _ => Some(Product {
            name,
            content: Content::Bodies {
                placed: None,
                bodies,
            },
        }),
    }
}

/// `bodies` of the part `data`, each named as its Parts panel names it.
pub fn named_bodies<'a>(
    view: &project::ProjectView,
    data: project::DataId,
    built: &modeling_module::persistent_data::BuiltModel,
    bodies: impl IntoIterator<Item = &'a modeling_module::body::Body>,
) -> Vec<Product> {
    let part = view.open_data_by_id::<modeling_module::ModelingModule>(data);
    bodies
        .into_iter()
        .map(|body| Product {
            name: part
                .as_ref()
                .and_then(|p| p.persistent.body_name_in(built, &body.id))
                .map_or_else(|| body.default_name(), str::to_owned),
            content: Content::Part(body.shape.clone()),
        })
        .collect()
}

/// An instance of an assembly with its solids, where the assembly places it.
pub struct PlacedInstance {
    pub listed: Listed<uuid::Uuid>,
    pub location: Location,
    /// Named after the instance.
    pub product: Product,
}

/// The instances of the assembly `data` that hold a solid, as the view places them.
///
/// # Errors
/// Returns [`ExportError`] while the assembly builds or when its build failed.
pub fn assembly_instances(
    cache: &std::sync::Arc<model_cache::ModelCache>,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Result<Vec<PlacedInstance>, ExportError> {
    built_instances(cache.shown_soon(view, data), view, data)
}

/// Like [`assembly_instances`], of what the cache has of the assembly.
///
/// # Errors
/// Returns [`ExportError`] while the assembly builds or when its build failed.
pub fn built_instances(
    built: Option<model_cache::Soon<model_cache::Shown>>,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Result<Vec<PlacedInstance>, ExportError> {
    let Some(built) = landed(built)?.output::<assembly_module::build::BuiltAssembly>() else {
        return Err(ExportError::Empty);
    };
    let assembly = view
        .open_data_by_id::<assembly_module::AssemblyModule>(data)
        .ok_or(ExportError::Empty)?;
    let mut instances = assembly.persistent.instances().to_vec();
    if let Some(draft) = &assembly.session_data.draft {
        draft.splice_into(&mut instances, &mut Vec::new());
    }
    Ok(built
        .model
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let (location, product) = placed(view, &instances, occurrence)?;
            Some(PlacedInstance {
                listed: Listed {
                    id: occurrence.id,
                    name: product.name.clone(),
                    hidden: assembly.session_data.hidden.contains(&occurrence.id),
                },
                location,
                product,
            })
        })
        .collect())
}

/// The assembly `data` named after its document, holding its shown instances as the view
/// places them.
///
/// # Errors
/// Returns [`ExportError`] while the assembly builds, when its build failed or when its
/// shown instances hold no solid.
pub fn assembly_product(
    cache: &std::sync::Arc<model_cache::ModelCache>,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Result<Product, ExportError> {
    let shown = assembly_instances(cache, view, data)?
        .into_iter()
        .filter(|instance| !instance.listed.hidden)
        .map(|instance| (instance.location, instance.product))
        .collect();
    let name = view
        .owner_of(data)
        .and_then(|document| view.open_document(document))
        .map_or_else(|| "Untitled".into(), |d| d.name().into_owned());
    assembled(name, shown)
}

/// The assembly `name` of the placed products `parts`.
///
/// # Errors
/// Returns [`ExportError::Empty`] without parts.
pub fn assembled(name: String, parts: Vec<(Location, Product)>) -> Result<Product, ExportError> {
    if parts.is_empty() {
        return Err(ExportError::Empty);
    }
    Ok(Product {
        name,
        content: Content::Assembly(parts),
    })
}

/// The product `occurrence` places, named as `instances` name it, `None` without a solid.
fn placed(
    view: &project::ProjectView,
    instances: &[assembly_module::assembly::Instance],
    occurrence: &modeling_module::occurrence::Occurrence,
) -> Option<(Location, Product)> {
    let source = instances.iter().find(|i| i.id == occurrence.id)?.source;
    let name = crate::documents::instance_name(view, instances, occurrence.id);
    let product = source_product(view, name, source, &occurrence.source)?;
    let m = occurrence.placement.to_homogeneous();
    Some((
        std::array::from_fn(|r| std::array::from_fn(|c| m[(r, c)])),
        product,
    ))
}

/// The source `data` as `built` builds it, named `name`: an assembly of its instances or
/// bodies, or its only body.
fn source_product(
    view: &project::ProjectView,
    name: String,
    data: project::DataId,
    built: &modeling_module::persistent_data::BuiltModel,
) -> Option<Product> {
    if let Some(assembly) = view.open_data_by_id::<assembly_module::AssemblyModule>(data) {
        let instances = assembly.persistent.instances();
        let placed: Vec<_> = built
            .occurrences
            .iter()
            .filter_map(|occurrence| placed(view, instances, occurrence))
            .collect();
        return (!placed.is_empty()).then_some(Product {
            name,
            content: Content::Assembly(placed),
        });
    }
    let mut bodies = named_bodies(view, data, built, &built.bodies);
    if bodies.len() == 1 {
        return bodies.pop().map(|body| Product { name, ..body });
    }
    bundle(name, bodies)
}

/// Writes `product` to `path` as `choices` say, returning the file's name. A file already there
/// stays as it was unless the export makes the whole new one.
///
/// # Errors
/// Returns [`ExportError`] when the file can't be written or `progress` was stopped.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(
    product: &Product,
    choices: Choices,
    path: &std::path::Path,
    progress: &Progress,
) -> Result<String, ExportError> {
    write_file(path, &bytes(product, choices, progress)?, progress)
}

/// Writes the printed `product` to `path` as `choices` say, else into a temporary folder when the
/// one of `path` takes no files. Returns where it lies.
#[cfg(not(target_arch = "wasm32"))]
fn write_print(
    product: &Product,
    choices: Choices,
    path: &std::path::Path,
    progress: &Progress,
) -> Result<std::path::PathBuf, ExportError> {
    let bytes = bytes(product, choices, progress)?;
    let folder = path.parent().unwrap_or(path);
    let takes_files = std::fs::create_dir_all(folder)
        .and_then(|()| job::Staged::new(progress).create(folder))
        .is_ok();
    let name = path.file_name().unwrap_or_default();
    let place = if takes_files {
        Ok(path.to_owned())
    } else {
        temporary_folder().map(|folder| folder.join(name))
    };
    let written = place.map_err(ExportError::from).and_then(|place| {
        files::replace(&place, &bytes, progress)?;
        Ok(place)
    });
    written.map_err(|e| match e {
        ExportError::Write(source) => ExportError::Print {
            file: name.to_string_lossy().into_owned(),
            source,
        },
        e => e,
    })
}

/// A folder of the user alone among the system's temporary ones, the same until the app ends.
#[cfg(not(target_arch = "wasm32"))]
fn temporary_folder() -> std::io::Result<std::path::PathBuf> {
    static FOLDER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        std::env::temp_dir().join(format!("cadara-prints-{}", uuid::Uuid::new_v4()))
    });
    let mut new = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        new.mode(0o700);
    }
    if !folder.is_dir() {
        new.create(folder)?;
    }
    Ok(folder.clone())
}

/// Writes `bytes` to `path`, returning the file's name.
#[cfg(not(target_arch = "wasm32"))]
fn write_file(
    path: &std::path::Path,
    bytes: &[u8],
    progress: &Progress,
) -> Result<String, ExportError> {
    files::replace(path, bytes, progress)?;
    Ok(path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
}

/// The file of `product` in the format `choices` names, unless `progress` is stopped.
fn bytes(product: &Product, choices: Choices, progress: &Progress) -> Result<Vec<u8>, ExportError> {
    progress.go_on()?;
    let triangles = |shape: &Shape, location: &Location| {
        Triangles::of(shape, choices.refinement).map(|mesh| mesh.placed(location))
    };
    let shaded = |shape: &Shape, location: &Location| {
        ShadedTriangles::of(shape, choices.refinement).map(|mesh| mesh.placed(location))
    };
    Ok(match choices.format {
        Format::Step => {
            let file = occara::step::write(product)?;
            progress.made_one();
            file
        }
        Format::Stl => {
            let parts = named_meshes(product, triangles, progress)?;
            mesh_export::stl(&parts.into_iter().map(|(_, t)| t).collect::<Vec<_>>())
        }
        Format::ThreeMf => {
            mesh_export::three_mf(&objects::of(product, choices.refinement, progress)?)
        }
        Format::Obj => mesh_export::obj(&named_meshes(product, shaded, progress)?),
        Format::Dxf => return Err(ExportError::NoOutline),
    })
}

/// Every solid of `product` by name, as `mesh` meshes it at its place.
fn named_meshes<T>(
    product: &Product,
    mesh: impl Fn(&Shape, &Location) -> Result<T, TrianglesError>,
    progress: &Progress,
) -> Result<Vec<(String, T)>, ExportError> {
    product
        .parts()
        .into_iter()
        .map(|(location, name, shape)| {
            progress.go_on()?;
            let mesh = mesh(shape, &location)?;
            progress.made_one();
            Ok((name.to_owned(), mesh))
        })
        .collect()
}

/// Asks where to save the file `stem`, `None` when the user closes the picker.
#[cfg(not(target_arch = "wasm32"))]
fn ask_file(stem: &str, format: Format) -> Option<std::path::PathBuf> {
    let extensions: &[&str] = if format == Format::Step {
        &["step", "stp"]
    } else {
        &[format.extension()]
    };
    rfd::FileDialog::new()
        .add_filter(format.label(), extensions)
        .set_file_name(format!("{stem}.{}", format.extension()))
        .save_file()
}

/// The model an export reads once a build away from the page made it, so exporting never waits for a build.
///
/// # Errors
/// Returns [`ExportError`] while the model is not built yet or failed to build.
pub fn landed<T>(soon: Option<model_cache::Soon<T>>) -> Result<T, ExportError> {
    match soon {
        Some(model_cache::Soon::Built(Ok(built))) => Ok(built),
        Some(model_cache::Soon::Building) => Err(ExportError::Building),
        Some(model_cache::Soon::Failed) => Err(ExportError::Failed),
        Some(model_cache::Soon::Built(Err(_))) | None => Err(ExportError::Empty),
    }
}
