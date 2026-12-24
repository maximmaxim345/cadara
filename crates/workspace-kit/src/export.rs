//! STEP, STL and 3MF files of solids, and the Export dialog of the Part and Assembly workspaces.

use materials::{Look, Source};
use model_io::mesh_export::{Base, Object, Refinement, Triangles};
use modeling_module::body::FileColor;
use occara::step::{Content, Location, Material, Product, IDENTITY};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Step,
    Stl,
    ThreeMf,
}

impl Format {
    /// The format named by its file extension.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        [Self::Step, Self::Stl, Self::ThreeMf]
            .into_iter()
            .find(|f| f.extension() == extension)
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Stl => "stl",
            Self::ThreeMf => "3mf",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Step => "STEP",
            Self::Stl => "STL",
            Self::ThreeMf => "3MF",
        }
    }
}

/// What an Export dialog writes besides which solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Choices {
    pub format: Format,
    pub refinement: Refinement,
}

/// Why an export produced no file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("There is no solid to export.")]
    Empty,
    #[error(transparent)]
    Step(#[from] occara::step::StepWriteError),
    #[error(transparent)]
    Mesh(#[from] model_io::mesh_export::TrianglesError),
    #[error("The model is still building. Export again once it shows.")]
    Building,
    #[error("The model failed to build.")]
    Failed,
    #[error("Writing the file failed: {0}")]
    Write(#[from] std::io::Error),
    #[cfg(target_arch = "wasm32")]
    #[error(transparent)]
    Download(#[from] crate::ui::download::DownloadError),
}

/// The file name to offer for `name`, with a dash for each character Windows, macOS or Linux
/// refuses in one.
#[must_use]
pub fn file_name(name: &str, extension: &str) -> String {
    let refused = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    format!("{}.{extension}", name.replace(refused, "-"))
}

/// `products` as one product: the only one, else an assembly named `name` holding them.
#[must_use]
pub fn bundle(name: String, mut products: Vec<Product>) -> Option<Product> {
    match products.len() {
        0 => None,
        1 => products.pop(),
        _ => Some(Product {
            name,
            content: Content::Assembly(products.into_iter().map(|p| (IDENTITY, p)).collect()),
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
    let Some(built) =
        landed(cache.shown_soon(view, data))?.output::<assembly_module::build::BuiltAssembly>()
    else {
        return Err(ExportError::Empty);
    };
    let assembly = view
        .open_data_by_id::<assembly_module::AssemblyModule>(data)
        .ok_or(ExportError::Empty)?;
    let mut instances = assembly.persistent.instances().to_vec();
    if let Some(draft) = &assembly.session_data.draft {
        draft.splice_into(&mut instances, &mut Vec::new(), &mut Vec::new());
    }
    let name = view
        .owner_of(data)
        .and_then(|document| view.open_document(document))
        .map_or_else(|| "Untitled".into(), |d| d.name().into_owned());
    let placed = placed(
        view,
        &instances,
        &built.model.occurrences,
        |occurrence| {
            built
                .placement(occurrence.id)
                .unwrap_or(occurrence.placement)
        },
        &assembly.session_data.hidden,
        None,
    );
    if placed.is_empty() {
        return Err(ExportError::Empty);
    }
    Ok(Product {
        name,
        content: Content::Assembly(placed),
    })
}

/// The products `occurrences` place, named as `instances` name them, leaving out `hidden`, in the
/// color of `around` where the placement around them has one.
fn placed(
    view: &project::ProjectView,
    instances: &[assembly_module::assembly::Instance],
    occurrences: &[modeling_module::occurrence::Occurrence],
    place: impl Fn(&modeling_module::occurrence::Occurrence) -> nalgebra::Isometry3<f64>,
    hidden: &std::collections::BTreeSet<uuid::Uuid>,
    around: Option<&FileColor>,
) -> Vec<(Location, Product)> {
    occurrences
        .iter()
        .filter(|o| !hidden.contains(&o.id))
        .filter_map(|occurrence| {
            let id = occurrence.copy.map_or(occurrence.id, |copy| copy.instance);
            let source = instances.iter().find(|i| i.id == id)?.source;
            let name = crate::documents::occurrence_name(view, instances, occurrence);
            let product = source_product(
                view,
                name,
                source,
                &occurrence.source,
                around.or(occurrence.file_color.as_ref()),
            )?;
            let m = place(occurrence).to_homogeneous();
            Some((
                std::array::from_fn(|r| std::array::from_fn(|c| m[(r, c)])),
                product,
            ))
        })
        .collect()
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
        let placed = placed(
            view,
            assembly.persistent.instances(),
            &built.occurrences,
            |occurrence| occurrence.placement,
            &std::collections::BTreeSet::new(),
            around,
        );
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

/// Writes `product` to `path` as `choices` say, returning the file's name.
///
/// # Errors
/// Returns [`ExportError`] when the file can't be written.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(
    product: &Product,
    choices: Choices,
    path: &std::path::Path,
) -> Result<String, ExportError> {
    std::fs::write(path, bytes(product, choices)?)?;
    Ok(path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
}

/// The file of `product` in the format `choices` names.
fn bytes(product: &Product, choices: Choices) -> Result<Vec<u8>, ExportError> {
    let meshes = || {
        product
            .parts()
            .into_iter()
            .map(|(location, name, shape, material)| {
                Ok(Object {
                    name: name.to_owned(),
                    base: material.map(|material| Base {
                        name: material.name.clone(),
                        color: materials::srgb8(material.color),
                    }),
                    triangles: Triangles::of(shape, choices.refinement)?.placed(&location),
                })
            })
            .collect::<Result<Vec<_>, ExportError>>()
    };
    Ok(match choices.format {
        Format::Step => occara::step::write(product)?,
        Format::Stl => {
            let triangles: Vec<_> = meshes()?.into_iter().map(|o| o.triangles).collect();
            model_io::mesh_export::stl(&triangles)
        }
        Format::ThreeMf => model_io::mesh_export::three_mf(&meshes()?),
    })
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

/// Asks where to save the file `name`, with `stamp` after it, and writes `product` there, or
/// downloads it in the browser, naming the file made.
///
/// # Errors
/// Returns [`ExportError`] when `product` can not be written.
pub fn save(
    name: &str,
    stamp: Option<&str>,
    choices: Choices,
    product: &Product,
) -> Result<Option<String>, ExportError> {
    let name = stamp.map_or_else(|| name.to_owned(), |stamp| format!("{name} {stamp}"));
    let file_name = file_name(&name, choices.format.extension());
    #[cfg(not(target_arch = "wasm32"))]
    {
        let extensions: &[&str] = if choices.format == Format::Step {
            &["step", "stp"]
        } else {
            &[choices.format.extension()]
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter(choices.format.label(), extensions)
            .set_file_name(&file_name)
            .save_file()
        else {
            return Ok(None);
        };
        write(product, choices, &with_extension(path, extensions)).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = bytes(product, choices)?;
        crate::ui::download::offer(&file_name, &bytes)?;
        Ok(Some(file_name))
    }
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

/// The notice naming the file an export made, or the error why it made none.
#[must_use]
pub fn outcome(saved: Result<Option<String>, ExportError>) -> Option<workspace::Request> {
    match saved {
        Ok(file) => file.map(|file| {
            let made = if cfg!(target_arch = "wasm32") {
                "Downloading"
            } else {
                "Exported"
            };
            workspace::Request::Notice(format!("{made} {file}"))
        }),
        Err(e) => Some(workspace::Request::FileError(format!("Export failed. {e}"))),
    }
}

/// The modal Export dialog, `extra` below its format and refinement.
pub fn dialog<'a, M: Clone + 'a>(
    choices: Choices,
    choose: impl Fn(Choices) -> M,
    extra: Option<iced::Element<'a, M>>,
    save: M,
    close: M,
) -> workspace::Dialog<'a, M> {
    use icara::caption;
    use iced::widget::{column, row};
    let format = |format: Format| {
        icara::segment_button(
            format.label(),
            choices.format == format,
            Some(choose(Choices { format, ..choices })),
        )
    };
    let mut body = column![caption(
        "Format",
        row![
            format(Format::Step),
            format(Format::Stl),
            format(Format::ThreeMf)
        ]
    )]
    .spacing(10);
    if choices.format != Format::Step {
        let refinement = |label, refinement: Refinement| {
            icara::segment_button(
                label,
                choices.refinement == refinement,
                Some(choose(Choices {
                    refinement,
                    ..choices
                })),
            )
        };
        body = body.push(caption(
            "Refinement",
            row![
                refinement("Low", Refinement::Low),
                refinement("Medium", Refinement::Medium),
                refinement("High", Refinement::High),
            ],
        ));
    }
    if let Some(extra) = extra {
        body = body.push(extra);
    }
    let footer = icara::action_footer(("Cancel", Some(close)), ("Export", Some(save)));
    workspace::Dialog::unmeasured(icara::Dialog::new("Export", body).footer(footer)).modal()
}
