//! What one branch placed in an assembly while the other deleted it.

use crate::states::{assembly, data_name, object_name, States};
use crate::{About, Item};
use project::{DataId, MergeSide, ModuleRegistry, ProjectView};
use serde_json::json;
use uuid::Uuid;

texts::area!(words, "merge");

fn source(view: &ProjectView, data: DataId, placement: Uuid) -> Option<DataId> {
    Some(assembly(view, data)?.instance(placement)?.source)
}

fn is_gone(view: &ProjectView, source: DataId) -> bool {
    view.owner_of(source).is_none()
}

/// The placements that show nothing in the result alone, as what they place is gone.
pub fn without_source(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let result = states.result;
    let placements = result.data_ids().flat_map(|data| {
        let placed = assembly(result, data).map_or(&[][..], |assembly| assembly.instances());
        let gone = placed.iter().filter(|p| is_gone(result, p.source));
        gone.map(move |p| (data, p.id, p.source))
    });
    let items = placements.filter_map(|(data, id, of)| {
        let sides = [
            (states.before, states.source, MergeSide::From),
            (states.source, states.before, MergeSide::Into),
        ];
        let (has, by) = sides.into_iter().find_map(|(has, lacks, by)| {
            let shows = source(has, data, id) == Some(of) && !is_gone(has, of);
            let known = source(lacks, data, id).is_some_and(|of| is_gone(lacks, of));
            (shows && is_gone(lacks, of) && !known).then_some((has, by))
        })?;
        let object = json!({ "instance": id });
        Some(Item {
            data: Some(data),
            // The result only knows it as a missing part.
            name: object_name(&[has], reg, data, &object),
            object: Some(object),
            about: About::LostAnchor,
            text: words::merge_placed_deleted(data_name(&[has], of), states.branch(by)?),
        })
    });
    items.collect()
}
