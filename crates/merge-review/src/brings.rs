//! How much a merge brings.

use crate::lost::changes;
use crate::states::States;
use project::{Change, DataId, DocumentId, MergeSide, ModuleRegistry};
use std::collections::BTreeSet;

enum Of {
    Data(DataId),
    Document(DocumentId),
}

const fn of(change: &Change) -> Option<Of> {
    match change {
        Change::Transaction { id, .. }
        | Change::UserTransaction { id, .. }
        | Change::CreateData { id, .. }
        | Change::EnsureData { id, .. }
        | Change::DeleteData(id)
        | Change::MoveData { id, .. }
        | Change::Resolve { id: Some(id), .. } => Some(Of::Data(*id)),
        Change::CreateDocument { id, .. }
        | Change::DeleteDocument(id)
        | Change::RenameDocument { id, .. }
        | Change::MoveDocument { id, .. }
        | Change::DuplicateDocument { document: id, .. } => Some(Of::Document(*id)),
        Change::Resolve { id: None, .. }
        | Change::MoveFolder { .. }
        | Change::CreateFolder(_)
        | Change::DeleteFolder(_)
        | Change::AddAttachment(_) => None,
    }
}

/// Such as "Tall brings 4 changes to Leg and Table.", a change it takes back counted as one.
pub fn sentence(states: &States, reg: &ModuleRegistry) -> String {
    let views = states.views();
    let brought = states.proposal.brings(reg);
    let entries = brought.iter().filter_map(|key| states.entry(key));
    let documents: BTreeSet<DocumentId> = entries
        .flat_map(changes)
        .filter_map(|change| match of(change)? {
            Of::Data(data) => views.iter().find_map(|view| view.owner_of(data)),
            Of::Document(document) => Some(document),
        })
        .collect();
    let name = |document| {
        let shown = views.iter().find_map(|view| view.open_document(document))?;
        Some(shown.name().into_owned())
    };
    let mut names: Vec<String> = documents.into_iter().filter_map(name).collect();
    names.sort_unstable();
    let from = states.branch(MergeSide::From).unwrap_or_default();
    let count = match brought.len() {
        1 => "1 change".into(),
        n => format!("{n} changes"),
    };
    let to = match &names[..] {
        [] => String::new(),
        [one] => format!(" to {one}"),
        [one, two] => format!(" to {one} and {two}"),
        [one, two, three] => format!(" to {one}, {two} and {three}"),
        [one, two, more @ ..] => format!(" to {one}, {two} and {} more", more.len()),
    };
    format!("{from} brings {count}{to}.")
}
