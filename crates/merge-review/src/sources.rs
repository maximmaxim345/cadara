//! What one branch placed in an assembly or drew on a sheet while the other deleted it, or what
//! it is on.

use crate::lost::changes;
use crate::states::{assembly, data_name, object_name, States};
use crate::{About, Item};
use drawing_module::{
    Drawing, DrawingModule, DrawingTransaction, PartsTableChange, Sheet, View, ViewChange,
};
use project::{Change, DataId, LogEntry, MergeSide, ModuleRegistry, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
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

pub const fn item(data: DataId, object: Option<Value>, name: Option<String>, text: String) -> Item {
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

pub fn drawing(view: &ProjectView, data: DataId) -> Option<&Drawing> {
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

/// A sheet or what lies on one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Drawn {
    Sheet(Uuid),
    View(Uuid),
    Dimension(Uuid),
    Note(Uuid),
    PartsList(Uuid),
}

impl Drawn {
    /// What `args` adds, the sheets with what is on them.
    fn added(args: &DrawingTransaction) -> Vec<Self> {
        match args {
            DrawingTransaction::AddSheet(sheet) => {
                let views = sheet.views().iter().map(|view| Self::View(view.id));
                let dimensions = sheet.dimensions().iter().map(|d| Self::Dimension(d.id));
                let notes = sheet.notes().iter().map(|note| Self::Note(note.id));
                let lists = sheet.parts_tables().iter().map(|l| Self::PartsList(l.id));
                let on_it = views.chain(dimensions).chain(notes).chain(lists);
                std::iter::once(Self::Sheet(sheet.id))
                    .chain(on_it)
                    .collect()
            }
            DrawingTransaction::AddView { view, .. } => vec![Self::View(view.id)],
            DrawingTransaction::AddDimension(dimension) => vec![Self::Dimension(dimension.id)],
            DrawingTransaction::AddNote { note, .. } => vec![Self::Note(note.id)],
            DrawingTransaction::AddPartsTable(list) => vec![Self::PartsList(list.id)],
            _ => Vec::new(),
        }
    }

    const fn edited(args: &DrawingTransaction) -> Option<Self> {
        Some(match args {
            DrawingTransaction::EditSheet { id, .. } | DrawingTransaction::MoveSheet { id, .. } => {
                Self::Sheet(*id)
            }
            DrawingTransaction::EditView { id, .. } => Self::View(*id),
            DrawingTransaction::EditDimension { id, .. } => Self::Dimension(*id),
            DrawingTransaction::EditNote { id, .. } => Self::Note(*id),
            // An export saves the numbers a list shows, which changes nothing anybody sees.
            DrawingTransaction::EditPartsTable {
                change: PartsTableChange::GiveNumbers(_),
                ..
            } => return None,
            DrawingTransaction::EditPartsTable { id, .. } => Self::PartsList(*id),
            _ => return None,
        })
    }

    fn is_in(self, drawing: &Drawing) -> bool {
        match self {
            Self::Sheet(id) => drawing.sheet(id).is_some(),
            Self::View(id) => drawing.view(id).is_some(),
            Self::Dimension(id) => drawing.dimension(id).is_some(),
            Self::Note(id) => drawing.note(id).is_some(),
            Self::PartsList(id) => drawing.parts_table(id).is_some(),
        }
    }

    /// What it is on in `drawing`, the view or the sheet it goes with.
    fn on(self, drawing: &Drawing) -> Option<Self> {
        match self {
            Self::Sheet(_) => None,
            Self::View(id) => {
                let (sheet, view) = drawing.view(id)?;
                Some(view.parent().map_or(Self::Sheet(sheet.id), Self::View))
            }
            Self::Dimension(id) => Some(Self::View(drawing.dimension(id)?.view)),
            Self::Note(id) => Some(Self::Sheet(drawing.sheet_with(id)?.id)),
            Self::PartsList(id) => Some(Self::View(drawing.parts_table(id)?.view)),
        }
    }

    /// As the module of drawings names it.
    fn object(self) -> Value {
        match self {
            Self::Sheet(id) => json!({ "sheet": id }),
            Self::View(id) => json!({ "view": id }),
            Self::Dimension(id) => json!({ "dimension": id }),
            Self::Note(id) => json!({ "note": id }),
            Self::PartsList(id) => json!({ "parts_list": id }),
        }
    }
}

/// What one branch changed on something the other deleted.
#[derive(Default)]
struct OnDeleted {
    dimensions: HashSet<Uuid>,
    /// It did more than add dimensions.
    more: bool,
}

/// The sheets, views, dimensions, notes and parts lists one branch deleted while the other changed
/// them or drew on them, which has no effect in the result.
pub fn drawn_on_deleted(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let [into, from] = states.apart();
    let sides = [
        (states.before, states.source, into, MergeSide::Into),
        (states.source, states.before, from, MergeSide::From),
    ];
    let items = sides.into_iter().flat_map(|(has, lacks, entries, side)| {
        let by = match side {
            MergeSide::Into => MergeSide::From,
            _ => MergeSide::Into,
        };
        let on_deleted = on_deleted(states, has, lacks, &entries).into_iter();
        on_deleted.filter_map(move |((data, deleted), changed)| {
            let object = deleted.object();
            let name = object_name(&[has], reg, data, &object)?;
            let (branch, other) = (states.branch(by)?, states.branch(side)?);
            let text = if changed.more {
                words::merge_changes_deleted(&name, branch, other)
            } else {
                words::merge_dimensions_deleted(&name, branch, other, changed.dimensions.len())
            };
            Some(Item {
                about: About::Deleted,
                ..item(data, Some(object), Some(name), text)
            })
        })
    });
    items.collect()
}

/// The changes of drawings in `entries`.
pub fn drawing_changes<'a>(entries: &[&'a LogEntry]) -> Vec<(DataId, &'a DrawingTransaction)> {
    let all = entries.iter().flat_map(|entry| changes(entry));
    all.filter_map(Change::transaction::<DrawingModule>)
        .collect()
}

/// What `entries` of the branch `has` changed on something that `lacks` deleted, by the outermost
/// thing deleted.
fn on_deleted(
    states: &States,
    has: &ProjectView,
    lacks: &ProjectView,
    entries: &[&LogEntry],
) -> BTreeMap<(DataId, Drawn), OnDeleted> {
    let all = drawing_changes(entries);
    let added = |(data, args): &(DataId, &DrawingTransaction)| {
        let data = *data;
        let added = Drawn::added(args).into_iter();
        added.map(move |new| (data, new))
    };
    // What the other branch never had it did not delete.
    let own: HashSet<(DataId, Drawn)> = all.iter().flat_map(added).collect();
    let mut found: BTreeMap<(DataId, Drawn), OnDeleted> = BTreeMap::new();
    for (data, args) in all {
        let there = drawing(has, data).zip(drawing(lacks, data));
        let Some(((there, other), result)) = there.zip(drawing(states.result, data)) else {
            continue;
        };
        for changed in Drawn::added(args).into_iter().chain(Drawn::edited(args)) {
            if !changed.is_in(there) || changed.is_in(result) {
                continue;
            }
            let holders = std::iter::successors(Some(changed), |held| held.on(there));
            let gone = holders.filter(|held| !held.is_in(other) && !own.contains(&(data, *held)));
            let Some(deleted) = gone.last() else {
                continue;
            };
            let on = found.entry((data, deleted)).or_default();
            match changed {
                Drawn::Dimension(id) if own.contains(&(data, changed)) => {
                    on.dimensions.insert(id);
                }
                _ => on.more = true,
            }
        }
    }
    found
}
