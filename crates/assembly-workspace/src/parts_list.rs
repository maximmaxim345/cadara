//! A read-only view of the Parts panel, kept only while the user asks for quantities.

use crate::{AssemblyWorkspace, Cx, Message, ViewCx};
use iced::widget::{column, row, text};
use iced::{Element, Length};
use model_cache::{PartQuantity, PartsListError};
use project::{FolderPath, ProjectView};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};
use workspace::Read;

mod csv;

texts::area!(words, "parts");

const MAX_LABEL_BYTES: usize = PartQuantity::MAX_LABEL_BYTES;
const MAX_SETTINGS: usize = PartQuantity::MAX_SETTINGS;

#[derive(PartialEq, Eq)]
enum ListError {
    Build(PartsListError),
    Labels,
}

pub struct PartsList {
    view: Weak<ProjectView>,
    language: texts::Language,
    generation: u64,
    table: Result<Table, ListError>,
}

#[derive(PartialEq, Eq)]
struct Table {
    rows: Vec<Row>,
    total: String,
}

#[derive(PartialEq, Eq)]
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
            .map_err(ListError::Build)
            .and_then(|parts| table(cx, &parts));
        PartsList {
            view: Arc::downgrade(cx.view),
            language: texts::language(),
            generation,
            table,
        }
    }
}

fn charge(left: &mut usize, amount: usize) -> Result<(), ListError> {
    *left = left.checked_sub(amount).ok_or(ListError::Labels)?;
    Ok(())
}

/// Every variant shows the union of the parameters overridden on this source. Charge each
/// new key once per row before making the first label, including the part's own values.
fn settings(
    parts: &[PartQuantity],
) -> Result<HashMap<project::DataId, HashSet<uuid::Uuid>>, ListError> {
    let mut variants = HashMap::new();
    for part in parts {
        *variants.entry(part.source).or_insert(0) += 1;
    }
    let mut left = MAX_SETTINGS;
    let mut keys = HashMap::<_, HashSet<_>>::new();
    for part in parts {
        for &id in part.overrides.keys() {
            if keys.entry(part.source).or_default().insert(id) {
                charge(&mut left, variants[&part.source])?;
            }
        }
    }
    Ok(keys)
}

/// Keep source names, not aliases given to individual placements. A folder or the owning
/// assembly distinguishes names in different places. Even equal rounded values stay distinct.
fn table(cx: &ViewCx<'_>, parts: &[PartQuantity]) -> Result<Table, ListError> {
    let settings = settings(parts)?;
    let mut left = MAX_LABEL_BYTES;
    let mut rows = Vec::new();
    let mut total = 0;
    for part in parts {
        total += part.quantity;
        rows.push(part_row(cx, part, settings.get(&part.source), &mut left)?);
    }
    // Number every row together, so no generated label can match an unnumbered real name.
    let mut labels = HashSet::new();
    if rows
        .iter()
        .any(|row| !labels.insert((&row.name, &row.detail)))
    {
        for (index, row) in rows.iter_mut().enumerate() {
            let numbered = words::parts_item(&row.name, index + 1);
            charge(&mut left, numbered.len().saturating_sub(row.name.len()))?;
            row.name = numbered;
        }
    }
    Ok(Table {
        rows,
        total: words::parts_total(total),
    })
}

fn part_row(
    cx: &ViewCx<'_>,
    part: &PartQuantity,
    keys: Option<&HashSet<uuid::Uuid>>,
    left: &mut usize,
) -> Result<Row, ListError> {
    const UNAVAILABLE: ListError = ListError::Build(PartsListError::Unavailable);
    let document = cx
        .view
        .owner_of(part.source)
        .and_then(|id| cx.view.open_document(id))
        .ok_or(UNAVAILABLE)?;
    if document
        .path()
        .is_some_and(|path| path.as_str().len() > MAX_LABEL_BYTES)
    {
        return Err(ListError::Labels);
    }
    let mut detail = String::new();
    let host = assembly_module::host_of(cx.view, part.source).map(|(_, host)| host);
    let name = if let Some(host) = host {
        let inline = host
            .parts()
            .iter()
            .find(|p| p.data == part.source)
            .ok_or(UNAVAILABLE)?;
        charge(left, inline.name.len())?;
        let path = document
            .path()
            .map_or_else(|| document.name(), |p| p.as_str().into());
        detail = words::parts_inline(path);
        inline.name.clone()
    } else {
        if document.primary() != part.source {
            return Err(UNAVAILABLE);
        }
        let name = document.name();
        charge(left, name.len())?;
        if let Some(FolderPath::Path(folder)) = document.path().map(project::Path::parent) {
            detail.push_str(folder.as_str());
        }
        name.into_owned()
    };
    charge(left, detail.len())?;
    if let Some(keys) = keys {
        let design = AssemblyWorkspace::placed_part(cx, part.source).ok_or(UNAVAILABLE)?;
        // Counting already checked the parameter scope for this source and its variants.
        let outer = model_cache::outer_parameters(cx.view, part.source);
        let mut formulas = design.formulas(&outer, None);
        let mut table = formulas.table.clone();
        table.apply_overrides(&part.overrides);
        formulas.table = &table;
        let reads = formulas.reads(AssemblyWorkspace::units(cx));
        for parameter in table.iter().filter(|p| keys.contains(&p.id)) {
            // Derived units such as areas show the expression. Borrow it until it fits.
            let value = workspace_kit::parameters::read_value(&reads, parameter);
            let value = value.as_deref().unwrap_or(&parameter.expression.text);
            if parameter.name.len() + value.len() > *left {
                return Err(ListError::Labels);
            }
            let line = words::parts_setting(&parameter.name, value);
            charge(left, line.len() + usize::from(!detail.is_empty()))?;
            if !detail.is_empty() {
                detail.push('\n');
            }
            detail.push_str(&line);
        }
    }
    Ok(Row {
        name,
        detail,
        quantity: part.quantity,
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
                Ok(table) => {
                    quantities(table, Message::ExportPartsList(self.view.clone(), cx.data))
                }
                Err(ListError::Build(PartsListError::Building)) => note(words::parts_building()),
                Err(error) => text(match error {
                    ListError::Build(error) => error.to_string(),
                    ListError::Labels => words::parts_labels(MAX_LABEL_BYTES, MAX_SETTINGS),
                })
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

fn quantities(parts: &Table, export: Message) -> Element<'_, Message> {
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
        .push(
            row![
                iced::widget::container(text(parts.total.as_str()).size(TEXT_ROW))
                    .width(Length::Fill),
                icara::pill_button(words::parts_csv_export(), Some(export)),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(6),
        )
        .push(note(words::parts_included()))
        .into()
}
