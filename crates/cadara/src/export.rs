//! STEP, STL and 3MF files of solids, and the Export dialog of the Part and Assembly workspaces.

use modeling_workspace::mesh_export::{Refinement, Triangles};
use occara::step::{Content, Location, Product, IDENTITY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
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

    /// Whether this build can write the format, which excludes STEP in the browser.
    const fn available(self) -> bool {
        !matches!(self, Self::Step) || cfg!(not(target_arch = "wasm32"))
    }
}

/// What an Export dialog writes besides which solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choices {
    pub format: Format,
    pub refinement: Refinement,
}

impl Default for Choices {
    /// STEP where this build writes it, else STL.
    fn default() -> Self {
        Self {
            format: if Format::Step.available() {
                Format::Step
            } else {
                Format::Stl
            },
            refinement: Refinement::default(),
        }
    }
}

/// Why an export produced no file.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("There is no solid to export.")]
    Empty,
    #[error(transparent)]
    Step(#[from] occara::step::StepWriteError),
    #[error(transparent)]
    Mesh(#[from] modeling_workspace::mesh_export::TrianglesError),
    #[error("STEP export needs the desktop app.")]
    StepInBrowser,
    #[error("The model is still building. Export again once it shows.")]
    Building,
    #[error("The model failed to build.")]
    Failed,
    #[error("Writing the file failed: {0}")]
    Write(#[from] std::io::Error),
}

/// `products` as one product: the only one, else an assembly named `name` holding them.
pub(crate) fn bundle(name: String, mut products: Vec<Product>) -> Option<Product> {
    match products.len() {
        0 => None,
        1 => products.pop(),
        _ => Some(Product {
            name,
            content: Content::Assembly(products.into_iter().map(|p| (IDENTITY, p)).collect()),
        }),
    }
}

/// `bodies` of the part `data`, each named as its Parts panel names it.
pub(crate) fn named_bodies<'a>(
    view: &project::ProjectView,
    data: project::DataId,
    bodies: impl IntoIterator<Item = &'a modeling_module::body::Body>,
) -> Vec<Product> {
    let part = view.open_data_by_id::<modeling_module::ModelingModule>(data);
    bodies
        .into_iter()
        .map(|body| Product {
            name: part
                .as_ref()
                .and_then(|p| p.persistent.body_name(&body.id))
                .map_or_else(|| body.default_name(), str::to_owned),
            content: Content::Part(body.shape.clone()),
        })
        .collect()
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
    let model_cache::Shown::Assembly(built) = landed(cache.shown_soon(view, data))? else {
        return Err(ExportError::Empty);
    };
    let assembly = view
        .open_data_by_id::<assembly_module::AssemblyModule>(data)
        .ok_or(ExportError::Empty)?;
    let mut instances = assembly.persistent.instances().to_vec();
    if let Some(draft) = &assembly.session_data.draft {
        draft.splice_into(&mut instances, &mut Vec::new());
    }
    let name = view
        .owner_of(data)
        .and_then(|document| view.open_document(document))
        .map_or_else(|| "Untitled".into(), |d| d.name().into_owned());
    let placed = placed(
        view,
        &instances,
        &built.model.occurrences,
        &assembly.session_data.hidden,
    );
    if placed.is_empty() {
        return Err(ExportError::Empty);
    }
    Ok(Product {
        name,
        content: Content::Assembly(placed),
    })
}

/// The products `occurrences` place, named as `instances` name them, leaving out `hidden`.
fn placed(
    view: &project::ProjectView,
    instances: &[assembly_module::assembly::Instance],
    occurrences: &[modeling_module::occurrence::Occurrence],
    hidden: &std::collections::BTreeSet<uuid::Uuid>,
) -> Vec<(Location, Product)> {
    occurrences
        .iter()
        .filter(|o| !hidden.contains(&o.id))
        .filter_map(|occurrence| {
            let source = instances.iter().find(|i| i.id == occurrence.id)?.source;
            let name = crate::assembly::instance_name(view, instances, occurrence.id);
            let product = source_product(view, name, source, &occurrence.source)?;
            let m = occurrence.placement.to_homogeneous();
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
) -> Option<Product> {
    if let Some(assembly) = view.open_data_by_id::<assembly_module::AssemblyModule>(data) {
        let placed = placed(
            view,
            assembly.persistent.instances(),
            &built.occurrences,
            &std::collections::BTreeSet::new(),
        );
        return (!placed.is_empty()).then_some(Product {
            name,
            content: Content::Assembly(placed),
        });
    }
    let mut bodies = named_bodies(view, data, &built.bodies);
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
    if !choices.format.available() {
        return Err(ExportError::StepInBrowser);
    }
    let meshes = || {
        product
            .parts()
            .into_iter()
            .map(|(location, name, shape)| {
                Ok((
                    name.to_owned(),
                    Triangles::of(shape, choices.refinement)?.placed(&location),
                ))
            })
            .collect::<Result<Vec<_>, ExportError>>()
    };
    Ok(match choices.format {
        Format::Step => occara::step::write(product)?,
        Format::Stl => modeling_workspace::mesh_export::stl(
            &meshes()?.into_iter().map(|(_, t)| t).collect::<Vec<_>>(),
        ),
        Format::ThreeMf => modeling_workspace::mesh_export::three_mf(&meshes()?),
    })
}

/// Asks where to save the file `name` and writes `product` there, or downloads it in the browser, naming the file made.
pub(crate) fn save(
    name: &str,
    choices: Choices,
    product: &Product,
) -> Result<Option<String>, ExportError> {
    let file_name = format!("{name}.{}", choices.format.extension());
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
        write(product, choices, &path).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = bytes(product, choices)?;
        crate::ui::download::offer(&file_name, &bytes);
        Ok(Some(file_name))
    }
}

/// The model an export reads once a build away from the page made it, so exporting never waits for a build.
pub(crate) fn landed<T>(soon: Option<model_cache::Soon<T>>) -> Result<T, ExportError> {
    match soon {
        Some(model_cache::Soon::Built(Ok(built))) => Ok(built),
        Some(model_cache::Soon::Building) => Err(ExportError::Building),
        Some(model_cache::Soon::Failed) => Err(ExportError::Failed),
        Some(model_cache::Soon::Built(Err(_))) | None => Err(ExportError::Empty),
    }
}

/// The notice naming the file an export made, or the error why it made none.
pub(crate) fn outcome(saved: Result<Option<String>, ExportError>) -> Option<workspace::Request> {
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

/// The Export dialog centered over the document, `extra` below its format and refinement.
pub(crate) fn dialog<'a, M: Clone + 'a>(
    choices: Choices,
    choose: impl Fn(Choices) -> M,
    extra: Option<iced::Element<'a, M>>,
    save: M,
    close: M,
) -> iced::Element<'a, M> {
    use icara::caption;
    use iced::widget::{column, row, text};
    let format = |format: Format| {
        icara::segment_button(
            format.label(),
            choices.format == format,
            format
                .available()
                .then(|| choose(Choices { format, ..choices })),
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
    if !Format::Step.available() {
        body = body.push(
            text("STEP export needs the desktop app.")
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK),
        );
    }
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
    body = body.push(icara::dialog_footer(
        ("Cancel", Some(close)),
        ("Export", Some(save)),
    ));
    iced::widget::opaque(
        iced::widget::container(
            icara::panel("Export", body)
                .style(icara::theme::panel_translucent_style)
                .width(360),
        )
        .center(iced::Length::Fill),
    )
}
