//! The Export dialog: STEP, STL and 3MF of the document or one part.

use crate::export::Choices;
use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use modeling_module::body::PartId;
use modeling_module::ModelingModule;

/// Choices of the open Export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog {
    pub choices: Choices,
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
    Choose(Choices),
    SetPartOnly(bool),
    Save,
    /// Writes to `path` without asking, with the open dialog's other choices.
    #[cfg(not(target_arch = "wasm32"))]
    SaveTo(crate::export::Format, std::path::PathBuf),
    Close,
}

impl PartWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        match message {
            ExportMessage::Open(part) => {
                self.menu = None;
                self.export = Some(ExportDialog {
                    choices: Choices::default(),
                    part_only: part.is_some(),
                    part: part.or_else(|| self.body_selected.clone().map(PartId::Body)),
                });
            }
            ExportMessage::Choose(choices) => {
                if let Some(dialog) = &mut self.export {
                    dialog.choices = choices;
                }
            }
            ExportMessage::SetPartOnly(part_only) => {
                if let Some(dialog) = &mut self.export {
                    dialog.part_only = part_only;
                }
            }
            ExportMessage::Save => {
                if let Some(dialog) = self.export.take() {
                    self.save_export(cx, &dialog);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ExportMessage::SaveTo(format, path) => {
                let dialog = self.export.take().unwrap_or_else(|| ExportDialog {
                    choices: Choices::default(),
                    part: None,
                    part_only: false,
                });
                let choices = Choices {
                    format,
                    ..dialog.choices
                };
                let written = self
                    .export_solids(&cx.read(), dialog.exported_part())
                    .ok_or(crate::export::ExportError::Empty)
                    .and_then(|shape| crate::export::write(&shape, choices, &path));
                if let Err(e) = written {
                    cx.request(workspace::Request::FileError(format!("Export failed. {e}")));
                }
            }
            ExportMessage::Close => self.export = None,
        }
    }

    /// Asks where to save, then writes the export there (or downloads it in the browser).
    fn save_export(&self, cx: &mut Cx<'_>, dialog: &ExportDialog) {
        let name = dialog.exported_part().map_or_else(
            || Self::document_name(&cx.read()),
            |part| Self::part_title(&cx.read(), part),
        );
        let saved = crate::export::save(&name, dialog.choices, || {
            self.export_solids(&cx.read(), dialog.exported_part())
        });
        if let Err(e) = saved {
            cx.request(workspace::Request::FileError(format!("Export failed. {e}")));
        }
    }

    /// The solids of the visible parts or of one part, `None` when there are none.
    fn export_solids(
        &self,
        cx: &ViewCx<'_>,
        part: Option<&PartId>,
    ) -> Option<occara::shape::Shape> {
        let hidden = &cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)?
            .session_data
            .hidden_parts;
        let built = self.cache.built(cx.view, cx.data).ok()?;
        let shown =
            |body: &&modeling_module::body::Body| !hidden.contains(&PartId::Body(body.id.clone()));
        let shape = match part {
            Some(PartId::Body(id)) => built.bodies.iter().find(|b| b.id == *id)?.shape.clone(),
            None if !built.bodies.iter().all(|b| shown(&b)) => {
                let mut visible = occara::shape::Compound::builder();
                for body in built.bodies.iter().filter(shown) {
                    visible.add(&body.shape);
                }
                visible.build()
            }
            None => built.shape.clone(),
        };
        (!shape.solids().is_empty()).then_some(shape)
    }

    /// The Export dialog, centered over the document.
    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let send = |message| Message::Export(message);
        let part = dialog.part.as_ref().map(|part| {
            icara::caption(
                "Export",
                iced::widget::row![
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
            )
        });
        Some(crate::export::dialog(
            dialog.choices,
            |choices| send(ExportMessage::Choose(choices)),
            part,
            send(ExportMessage::Save),
            send(ExportMessage::Close),
        ))
    }
}
