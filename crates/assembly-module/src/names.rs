//! Names of inline parts, sources and instances as they show to the user.

use crate::assembly::Instance;
use crate::AssemblyModule;
use project::{DataId, ProjectView};
use uuid::Uuid;

/// The assembly holding `data` as one of its own parts, and the part's name.
#[must_use]
pub fn inline_host(view: &ProjectView, data: DataId) -> Option<(DataId, String)> {
    let primary = view.open_document(view.owner_of(data)?)?.primary();
    let assembly = view.open_data_by_id::<AssemblyModule>(primary)?;
    let part = assembly
        .persistent
        .parts()
        .iter()
        .find(|p| p.data == data)?;
    Some((primary, part.name.clone()))
}

/// The name of `source`: its document's, or the inline part's.
#[must_use]
pub fn source_name(view: &ProjectView, source: DataId) -> String {
    let Some(document) = view.owner_of(source).and_then(|d| view.open_document(d)) else {
        return "Missing part".into();
    };
    inline_host(view, source).map_or_else(|| document.name().into_owned(), |(_, name)| name)
}

/// The name the instance `id` of `instances` shows: its own, else its
/// source's, numbered past the source's first placement.
#[must_use]
pub fn instance_name(view: &ProjectView, instances: &[Instance], id: Uuid) -> String {
    let Some(instance) = instances.iter().find(|i| i.id == id) else {
        return "Missing part".into();
    };
    if !instance.name.is_empty() {
        return instance.name.clone();
    }
    let name = source_name(view, instance.source);
    match instance.number {
        0 | 1 => name,
        n if name.ends_with(|c: char| c.is_ascii_digit()) => format!("{name} ({n})"),
        n => format!("{name} {n}"),
    }
}
