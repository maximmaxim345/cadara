//! A read-only view of the Parts panel, kept only while the user asks for quantities.

use crate::{AssemblyWorkspace, Cx, Message, ViewCx};
use iced::widget::{column, row, text};
use iced::{Element, Length};
use model_cache::{PartQuantity, PartsListError};
use project::{FolderPath, ProjectView};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use workspace::Read;

texts::area!(words, "parts");

pub struct PartsList {
    view: Weak<ProjectView>,
    language: texts::Language,
    generation: u64,
    table: Result<Table, PartsListError>,
}

struct Table {
    rows: Vec<Row>,
    total: String,
}

struct Row {
    name: String,
    detail: String,
    quantity: usize,
}

impl AssemblyWorkspace {
    fn can_list_parts(&self, cx: &ViewCx<'_>) -> bool {
        Self::draft(cx).is_none()
            && self.export.is_none()
            && self.picker.is_none()
            && !self.analysis.measuring()
            && !self.slides.playing()
            && self.animation.is_none()
            && Self::session(cx).drag.is_empty()
    }

    pub(crate) fn parts_list_action(
        &self,
        cx: &ViewCx<'_>,
    ) -> (&'static str, Option<Message>, &'static str) {
        (
            words::parts_list(),
            self.can_list_parts(cx).then_some(Message::TogglePartsList),
            words::parts_finish(),
        )
    }

    pub(crate) fn toggle_parts_list(&mut self, cx: &mut Cx<'_>) {
        if self.parts_list.take().is_none() && self.can_list_parts(&cx.read()) {
            cx.shared.parts_collapsed = false;
            self.parts_list = Some(self.count_parts(&cx.read()));
        }
    }

    pub(crate) fn sync_parts_list(&mut self, cx: &ViewCx<'_>) {
        let Some(list) = &self.parts_list else { return };
        if !self.can_list_parts(cx) {
            self.parts_list = None;
        } else if !list.current(cx)
            || (list.table.is_err() && list.generation != self.cache.generation())
        {
            self.parts_list = Some(self.count_parts(cx));
        }
    }

    fn count_parts(&self, cx: &ViewCx<'_>) -> PartsList {
        // A build can land or be retried on the same view, even as the count runs.
        let generation = self.cache.generation();
        let table = self
            .cache
            .parts_list(cx.view, cx.data)
            .and_then(|parts| table(cx, &parts));
        PartsList {
            view: Arc::downgrade(cx.view),
            language: texts::language(),
            generation,
            table,
        }
    }
}

/// Keep source names, not aliases given to individual placements. A folder or the owning
/// assembly distinguishes names in different places. Even equal rounded values stay distinct.
fn table(cx: &ViewCx<'_>, parts: &[PartQuantity]) -> Result<Table, PartsListError> {
    // Show the same dimensions for every variant, including the part's own values.
    let mut settings = HashMap::<_, HashSet<_>>::new();
    for part in parts.iter().filter(|part| !part.overrides.is_empty()) {
        settings
            .entry(part.source)
            .or_default()
            .extend(part.overrides.keys().copied());
    }
    let mut rows = Vec::new();
    let mut total = 0;
    for part in parts {
        total += part.quantity;
        let name = AssemblyWorkspace::source_name(cx, part.source);
        let document = cx
            .view
            .owner_of(part.source)
            .and_then(|id| cx.view.open_document(id))
            .ok_or(PartsListError::Unavailable)?;
        let mut detail = Vec::new();
        if document.primary() != part.source {
            let path = document.path().map_or_else(
                || document.name().into_owned(),
                |path| path.as_str().to_owned(),
            );
            detail.push(words::parts_inline(path));
        } else if let Some(FolderPath::Path(folder)) = document.path().map(project::Path::parent) {
            detail.push(folder.as_str().to_owned());
        }
        if let Some(keys) = settings.get(&part.source) {
            let design = AssemblyWorkspace::placed_part(cx, part.source)
                .ok_or(PartsListError::Unavailable)?;
            let outer = model_cache::outer_parameters(cx.view, part.source);
            let mut formulas = design.formulas(&outer, None);
            let mut table = formulas.table.clone();
            table.apply_overrides(&part.overrides);
            formulas.table = &table;
            let reads = formulas.reads(AssemblyWorkspace::units(cx));
            for parameter in table.iter().filter(|p| keys.contains(&p.id)) {
                // The normal formatter has no suffix for a derived unit such as an area.
                let value = workspace_kit::parameters::read_value(&reads, parameter)
                    .unwrap_or_else(|| parameter.expression.text.clone());
                detail.push(words::parts_setting(&parameter.name, value));
            }
        }
        rows.push(Row {
            name,
            detail: detail.join("\n"),
            quantity: part.quantity,
        });
    }
    // Number every row together, so no generated label can match an unnumbered real name.
    let mut labels = HashSet::new();
    if rows
        .iter()
        .any(|row| !labels.insert((&row.name, &row.detail)))
    {
        for (index, row) in rows.iter_mut().enumerate() {
            row.name = words::parts_item(&row.name, index + 1);
        }
    }
    Ok(Table {
        rows,
        total: words::parts_total(total),
    })
}

impl PartsList {
    fn current(&self, cx: &ViewCx<'_>) -> bool {
        std::ptr::eq(self.view.as_ptr(), Arc::as_ptr(cx.view)) && self.language == texts::language()
    }

    pub(crate) fn panel<'a>(&'a self, cx: &ViewCx<'_>) -> Element<'a, Message> {
        let body = if self.current(cx) {
            match &self.table {
                Ok(table) if table.rows.is_empty() => note(words::parts_empty()),
                Ok(table) => quantities(table),
                Err(PartsListError::Building) => note(words::parts_building()),
                Err(error) => text(error.to_string())
                    .size(icara::theme::TEXT_BODY)
                    .color(icara::theme::WARNING_INK)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .into(),
            }
        } else {
            note(words::parts_building())
        };
        icara::collapsible_panel(
            words::parts_list(),
            cx.shared.parts_collapsed,
            Message::TogglePartsPanel,
            Some((words::parts_back(), Some(Message::TogglePartsList), "")),
            // A separate column resets the placements' scroll offset. Leave the quantities
            // clear of the scrollbar, which otherwise draws over the rightmost text.
            column![icara::scrollable(body).spacing(4.0)],
        )
        .style(icara::theme::panel_translucent_style)
        .width(Length::Fill)
        .into()
    }
}

fn note(label: &str) -> Element<'_, Message> {
    text(label)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DIMMED_INK)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn quantities(parts: &Table) -> Element<'_, Message> {
    use icara::theme::{SEPARATOR, TEXT_ROW};
    let mut table = column![row![
        iced::widget::container(note(words::parts_part())).width(Length::Fill),
        note(words::parts_quantity())
    ]]
    .spacing(6);
    for part in &parts.rows {
        let name = text(part.name.as_str())
            .size(TEXT_ROW)
            .wrapping(text::Wrapping::WordOrGlyph);
        let mut labels = column![name].width(Length::Fill).spacing(2);
        if !part.detail.is_empty() {
            labels = labels.push(note(&part.detail));
        }
        table = table
            .push(icara::hairline(SEPARATOR))
            .push(row![labels, text(part.quantity).size(TEXT_ROW)].spacing(8));
    }
    table
        .push(icara::hairline(SEPARATOR))
        .push(text(parts.total.as_str()).size(TEXT_ROW))
        .push(note(words::parts_included()))
        .into()
}
