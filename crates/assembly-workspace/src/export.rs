//! The Export dialog of an assembly: its shown instances in place.

use crate::boundary::Message;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use modeling_module::occurrence::Occurrence;
use workspace_kit::export::Choices;

#[derive(Debug, Clone)]
pub enum ExportMessage {
    Open,
    Choose(Choices),
    Save,
    /// Writes to `path` without asking, with the open dialog's other choices.
    #[cfg(debug_driver)]
    SaveTo(workspace_kit::export::Format, std::path::PathBuf),
    Close,
}

/// The most lines about failing parts the dialog shows, so it stays on a phone's screen.
const SHOWN_GAPS: usize = 3;

impl AssemblyWorkspace {
    pub(crate) fn update_export(&mut self, cx: &mut Cx<'_>, message: ExportMessage) {
        let done = match message {
            ExportMessage::Open => {
                self.menu = None;
                self.picker = None;
                self.export = Some(Choices::default());
                cx.request(workspace::Request::ShowView);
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
                workspace_kit::export::assembly_product(&self.cache, cx.view, self.data).and_then(
                    |product| {
                        workspace_kit::export::save(&name, cx.export_stamp, choices, &product)
                    },
                )
            }),
            #[cfg(debug_driver)]
            ExportMessage::SaveTo(format, path) => {
                let choices = Choices {
                    format,
                    ..self.export.take().unwrap_or_default()
                };
                workspace_kit::export::assembly_product(&self.cache, cx.view, self.data)
                    .and_then(|product| workspace_kit::export::write(&product, choices, &path))
                    .map(Some)
            }
            ExportMessage::Close => {
                self.export = None;
                Ok(None)
            }
        };
        if let Some(request) = workspace_kit::export::outcome(done) {
            cx.request(request);
        }
    }

    /// Whether no placed part has a body to export, hidden ones counted.
    pub(crate) fn nothing_to_export(&self, cx: &ViewCx<'_>) -> bool {
        Self::assembly(cx).instances().is_empty()
            || self
                .built(cx)
                .is_some_and(|built| !built.model.occurrences.iter().any(|o| has_body(&o.source)))
    }

    /// Why the assembly has nothing to export.
    pub(crate) fn export_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let instances = Self::assembly(cx).instances();
        if instances.is_empty() {
            return Some("Insert a part first");
        }
        let hidden = &Self::session(cx).hidden;
        let built = self.built(cx);
        let copies = built.iter().flat_map(|b| b.copies.iter().map(|c| c.id));
        if instances
            .iter()
            .map(|instance| instance.id)
            .chain(copies)
            .all(|part| hidden.contains(&part))
        {
            return Some("Show a part first");
        }
        let modeled = built.as_ref().is_none_or(|built| {
            built
                .model
                .occurrences
                .iter()
                .any(|o| !hidden.contains(&o.id) && has_body(&o.source))
        });
        let fails = || {
            self.built(cx).is_some_and(|built| {
                let mut failures = built.failures.iter();
                failures.any(|f| f.missing && !hidden.contains(&f.instance))
            })
        };
        if !modeled {
            return Some(if fails() {
                "The placed parts don't build, open one to fix it"
            } else {
                "Model a placed part first"
            });
        }
        let shown = built.is_none_or(|built| {
            (built.model.occurrences.iter()).any(|o| hidden.contains(&o.id) || shows_body(o))
        });
        (!shown).then_some("Show a part first")
    }

    /// What the exported file will lack of the shown parts because they fail, one line each.
    pub(crate) fn export_gaps(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let hidden = &Self::session(cx).hidden;
        let mut lines: Vec<String> = Vec::new();
        for instance in Self::assembly(cx).instances() {
            if hidden.contains(&instance.id) {
                continue;
            }
            let failing = self.failure_gaps(cx, instance);
            for line in failing {
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
        let more = lines.len().saturating_sub(SHOWN_GAPS);
        lines.truncate(SHOWN_GAPS);
        lines.extend((more > 0).then(|| format!("And {more} more, see their rows in Parts.")));
        lines
    }

    pub(crate) fn export_dialog(&self, cx: &ViewCx<'_>) -> Option<workspace::Dialog<'_, Message>> {
        let choices = self.export?;
        let gaps = self.export_gaps(cx).into_iter();
        let gaps: Vec<_> = gaps.map(icara::StatusLine::warning).collect();
        Some(workspace_kit::export::dialog(
            choices,
            |choices| Message::Export(ExportMessage::Choose(choices)),
            (!gaps.is_empty()).then(|| icara::status_block(gaps)),
            Message::Export(ExportMessage::Save),
            Message::Export(ExportMessage::Close),
        ))
    }
}

/// Whether `placed` shows a body, itself or in a part it places.
pub fn shows_body(placed: &Occurrence) -> bool {
    let source = placed.shown_source();
    placed.shown && (!source.bodies.is_empty() || source.occurrences.iter().any(shows_body))
}

fn has_body(built: &modeling_module::persistent_data::BuiltModel) -> bool {
    !built.bodies.is_empty() || built.occurrences.iter().any(|o| has_body(&o.source))
}
