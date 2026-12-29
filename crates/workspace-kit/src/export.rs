//! STEP, STL, 3MF and OBJ files of solids, DXF files of a flat face, a sketch or a view, and the Export dialog of the Part and Assembly workspaces.

mod dialog;
mod drawing;
pub mod files;
mod job;
mod objects;
mod outline;
mod picture;
mod print;
pub mod printer;
pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod slicer;

pub use dialog::{DialogMessage, Dxf, ExportDialog, Exportable, Listed, Output};
pub use drawing::{Contents, DrawingChoices};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use job::finish_files;
pub use job::{running, Job, Making, Progress};
#[cfg(not(target_arch = "wasm32"))]
pub use job::{unfinished, Unfinished};
#[cfg(target_arch = "wasm32")]
pub use job::{Away, AWAY};
pub use outline::{counted, flat_notes, Outline, OutlineCache, OutlineError, Picked};
pub use print::{laying, PrintMessage, Solids};
pub use view_lines::Direction;

use materials::{Look, Source};
use model_io::mesh_export::{self, Refinement, ShadedTriangles, Triangles, TrianglesError};
use modeling_module::body::FileColor;
use modeling_module::occurrence::location;
use occara::shape::Shape;
use occara::step::{Content, Location, Material, Product};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Format {
    #[default]
    Step,
    Stl,
    ThreeMf,
    Obj,
    /// The outline of a flat face, a sketch or the lines of a view, no solid.
    Dxf,
}

impl Format {
    /// Every format in the order the dialog lists them.
    pub const ALL: [Self; 5] = [Self::Step, Self::ThreeMf, Self::Stl, Self::Obj, Self::Dxf];

    /// What files of the format are for, beside its label in the dialog.
    const fn purpose(self) -> &'static str {
        match self {
            Self::Step => "Other CAD programs, exact shape",
            Self::ThreeMf => "3D printing, keeps every part",
            Self::Stl => "3D printing, older programs",
            Self::Obj => "Rendering and 3D art",
            Self::Dxf => "Laser cutting and 2D drawings",
        }
    }

    /// What a file of the format is for and what it keeps, below the closed list.
    const fn explained(self) -> &'static str {
        match self {
            Self::Step => "For other CAD programs. Keeps the exact shape.",
            Self::ThreeMf => "For 3D printing. Keeps every part and its color.",
            Self::Stl => "For 3D printing with older programs. Keeps no colors.",
            Self::Obj => "For rendering and 3D art. Keeps no colors.",
            Self::Dxf => "For laser cutters and 2D drawings. Holds flat lines, no solid.",
        }
    }

    /// The format named by its file extension.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.extension() == extension)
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
    pub drawing: DrawingChoices,
}

/// Why an export produced no file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("There is no solid to export.")]
    Empty,
    #[error("A DXF file holds a flat face, a sketch or a view.")]
    NoOutline,
    #[error(transparent)]
    Outline(#[from] OutlineError),
    #[error(transparent)]
    Lines(#[from] model_cache::LinesError),
    #[error(transparent)]
    Number(#[from] model_io::dxf::NotFinite),
    #[error("The lines of the view are still being worked out. Export again once they are done.")]
    Drawing,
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
    #[error("Something went wrong inside Hinagata.")]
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

/// The file name to offer for `name`, with a dash for each character Windows, macOS or Linux
/// refuses in one.
#[must_use]
pub fn file_name(name: &str, extension: &str) -> String {
    format!("{}.{extension}", without_refused(name))
}

fn without_refused(name: &str) -> String {
    let refused = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    name.replace(refused, "-")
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

/// The material a file holds for a body that has none and shows the color of its own file, named
/// after that color.
fn file_material(from: &FileColor) -> Material {
    let color = Look::of_file(from.color).base_color;
    Material {
        name: materials::srgb_hex(color),
        color,
    }
}

/// `bodies` of the part `data`, each named as its Parts panel names it, with its material or the
/// color it shows, that of `around` where a placement gives it one.
pub fn named_bodies<'a>(
    view: &project::ProjectView,
    data: project::DataId,
    built: &modeling_module::persistent_data::BuiltModel,
    bodies: impl IntoIterator<Item = &'a modeling_module::body::Body>,
    around: Option<&FileColor>,
) -> Vec<Product> {
    let part = view.open_data_by_id::<modeling_module::ModelingModule>(data);
    let library = view.library();
    let material = |id| {
        let part = part.as_ref()?.persistent;
        let material = library?.get(part.body_material(built, id).material()?)?;
        Some(Material {
            name: material.name.clone(),
            color: material.look.clamped().base_color,
        })
    };
    bodies
        .into_iter()
        .map(|body| Product {
            name: part
                .as_ref()
                .and_then(|p| p.persistent.body_name_in(built, &body.id))
                .map_or_else(|| body.default_name(), str::to_owned),
            content: Content::Part(
                body.shape.clone(),
                material(&body.id)
                    .or_else(|| Some(file_material(around.or(body.file_color.as_ref())?))),
            ),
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

/// The instances of the assembly `data` that hold a solid, where they really stand.
///
/// # Errors
/// Returns [`ExportError`] while the assembly builds or when its build failed.
pub fn assembly_instances(
    cache: &std::sync::Arc<model_cache::ModelCache>,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Result<Vec<PlacedInstance>, ExportError> {
    built_instances(&landed(cache.shown_soon(view, data))?, view, data)
}

/// Like [`assembly_instances`], of the assembly as `built`.
///
/// # Errors
/// Returns [`ExportError::Empty`] when `data` is no assembly.
pub fn built_instances(
    built: &model_cache::Shown,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Result<Vec<PlacedInstance>, ExportError> {
    let Some(built) = built.output::<assembly_module::build::BuiltAssembly>() else {
        return Err(ExportError::Empty);
    };
    let assembly = view
        .open_data_by_id::<assembly_module::AssemblyModule>(data)
        .ok_or(ExportError::Empty)?;
    let mut items = assembly_module::session::Items::of(assembly.persistent);
    if let Some(draft) = &assembly.session_data.draft {
        draft.splice_into(&mut items);
    }
    Ok(built
        .model
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            // Where it really stands, also while an exploded view shows it apart.
            let standing = built.placement(occurrence.id);
            let standing = standing.unwrap_or(occurrence.placement);
            let (location, product) = placed(view, &items.instances, occurrence, standing, None)?;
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

/// The assembly `data` named after its document, holding its shown instances where they really
/// stand, also while an exploded view shows them apart.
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

/// The product `occurrence` places, named as `instances` name it, without what is hidden inside
/// it, in the color of `around` where the placement around it has one. `None` without a solid.
fn placed(
    view: &project::ProjectView,
    instances: &[assembly_module::assembly::Instance],
    occurrence: &modeling_module::occurrence::Occurrence,
    placement: nalgebra::Isometry3<f64>,
    around: Option<&FileColor>,
) -> Option<(Location, Product)> {
    let id = occurrence.copy.map_or(occurrence.id, |copy| copy.instance);
    let source = instances.iter().find(|i| i.id == id)?.source;
    let name = crate::documents::occurrence_name(view, instances, occurrence);
    let around = around.or(occurrence.file_color.as_ref());
    let product = source_product(view, name, source, occurrence.shown_source(), around)?;
    Some((location(&placement), product))
}

/// The source `data` as `built` builds it, named `name`: an assembly of its instances or
/// bodies, or its only body.
fn source_product(
    view: &project::ProjectView,
    name: String,
    data: project::DataId,
    built: &modeling_module::persistent_data::BuiltModel,
    around: Option<&FileColor>,
) -> Option<Product> {
    if let Some(assembly) = view.open_data_by_id::<assembly_module::AssemblyModule>(data) {
        let instances = assembly.persistent.instances();
        let placed: Vec<_> = (built.occurrences.iter())
            .filter(|occurrence| occurrence.shown)
            .filter_map(|occurrence| {
                placed(view, instances, occurrence, occurrence.placement, around)
            })
            .collect();
        return (!placed.is_empty()).then_some(Product {
            name,
            content: Content::Assembly(placed),
        });
    }
    let mut bodies = named_bodies(view, data, built, &built.bodies, around);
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

/// Writes the DXF file `text` to `to`, else asks where to save it as `name` or downloads it in
/// the browser. Returns what to say of it, `None` when the user closed the file picker.
///
/// # Errors
/// Returns [`ExportError`] when the file can't be written.
pub fn save_dxf(
    name: &str,
    text: &str,
    to: Option<&std::path::Path>,
) -> Result<Option<String>, ExportError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let asked = to.is_none().then(|| ask_file(name, Format::Dxf)).flatten();
        let Some(path) = to.or(asked.as_deref()) else {
            return Ok(None);
        };
        write_file(path, text.as_bytes(), &Progress::default())
            .map(|file| Some(job::made_line(&file)))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = to;
        let file = format!("{name}.{}", Format::Dxf.extension());
        crate::ui::download::offer(&file, text.as_bytes())?;
        Ok(Some(job::made_line(&file)))
    }
}

/// The file of `product` in the format `choices` names, unless `progress` is stopped.
fn bytes(product: &Product, choices: Choices, progress: &Progress) -> Result<Vec<u8>, ExportError> {
    progress.go_on()?;
    Ok(match choices.format {
        Format::Step => {
            let file = occara::step::write(product)?;
            progress.made_one();
            file
        }
        Format::Stl => {
            let triangles = each_solid(product, progress, |location, _, shape, _| {
                Ok(Triangles::of(shape, choices.refinement)?.placed(location))
            });
            mesh_export::stl(&triangles?)
        }
        Format::ThreeMf => {
            mesh_export::three_mf(&objects::of(product, choices.refinement, progress)?)
        }
        Format::Obj => {
            let shaded = each_solid(product, progress, |location, name, shape, _| {
                let mesh = ShadedTriangles::of(shape, choices.refinement)?.placed(location);
                Ok((name.to_owned(), mesh))
            });
            mesh_export::obj(&shaded?)
        }
        Format::Dxf => return Err(ExportError::NoOutline),
    })
}

/// What `make` makes of every solid of `product`, given its place, name and material.
fn each_solid<T>(
    product: &Product,
    progress: &Progress,
    make: impl Fn(&Location, &str, &Shape, Option<&Material>) -> Result<T, ExportError>,
) -> Result<Vec<T>, ExportError> {
    product
        .parts()
        .into_iter()
        .map(|(location, name, shape, material)| {
            progress.go_on()?;
            let solid = make(&location, name, shape, material)?;
            progress.made_one();
            Ok(solid)
        })
        .collect()
}

/// `picked` with the first of `extensions` added when it ends in none of them.
///
/// The save dialogs of Linux return a name as typed. One whose longer form exists stays as typed,
/// since the dialog never asked to replace that file.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn with_extension(picked: std::path::PathBuf, extensions: &[&str]) -> std::path::PathBuf {
    let has_one = picked
        .extension()
        .is_some_and(|e| extensions.iter().any(|known| e.eq_ignore_ascii_case(known)));
    let Some(first) = extensions.first().filter(|_| !has_one) else {
        return picked;
    };
    let mut named = picked.clone().into_os_string();
    named.push(format!(".{first}"));
    let named = std::path::PathBuf::from(named);
    if named.exists() {
        picked
    } else {
        named
    }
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
        .map(|path| with_extension(path, extensions))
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
