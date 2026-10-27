//! STEP, STL and 3MF files of solids, and the Export dialog of the Part and Assembly workspaces.

use modeling_workspace::mesh_export::{Refinement, Triangles};
use occara::shape::Shape;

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
    #[cfg(not(target_arch = "wasm32"))]
    Step(#[from] occara::shape::StepExportError),
    #[error("STEP export needs the desktop app.")]
    StepInBrowser,
    #[error("Writing the file failed: {0}")]
    Write(#[from] std::io::Error),
}

/// The shown instances of the assembly `data` as the view places them, `None` when they hold no solid.
#[must_use]
pub fn assembly_shape(
    cache: &model_cache::ModelCache,
    view: &std::sync::Arc<project::ProjectView>,
    data: project::DataId,
) -> Option<Shape> {
    let model_cache::Shown::Assembly(built) = cache.shown(view, data)? else {
        return None;
    };
    let shape = built.model.shape.clone();
    (!shape.solids().is_empty()).then_some(shape)
}

/// Writes the solids of `shape` to `path` as `choices` say, returning the file's name.
///
/// # Errors
/// Returns [`ExportError`] when the file can't be written.
#[cfg(not(target_arch = "wasm32"))]
pub fn write(
    shape: &Shape,
    choices: Choices,
    path: &std::path::Path,
) -> Result<String, ExportError> {
    if choices.format == Format::Step {
        shape.write_step(path)?;
    } else {
        std::fs::write(path, bytes(shape, choices)?)?;
    }
    Ok(path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()))
}

/// The STL or 3MF file of the solids of `shape`.
fn bytes(shape: &Shape, choices: Choices) -> Result<Vec<u8>, ExportError> {
    let write: fn(&[Triangles]) -> Vec<u8> = match choices.format {
        Format::Stl => modeling_workspace::mesh_export::stl,
        Format::ThreeMf => modeling_workspace::mesh_export::three_mf,
        Format::Step => return Err(ExportError::StepInBrowser),
    };
    let parts: Vec<Triangles> = shape
        .solids()
        .iter()
        .map(|solid| Triangles::of(solid, choices.refinement))
        .collect();
    Ok(write(&parts))
}

/// Asks where to save the file `name` and writes `shape` there, or downloads it in the browser, naming the file made.
pub(crate) fn save(
    name: &str,
    choices: Choices,
    shape: impl FnOnce() -> Option<Shape>,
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
        write(&shape().ok_or(ExportError::Empty)?, choices, &path).map(Some)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = bytes(&shape().ok_or(ExportError::Empty)?, choices)?;
        crate::ui::download::offer(&file_name, &bytes);
        Ok(Some(file_name))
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
