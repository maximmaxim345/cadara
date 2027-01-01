//! A view of a drawing that one branch turned to Iso while the other added a side view or a section
//! to it. An Iso view has neither, so only the first of the two changes has an effect.

use crate::sources::{drawing, drawing_changes, item};
use crate::states::{object_name, States};
use crate::Item;
use drawing_module::{Direction, Drawing, DrawingTransaction, Shows, View, ViewChange};
use project::{DataId, MergeSide, ModuleRegistry, ProjectView};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

texts::area!(words, "merge");

type Changes<'a> = [(DataId, &'a DrawingTransaction)];

/// The directions `changes` turned the view `id` of the drawing `data` to.
fn directions<'a>(
    changes: &'a Changes<'_>,
    data: DataId,
    id: Uuid,
) -> impl Iterator<Item = Direction> + 'a {
    changes.iter().filter_map(move |(of, args)| match args {
        DrawingTransaction::EditView {
            id: turned,
            change: ViewChange::SetDirection(direction),
        } if (*of, *turned) == (data, id) => Some(*direction),
        _ => None,
    })
}

const fn is_iso(view: &View) -> bool {
    matches!(
        view.shows,
        Shows::Model {
            direction: Direction::Iso,
            ..
        }
    )
}

/// The view the branch of `has` added `id` to, itself or through others it is `new` with.
fn added_to(has: &Drawing, new: impl Fn(Uuid) -> bool, id: Uuid) -> Option<Uuid> {
    let parent = |id: &Uuid| has.view(*id)?.1.parent();
    std::iter::successors(parent(&id), parent).find(|id| !new(*id))
}

/// The views one branch turned to Iso and the other added others to, with what is lost of it.
pub fn turned_and_added(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let [into, from] = states.apart().map(|entries| drawing_changes(&entries));
    let mut items = added_beside(
        states,
        reg,
        (states.before, &into, MergeSide::Into),
        (states.source, &from, MergeSide::From),
    );
    items.extend(added_beside(
        states,
        reg,
        (states.source, &from, MergeSide::From),
        (states.before, &into, MergeSide::Into),
    ));
    items
}

type Side<'a> = (&'a ProjectView, &'a Changes<'a>, MergeSide);

/// What is lost where `adds` added views to one that `turns` turned.
fn added_beside(
    states: &States,
    reg: &ModuleRegistry,
    (has, added, adds): Side<'_>,
    (other, turned, turns): Side<'_>,
) -> Vec<Item> {
    let new = added.iter().filter_map(|(data, args)| match args {
        DrawingTransaction::AddView { view, .. } => Some((*data, view.id)),
        _ => None,
    });
    let new: BTreeSet<(DataId, Uuid)> = new.collect();
    // By the view they were added to, how many of them are gone.
    let mut beside: BTreeMap<(DataId, Uuid), usize> = BTreeMap::new();
    for &(data, id) in &new {
        let drawings = drawing(has, data).zip(drawing(states.result, data));
        let Some((there, result)) = drawings.filter(|(there, _)| there.view(id).is_some()) else {
            continue;
        };
        let to = added_to(there, |id| new.contains(&(data, id)), id);
        if let Some(to) = to.filter(|to| result.view(*to).is_some()) {
            let gone = usize::from(result.view(id).is_none());
            *beside.entry((data, to)).or_default() += gone;
        }
    }
    let turned_to_iso =
        |data, id| directions(turned, data, id).any(|direction| direction == Direction::Iso);
    beside.retain(|(data, id), _| turned_to_iso(*data, *id));
    let items = beside.into_iter().filter_map(|((data, id), gone)| {
        let object = json!({ "view": id });
        let name = object_name(&[has], reg, data, &object)?;
        let (added_on, turned_on) = (states.branch(adds)?, states.branch(turns)?);
        let is_iso = |view| Some(is_iso(drawing(view, data)?.view(id)?.1));
        let text = if gone > 0 {
            words::merge_iso_views_gone(&name, turned_on, added_on, gone)
        } else {
            // One that both turned is an item of its own.
            let refused = is_iso(other)?
                && !is_iso(states.result)?
                && directions(added, data, id).next().is_none();
            refused.then(|| words::merge_iso_refused(&name, added_on, turned_on))?
        };
        Some(item(data, Some(object), Some(name), text))
    });
    items.collect()
}
