//! What a copy of a document holds and the new ids it gets (`docs/specs/duplicate.md` section 6).

use crate::document::Document;
use crate::module_data::{ErasedData, ModuleRegistry};
use crate::{DataId, DocumentId};
use std::collections::HashMap;
use uuid::Uuid;

/// The owner and purpose of each data with a fixed id.
type Fixed = HashMap<DataId, (Option<DocumentId>, String)>;

/// Fresh ids for the copies of the data of `document` whose id is not fixed by a purpose.
pub fn fresh_ids(document: &Document, fixed: &Fixed) -> Vec<(DataId, DataId)> {
    let random = document.data.iter().filter(|id| !fixed.contains_key(id));
    random.map(|id| (*id, DataId::new_v4())).collect()
}

/// The id each data of `document`, the document `source`, has in `copy`: the one `named` gives, or
/// the one fixed for the copy under `root` where a purpose fixes it. `None` when a data has none.
pub fn ids_in_copy(
    (source, document): (DocumentId, &Document),
    copy: DocumentId,
    named: &HashMap<DataId, DataId>,
    fixed: &Fixed,
    root: Option<Uuid>,
) -> Option<HashMap<DataId, DataId>> {
    let new = |id: &DataId| match fixed.get(id) {
        Some((owner, purpose)) => (*owner == Some(source) && !named.contains_key(id))
            .then_some(root)
            .flatten()
            .map(|root| crate::fixed::fixed_id(root, Some(copy), purpose)),
        None => named.get(id).copied(),
    };
    document
        .data
        .iter()
        .map(|id| Some((*id, new(id)?)))
        .collect()
}

/// `data` as a copy holds it: without user state, its references to data of `ids` at their copies.
pub fn copied(
    data: &ErasedData,
    ids: &HashMap<DataId, DataId>,
    reg: &ModuleRegistry,
) -> ErasedData {
    let mut data = data.clone();
    if let Some(entry) = reg.0.get(&data.module) {
        (entry.reset_user)(&mut data);
        if let Some(remap) = entry.hooks.remap {
            remap(&mut data, ids);
        }
    }
    data
}
