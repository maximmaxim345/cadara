//! What one branch placed in an assembly or drew on a sheet while the other deleted it.

use crate::states::{assembly, data_name, object_name, States};
use crate::{About, Item};
use drawing_module::{Drawing, DrawingModule, DrawingTransaction, Sheet, View, ViewChange};
use project::{DataId, MergeSide, ModuleRegistry, ProjectView};
use serde_json::{json, Value};
use uuid::Uuid;

texts::area!(words, "merge");

/// More views of one drawing than this take one line together.
const MOST_VIEWS: usize = 3;

fn is_gone(view: &ProjectView, source: DataId) -> bool {
    view.owner_of(source).is_none()
}

/// Something that shows nothing in the result alone.
#[derive(Clone, Copy)]
struct Emptied<'s> {
    /// The branch it still shows something on.
    has: &'s ProjectView,
    /// What it showed there.
    source: DataId,
    /// The branch that deleted that.
    by: MergeSide,
}

/// Whether what shows `source` in the result shows nothing there alone, with `source_in` telling
/// what it shows on a branch.
fn emptied<'s>(
    states: &States<'s>,
    source: DataId,
    source_in: impl Fn(&ProjectView) -> Option<DataId>,
) -> Option<Emptied<'s>> {
    if !is_gone(states.result, source) {
        return None;
    }
    let sides: [(&'s ProjectView, &ProjectView, _); 2] = [
        (states.before, states.source, MergeSide::From),
        (states.source, states.before, MergeSide::Into),
    ];
    sides.into_iter().find_map(|(has, lacks, by)| {
        let shows = source_in(has) == Some(source) && !is_gone(has, source);
        let known = source_in(lacks).is_some_and(|source| is_gone(lacks, source));
        (shows && is_gone(lacks, source) && !known).then_some(Emptied { has, source, by })
    })
}

const fn item(data: DataId, object: Option<Value>, name: Option<String>, text: String) -> Item {
    Item {
        data: Some(data),
        object,
        name,
        about: About::LostAnchor,
        text,
    }
}

/// The placements that show nothing in the result alone, as what they place is gone.
pub fn placements(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let result = states.result;
    let placements = result.data_ids().flat_map(|data| {
        let placed = assembly(result, data).map_or(&[][..], |assembly| assembly.instances());
        placed.iter().map(move |placed| (data, placed))
    });
    let items = placements.filter_map(|(data, placed)| {
        let source_in = |view: &_| Some(assembly(view, data)?.instance(placed.id)?.source);
        let Emptied { has, source, by } = emptied(states, placed.source, source_in)?;
        let object = json!({ "instance": placed.id });
        // The result only knows it as a missing part.
        let name = object_name(&[has], reg, data, &object);
        let text = words::merge_placed_deleted(data_name(&[has], source), states.branch(by)?);
        Some(item(data, Some(object), name, text))
    });
    items.collect()
}

fn drawing(view: &ProjectView, data: DataId) -> Option<&Drawing> {
    Some(view.open_data_by_id::<DrawingModule>(data)?.persistent)
}

/// The views that show nothing in the result alone, as what they show is gone. One that belongs to
/// another of them stands behind that.
pub fn views(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let drawings = states.result.data_ids();
    let drawings = drawings.filter_map(|data| Some((data, drawing(states.result, data)?)));
    drawings
        .flat_map(|(data, drawing)| views_of(states, reg, data, drawing))
        .collect()
}

fn views_of(states: &States, reg: &ModuleRegistry, data: DataId, result: &Drawing) -> Vec<Item> {
    let source = |drawing: &Drawing, id| Some(drawing.seen(id)?.0);
    let views = result.sheets().iter().flat_map(Sheet::views);
    let gone: Vec<(&View, Emptied)> = views
        .filter_map(|view| {
            let source_in = |shown: &_| source(drawing(shown, data)?, view.id);
            let emptied = emptied(states, source(result, view.id)?, source_in)?;
            Some((view, emptied))
        })
        .collect();
    let listed = |id: Uuid| gone.iter().any(|(view, _)| view.id == id);
    let mut items = Vec::new();
    for by in [MergeSide::Into, MergeSide::From] {
        let Some(branch) = states.branch(by) else {
            continue;
        };
        let all: Vec<_> = gone.iter().filter(|(_, gone)| gone.by == by).collect();
        let alone = all
            .iter()
            .filter(|(view, _)| !view.parent().is_some_and(listed));
        if alone.clone().count() > MOST_VIEWS {
            items.push(item(data, None, None, together(&all, branch)));
            continue;
        }
        items.extend(alone.filter_map(|(view, Emptied { has, source, .. })| {
            let object = json!({ "view": view.id });
            let name = object_name(&[states.result], reg, data, &object)?;
            let text = words::merge_view_deleted(data_name(&[has], *source), branch);
            Some(item(data, Some(object), Some(name), text))
        }));
    }
    items
}

fn together(views: &[&(&View, Emptied)], branch: &str) -> String {
    let count = views.len();
    let mut shown = views.iter().map(|(_, gone)| (gone.has, gone.source));
    match shown.next() {
        Some((has, source)) if shown.all(|(_, other)| other == source) => {
            words::merge_views_deleted(count, data_name(&[has], source), branch)
        }
        _ => words::merge_views_deleted_several(count, branch),
    }
}

/// The name of the model or the exploded view that `value`, a change of a view of the drawing
/// `data`, shows, which only the project knows.
pub fn drawn_name(view: &ProjectView, data: DataId, value: &Value) -> Option<String> {
    let drawing = drawing(view, data)?;
    let DrawingTransaction::EditView { id, change } = serde_json::from_value(value.clone()).ok()?
    else {
        return None;
    };
    match change {
        ViewChange::SetSource(source) => {
            (!is_gone(view, source)).then(|| data_name(&[view], source))
        }
        ViewChange::SetExplosion(Some(explosion)) => {
            let assembly = assembly(view, drawing.seen(id)?.0)?;
            Some(assembly.explosion(explosion)?.name.clone())
        }
        _ => None,
    }
}
