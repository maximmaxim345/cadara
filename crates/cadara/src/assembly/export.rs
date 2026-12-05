//! The Export dialog of an assembly: its shown instances in place.

use crate::assembly::boundary::Message;
use crate::assembly::{AssemblyWorkspace, Cx, ViewCx};
use crate::export::Choices;

#[derive(Debug, Clone)]
pub enum ExportMessage {
    Open,
    Choose(Choices),
    Save,
    /// Writes to `path` without asking, with the open dialog's other choices.
    #[cfg(not(target_arch = "wasm32"))]
    SaveTo(crate::export::Format, std::path::PathBuf),
    Close,
}

impl AssemblyWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        let done = match message {
            ExportMessage::Open => {
                self.menu = None;
                self.picker = None;
                self.export = Some(Choices::default());
                Ok(None)
            }
            ExportMessage::Choose(choices) => {
                if let Some(open) = &mut self.export {
                    *open = choices;
                }
                Ok(None)
            }
            ExportMessage::Save => self.export.take().map_or(Ok(None), |choices| {
                let name = cx
                    .view
                    .open_document(cx.document)
                    .map_or_else(|| "Untitled".into(), |d| d.name().into_owned());
                crate::export::save(&name, choices, || {
                    crate::export::assembly_product(&self.cache, cx.view, self.data)
                })
            }),
            #[cfg(not(target_arch = "wasm32"))]
            ExportMessage::SaveTo(format, path) => {
                let choices = Choices {
                    format,
                    ..self.export.take().unwrap_or_default()
                };
                crate::export::assembly_product(&self.cache, cx.view, self.data)
                    .ok_or(crate::export::ExportError::Empty)
                    .and_then(|product| crate::export::write(&product, choices, &path))
                    .map(Some)
            }
            ExportMessage::Close => {
                self.export = None;
                Ok(None)
            }
        };
        if let Some(request) = crate::export::outcome(done) {
            cx.request(request);
        }
    }

    /// Why the assembly has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let instances = Self::assembly(cx).instances();
        if instances.is_empty() {
            return Some("Insert a part first");
        }
        let hidden = &Self::session(cx).hidden;
        if instances
            .iter()
            .all(|instance| hidden.contains(&instance.id))
        {
            return Some("Show a part first");
        }
        let modeled = self.built(cx).is_none_or(|built| {
            built
                .model
                .occurrences
                .iter()
                .any(|o| !hidden.contains(&o.id) && has_body(&o.source))
        });
        (!modeled).then_some("Model a placed part first")
    }

    /// The Export dialog, centered over the assembly.
    pub(crate) fn export_dialog(&self) -> Option<iced::Element<'_, Message>> {
        Some(crate::export::dialog(
            self.export?,
            |choices| Message::Export(ExportMessage::Choose(choices)),
            None,
            Message::Export(ExportMessage::Save),
            Message::Export(ExportMessage::Close),
        ))
    }
}

fn has_body(built: &modeling_module::persistent_data::BuiltModel) -> bool {
    !built.bodies.is_empty() || built.occurrences.iter().any(|o| has_body(&o.source))
}
