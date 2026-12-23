//! The Export dialog: STEP, STL and 3MF of the document or one part.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;
use workspace_kit::export::Choices;

use modeling_module::body::PartId;

/// Choices of the open Export dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDialog {
    pub choices: Choices,
    /// The part the dialog offers besides the whole document.
    pub part: Option<PartId>,
    /// Only `part` is exported.
    pub part_only: bool,
}

#[derive(Debug, Clone)]
pub enum ExportMessage {
    /// Opens the dialog for the whole document, or for one part from its row menu.
    Open(Option<PartId>),
    Choose(Choices),
    SetPartOnly(bool),
    Save,
    /// Writes to `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(workspace_kit::export::Format, std::path::PathBuf),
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
                cx.request(workspace::Request::ShowView);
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
            #[cfg(debug_driver)]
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
                let part = Self::offered_part(&cx.read(), &dialog).filter(|_| dialog.part_only);
                let written = self
                    .export_product(&cx.read(), part, format)
                    .and_then(|product| workspace_kit::export::write(&product, choices, &path));
                if let Some(request) = workspace_kit::export::outcome(written.map(Some)) {
                    cx.request(request);
                }
            }
            ExportMessage::Close => self.export = None,
        }
    }

    /// Asks where to save, then writes the export there (or downloads it in the browser).
    fn save_export(&self, cx: &mut Cx<'_>, dialog: &ExportDialog) {
        let part = Self::offered_part(&cx.read(), dialog).filter(|_| dialog.part_only);
        let name = part.map_or_else(
            || Self::document_name(&cx.read()),
            |part| Self::part_title(&cx.read(), part),
        );
        let saved = self
            .export_product(&cx.read(), part, dialog.choices.format)
            .and_then(|product| {
                workspace_kit::export::save(&name, cx.export_stamp, dialog.choices, &product)
            });
        if let Some(request) = workspace_kit::export::outcome(saved) {
            cx.request(request);
        }
    }

    /// The visible parts or one part, named as the Parts panel names them.
    fn export_product(
        &self,
        cx: &ViewCx<'_>,
        part: Option<&PartId>,
        format: workspace_kit::export::Format,
    ) -> Result<occara::step::Product, workspace_kit::export::ExportError> {
        let built = workspace_kit::export::landed(Some(self.cache.built_soon(cx.view, cx.data)))?;
        let hidden = &Self::session(cx).hidden_parts;
        let bodies = built.bodies.iter().filter(|body| match part {
            Some(PartId::Body(id)) => body.id == *id,
            None => built.parts_of(hidden, &body.id).next().is_none(),
        });
        let mut product = workspace_kit::export::bundle(
            Self::document_name(cx),
            workspace_kit::export::named_bodies(cx.view, cx.data, &built, bodies, None),
        )
        .ok_or(workspace_kit::export::ExportError::Empty)?;
        if part.is_none()
            && built.bodies.len() == 1
            && format == workspace_kit::export::Format::Step
        {
            product.name = Self::document_name(cx);
        }
        Ok(product)
    }

    /// The part the dialog offers besides the whole document, while the shown model has it.
    fn offered_part<'d>(cx: &ViewCx<'_>, dialog: &'d ExportDialog) -> Option<&'d PartId> {
        let part = dialog.part.as_ref()?;
        let PartId::Body(id) = part;
        let model = Self::shown_model(cx)?;
        model
            .bodies
            .iter()
            .any(|body| body.id == *id)
            .then_some(part)
    }

    /// Whether the part has no body to export, hidden ones counted.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        self.cache
            .built_ready(cx.view, cx.data)
            .is_some_and(|built| built.bodies.is_empty())
    }

    /// Why the part has no body yet.
    pub(crate) fn body_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let built = self.cache.built_ready(cx.view, cx.data);
        if built.is_some_and(|built| !built.bodies.is_empty()) {
            return None;
        }
        Some(if self.cache.first_building(cx.data) {
            "The model is building"
        } else {
            "Make a body first"
        })
    }

    /// Why the part has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        if let Some(blocker) = self.body_blocker(cx) {
            return Some(blocker);
        }
        let hidden = &Self::session(cx).hidden_parts;
        let built = self.cache.built_ready(cx.view, cx.data)?;
        built
            .bodies
            .iter()
            .all(|body| built.parts_of(hidden, &body.id).next().is_some())
            .then_some("Show a part first")
    }

    pub(crate) fn export_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.export.as_ref()?;
        let send = |message| Message::Export(message);
        let part = Self::offered_part(cx, dialog).map(|part| {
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
        Some(workspace_kit::export::dialog(
            dialog.choices,
            |choices| send(ExportMessage::Choose(choices)),
            part,
            send(ExportMessage::Save),
            send(ExportMessage::Close),
        ))
    }
}
