//! The Export dialog: STEP, STL and 3MF of the document or one part.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::part::dialogs::caption;

use modeling_module::body::PartId;
use modeling_module::topo::name::NameTag;
use modeling_module::ModelingModule;
use modeling_workspace::mesh_export::{Refinement, Triangles};
use modeling_workspace::viewport::state::ModelingViewportState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Step,
    Stl,
    ThreeMf,
}

impl Format {
    /// The format named by its file extension.
    #[cfg(not(target_arch = "wasm32"))]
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

/// Choices of the open Export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog {
    pub format: Format,
    pub refinement: Refinement,
    /// The part the dialog offers besides the whole document.
    pub part: Option<PartId>,
    /// Only `part` is exported.
    pub part_only: bool,
}

impl ExportDialog {
    fn exported_part(&self) -> Option<&PartId> {
        self.part.as_ref().filter(|_| self.part_only)
    }
}

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog for the whole document, or for one part from its row menu.
    Open(Option<PartId>),
    SetFormat(Format),
    SetRefinement(Refinement),
    SetPartOnly(bool),
    Save,
    /// Writes to `path` without asking, with the open dialog's other choices.
    #[cfg(not(target_arch = "wasm32"))]
    SaveTo(Format, std::path::PathBuf),
    Close,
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

impl PartWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open(part) => {
                self.menu = None;
                self.export = Some(ExportDialog {
                    format: if Format::Step.available() {
                        Format::Step
                    } else {
                        Format::Stl
                    },
                    refinement: Refinement::default(),
                    part_only: part.is_some(),
                    part: part.or_else(|| {
                        cx.viewport
                            .state
                            .plugin_state::<ModelingViewportState>()
                            .and_then(|s| s.selected_part)
                            .map(PartId::Insert)
                            .or_else(|| self.body_selected.clone().map(PartId::Body))
                    }),
                });
            }
            ExportMessage::SetFormat(format) => {
                if let Some(dialog) = &mut self.export {
                    dialog.format = format;
                }
            }
            ExportMessage::SetRefinement(refinement) => {
                if let Some(dialog) = &mut self.export {
                    dialog.refinement = refinement;
                }
            }
            ExportMessage::SetPartOnly(part_only) => {
                if let Some(dialog) = &mut self.export {
                    dialog.part_only = part_only;
                }
            }
            ExportMessage::Save => {
                if let Some(dialog) = self.export.take() {
                    Self::save_export(cx, &dialog);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ExportMessage::SaveTo(format, path) => {
                let dialog = ExportDialog {
                    format,
                    ..self.export.take().unwrap_or_else(|| ExportDialog {
                        format,
                        refinement: Refinement::default(),
                        part: None,
                        part_only: false,
                    })
                };
                if let Err(e) = Self::export_to(&cx.read(), &dialog, &path) {
                    cx.request(workspace::Request::FileError(format!("Export failed. {e}")));
                }
            }
            ExportMessage::Close => self.export = None,
        }
    }

    /// Asks where to save, then writes the export there (or downloads it in the browser).
    fn save_export(cx: &mut Cx<'_>, dialog: &ExportDialog) {
        let name = dialog.exported_part().map_or_else(
            || Self::document_name(&cx.read()),
            |part| Self::part_title(&cx.read(), part),
        );
        let file_name = format!("{name}.{}", dialog.format.extension());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let extensions: &[&str] = if dialog.format == Format::Step {
                &["step", "stp"]
            } else {
                &[dialog.format.extension()]
            };
            let Some(path) = rfd::FileDialog::new()
                .add_filter(dialog.format.label(), extensions)
                .set_file_name(&file_name)
                .save_file()
            else {
                return;
            };
            if let Err(e) = Self::export_to(&cx.read(), dialog, &path) {
                cx.request(workspace::Request::FileError(format!("Export failed. {e}")));
            }
        }
        #[cfg(target_arch = "wasm32")]
        match Self::export_bytes(&cx.read(), dialog) {
            Ok(bytes) => crate::ui::download::offer(&file_name, &bytes),
            Err(e) => cx.request(workspace::Request::FileError(format!("Export failed. {e}"))),
        }
    }

    /// Writes the export of `dialog`'s choices to `path`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn export_to(
        cx: &ViewCx<'_>,
        dialog: &ExportDialog,
        path: &std::path::Path,
    ) -> Result<(), ExportError> {
        if dialog.format == Format::Step {
            let shape =
                Self::export_solids(cx, dialog.exported_part()).ok_or(ExportError::Empty)?;
            shape.write_step(path)?;
            return Ok(());
        }
        std::fs::write(path, Self::export_bytes(cx, dialog)?)?;
        Ok(())
    }

    /// The STL or 3MF file of `dialog`'s choices.
    fn export_bytes(cx: &ViewCx<'_>, dialog: &ExportDialog) -> Result<Vec<u8>, ExportError> {
        let write: fn(&[Triangles]) -> Vec<u8> = match dialog.format {
            Format::Stl => modeling_workspace::mesh_export::stl,
            Format::ThreeMf => modeling_workspace::mesh_export::three_mf,
            Format::Step => return Err(ExportError::StepInBrowser),
        };
        let shape = Self::export_solids(cx, dialog.exported_part()).ok_or(ExportError::Empty)?;
        let parts: Vec<Triangles> = shape
            .solids()
            .iter()
            .map(|solid| Triangles::of(solid, dialog.refinement))
            .collect();
        Ok(write(&parts))
    }

    /// The solids of the visible parts or of one part, `None` when there are none.
    fn export_solids(cx: &ViewCx<'_>, part: Option<&PartId>) -> Option<occara::shape::Shape> {
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data)?;
        let inserts = modeling_workspace::inserts::ViewInputs::of_view(cx.view, cx.document);
        let none_hidden = std::collections::BTreeSet::new();
        let hidden = if part.is_some() {
            &none_hidden
        } else {
            &data.session_data.hidden_parts
        };
        let built = data.persistent.build_hiding(
            modeling_module::session_data::Rollback::End,
            &inserts,
            hidden,
        );
        let shape = match part {
            None => built.shape,
            Some(PartId::Body(id)) => built.bodies.into_iter().find(|b| b.id == *id)?.shape,
            Some(PartId::Insert(step)) => {
                let mut compound = occara::shape::Compound::builder();
                for solid in built.shape.solids() {
                    let inserted = solid.faces().next().is_some_and(|face| {
                        built
                            .names
                            .name_of(&occara::shape::Shape::from_face(&face))
                            .is_some_and(|n| n.tag == NameTag::Inserted && n.step == *step)
                    });
                    if inserted {
                        compound.add(&solid);
                    }
                }
                compound.build()
            }
        };
        (!shape.solids().is_empty()).then_some(shape)
    }

    /// The Export dialog, centered over the document.
    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, row, text};
        let dialog = self.export.as_ref()?;
        let send = |message| Message::Export(message);
        let format = |f: Format| {
            icara::segment_button(
                f.label(),
                dialog.format == f,
                f.available().then_some(send(ExportMessage::SetFormat(f))),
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
        if dialog.format != Format::Step {
            let refinement = |label, r: Refinement| {
                icara::segment_button(
                    label,
                    dialog.refinement == r,
                    Some(send(ExportMessage::SetRefinement(r))),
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
        if let Some(part) = &dialog.part {
            body = body.push(caption(
                "Export",
                row![
                    icara::segment_button(
                        "Visible parts",
                        !dialog.part_only,
                        Some(send(ExportMessage::SetPartOnly(false)))
                    ),
                    icara::segment_button(
                        Self::part_title(cx, part),
                        dialog.part_only,
                        Some(send(ExportMessage::SetPartOnly(true)))
                    ),
                ],
            ));
        }
        body = body.push(icara::dialog_footer(
            ("Cancel", Some(send(ExportMessage::Close))),
            ("Export", Some(send(ExportMessage::Save))),
        ));
        Some(iced::widget::opaque(
            iced::widget::container(
                icara::panel("Export", body)
                    .style(icara::theme::panel_translucent_style)
                    .width(360),
            )
            .center(iced::Length::Fill),
        ))
    }
}
