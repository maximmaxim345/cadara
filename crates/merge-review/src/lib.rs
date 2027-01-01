#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What the review of a merge lists (`docs/specs/branches.md` sections 6 and 7): the fields both
//! branches set to different inputs, the changes the merge left without effect and what fails or
//! was repaired in the result alone, grouped by document and worded for the user.
//!
//! A [`Session`] is an open review of a [`project::MergeProposal`], and [`review_left`] lists the
//! items a branch still has open. Both replay the project, so an app calls them away from the
//! thread it draws on where it has another.

mod brings;
mod check;
mod findings;
mod iso;
mod lost;
mod materials;
mod overrides;
mod places;
mod session;
mod sources;
mod states;

pub use check::Progress;
pub use session::Session;

use project::{
    ChooseError, DataId, DocumentId, LogKey, ModuleRegistry, Project, ProjectView,
    ProjectViewError, ReviewItem, UserId,
};
use serde_json::Value;
use states::Writers;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

/// Everything one review lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    /// Folders first, then the material library, then the documents by name.
    pub groups: Vec<Group>,
}

/// The items of one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// `None` for items about folders and those of the material library.
    pub document: Option<DocumentId>,
    /// The path of the document, in the result where it is there. What the list calls the
    /// material library, empty for folders.
    pub name: String,
    pub items: Vec<Item>,
}

/// One thing to look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub data: Option<DataId>,
    /// What it is about inside `data`, as the module names it, to select it.
    pub object: Option<Value>,
    /// The name of the object, such as `Extrude 1`, `None` for the document itself.
    pub name: Option<String>,
    pub about: About,
    /// What happened, in full sentences.
    pub text: String,
}

impl Item {
    /// Whether the item waits for a choice of the user.
    #[must_use]
    pub const fn needs_choice(&self) -> bool {
        matches!(&self.about, About::Field(field) if field.chosen.is_none())
    }
}

/// What an [`Item`] tells of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// A field set to different inputs by changes that had not seen each other.
    Field(Box<Field>),
    /// A change of something the other branch deleted, which has no effect.
    Deleted,
    /// A change of something the other branch had undone, which has no effect.
    Undone,
    /// A constraint, joint or other reference whose target is gone.
    LostAnchor,
    /// A pick found again another way than by its name.
    RepairedPick,
    /// A step, a placement or a joint that fails though it built on both branches.
    Error,
    /// A parameter, a document or a folder both branches renamed.
    Renamed,
    /// A document or a parameter that got a number after its name, as another one has the name.
    Numbered,
    /// A document or a folder both branches moved, or one that moved or went as the other branch
    /// deleted or moved a folder.
    Folder,
    /// Assemblies that place each other.
    Loop,
    /// A sketch whose constraints do not solve.
    Unsolved,
    /// A material one branch deleted while the other one changed, added or used it.
    MaterialDeleted,
}

/// A field with competing inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The item as the project has it, which a choice takes.
    pub item: ReviewItem,
    /// The label of the field, such as `Depth`.
    pub label: String,
    pub inputs: Vec<Input>,
    /// The value the result uses, with its unit, `None` when no words fit it or the result no
    /// longer has the field.
    pub used: Option<String>,
    /// The place among `inputs` of the one the result uses, `None` for another value.
    pub used_input: Option<usize>,
    /// The value chosen in this review. The result can use another one, such as an offset held
    /// to the limits of its joint.
    pub chosen: Option<Value>,
}

/// One of the competing inputs of a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// What a choice of this input stores.
    pub value: Value,
    /// The value with its unit, such as `720 mm`.
    pub text: String,
    /// The name of the branch it came from, `None` when no merge brought the inputs together.
    pub branch: Option<String>,
    /// Who made it, by the first change that did.
    pub author: Author,
    /// The changes that made it.
    pub changes: Vec<LogKey>,
}

/// Who wrote a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Author {
    pub user: Option<UserId>,
    /// The display name the user's session recorded.
    pub name: Option<String>,
    /// When it was written, by the writer's own clock.
    pub time: Option<SystemTime>,
}

impl Review {
    /// Every item with its group, in the order they show.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.groups.iter().flat_map(|group| &group.items)
    }

    /// How many items wait for a choice.
    #[must_use]
    pub fn left(&self) -> usize {
        self.items().filter(|item| item.needs_choice()).count()
    }

    fn of(views: &[&ProjectView], items: Vec<Item>, folders: Vec<Item>) -> Self {
        type Key = (bool, String, Option<DocumentId>);
        let mut groups: BTreeMap<Key, Vec<Item>> = BTreeMap::new();
        if !folders.is_empty() {
            groups.insert(Key::default(), folders);
        }
        for item in items {
            let key = item.data.map(|data| {
                materials::heading(views, data).map_or_else(
                    || states::document_of(views, data),
                    |heading| (None, heading.into()),
                )
            });
            let (document, name) = key.unwrap_or_default();
            let key = (document.is_some(), name, document);
            groups.entry(key).or_default().push(item);
        }
        let groups = groups.into_iter().map(|((_, name, document), mut items)| {
            items.sort_by_cached_key(|item| {
                let object = item.object.as_ref().map(ToString::to_string);
                (
                    !item.needs_field(),
                    item.name.clone(),
                    object,
                    item.text.clone(),
                )
            });
            items.dedup();
            Group {
                document,
                name,
                items,
            }
        });
        Self {
            groups: groups.collect(),
        }
    }
}

impl Item {
    const fn needs_field(&self) -> bool {
        matches!(self.about, About::Field(_))
    }
}

/// The items the open branch of `project` has open, whichever merge or writers left them
/// (`docs/specs/branches.md` section 7). Items a merge brought tell which branch made which
/// input.
///
/// # Errors
/// Returns an error if a module the project uses is not registered.
pub fn review_left(project: &Project, reg: &ModuleRegistry) -> Result<Review, ProjectViewError> {
    let view = Arc::new(project.create_view(reg)?);
    let names = states::branch_names(project, reg)?;
    let writers = Writers::of(project);
    let mut items = Vec::new();
    for item in project.review_items(reg, project.current_branch())? {
        let behind = project.branches_behind(reg, &item);
        let into = names.of(item.branch);
        let fields = Fields {
            view: &view,
            writers: &writers,
            branch: Box::new(|key| {
                let at = item.keys.iter().position(|k| k == key)?;
                Some(names.of(behind.as_ref()?[at]))
            }),
            into: &into,
        };
        items.push(field_item(&fields, reg, &item, None, true));
    }
    Ok(Review::of(&[&view], items, Vec::new()))
}

/// Settles `item` of the open branch of `project`, which `view` shows, with `value`
/// ([`Project::choose`]).
///
/// The choice keeps what it uses when the merge is undone. Undo of the data holding the field
/// takes it back, and that of `tab` where no document holds it.
///
/// # Errors
/// Returns an error like [`Project::choose`] and writes nothing then.
pub fn settle(
    project: &mut Project,
    view: &ProjectView,
    reg: &ModuleRegistry,
    item: &ReviewItem,
    value: &Value,
    tab: DataId,
) -> Result<(), ChooseError> {
    let from = project.log().len();
    project.choose_in(reg, item, value, undone_in(view, item.data, tab))?;
    materials::keep_chosen(project, view, reg, from);
    Ok(())
}

/// The data whose Undo takes back a choice about `data`, made in `tab`. No tab edits what belongs
/// to no document, such as the material library.
#[must_use]
pub fn undone_in(view: &ProjectView, data: DataId, tab: DataId) -> DataId {
    if view.owner_of(data).is_some() {
        view.home_of(data)
    } else {
        tab
    }
}

/// The name of the branch a change came from.
type BranchOf<'a> = Box<dyn Fn(&LogKey) -> Option<String> + 'a>;

/// What wording a field reads besides its item.
struct Fields<'a> {
    view: &'a ProjectView,
    writers: &'a Writers,
    branch: BranchOf<'a>,
    /// The name of the open branch.
    into: &'a str,
}

impl Fields<'_> {
    /// `value` of the field `target` as its dialog shows it, `None` when no words fit it.
    fn text(
        &self,
        reg: &ModuleRegistry,
        data: DataId,
        target: &Value,
        value: &Value,
    ) -> Option<String> {
        let of_module = overrides::text(self.view, reg, data, target, value);
        of_module.or_else(|| sources::drawn_name(self.view, data, value))
    }
}

/// What the changes of `item` did, without what the result uses.
fn what_happened(fields: &Fields, item: &ReviewItem) -> String {
    let on = |keys: &mut dyn Iterator<Item = &LogKey>| -> BTreeSet<Option<String>> {
        keys.map(|key| (fields.branch)(key)).collect()
    };
    let put_back = |key: &&LogKey| item.put_back.contains(key);
    if item.put_back.is_empty() {
        let mut branches = on(&mut item.keys.iter());
        branches.remove(&None);
        return match branches.len() {
            0 | 1 => "Two changes made apart set this".into(),
            2 => "Both branches changed this".into(),
            several => format!("{several} branches changed this"),
        };
    }
    let changed = on(&mut item.keys.iter().filter(|key| !put_back(key)));
    let back = on(&mut item.keys.iter().filter(put_back));
    let changed: Vec<_> = changed.into_iter().collect();
    let back: Vec<_> = back.into_iter().collect();
    match (&changed[..], &back[..]) {
        ([Some(changed)], [Some(back)]) if changed != back => {
            format!("{changed} changed this, and a later change on {back} put it back")
        }
        _ => "One change set this, and another made apart put it back".into(),
    }
}

/// `left` for one that stayed open after its merge, which names the branches with their inputs.
fn field_item(
    fields: &Fields,
    reg: &ModuleRegistry,
    item: &ReviewItem,
    chosen: Option<&Value>,
    left: bool,
) -> Item {
    let Fields { view, .. } = fields;
    let (data, target) = (item.data, &item.target);
    let same = |a: &Value, b: &Value| view.same_value(reg, data, target, a, b);
    let text = |value: &Value| fields.text(reg, data, target, value);
    let mut inputs: Vec<Input> = Vec::new();
    for (key, value) in &item.alternatives {
        let branch = (fields.branch)(key);
        if let Some(input) = inputs.iter_mut().find(|input| same(&input.value, value)) {
            if input.branch != branch {
                let names = input.branch.take().into_iter().chain(branch);
                input.branch = Some(names.collect::<Vec<_>>().join(" and "));
            }
            input.changes.push(*key);
            continue;
        }
        inputs.push(Input {
            value: value.clone(),
            text: String::new(),
            branch,
            author: fields.writers.author(key),
            changes: vec![*key],
        });
    }
    // The open branch's input comes first, whoever wrote first.
    inputs.sort_by_key(|input| {
        input
            .branch
            .as_ref()
            .is_some_and(|name| name != fields.into)
    });
    for input in &mut inputs {
        let place = input.branch.as_ref().map(|name| format!("As on {name}"));
        input.text = text(&input.value)
            .or(place)
            .unwrap_or_else(|| "Another input".into());
    }
    // Two picks of three edges read alike, and only their branch tells them apart.
    let texts: Vec<String> = inputs.iter().map(|input| input.text.clone()).collect();
    for input in &mut inputs {
        let alike = texts.iter().filter(|text| **text == input.text).count() > 1;
        if let Some(name) = input.branch.as_ref().filter(|_| alike) {
            input.text = format!("{}, as on {name}", input.text);
        }
    }
    let shown = |value: &Value| {
        let input = inputs.iter().find(|input| same(&input.value, value));
        input
            .map(|input| input.text.clone())
            .or_else(|| text(value))
    };
    let written = item.alternatives.last().map(|(_, value)| value);
    let current = written.and_then(|value| view.field_value(reg, data, target, value));
    let used_input = current
        .as_ref()
        .and_then(|now| inputs.iter().position(|i| same(&i.value, now)));
    let used = current.as_ref().and_then(shown);
    let result = current
        .as_ref()
        .map(|_| used.as_deref().unwrap_or("another input"));
    let set: Vec<String> = inputs
        .iter()
        .map(|input| {
            input.branch.as_ref().map_or_else(
                || input.text.clone(),
                |who| format!("{} on {who}", input.text),
            )
        })
        .collect();
    let what = what_happened(fields, item);
    let other = chosen.filter(|chosen| !current.as_ref().is_some_and(|now| same(chosen, now)));
    let other = other.map(|chosen| shown(chosen).unwrap_or_else(|| "another input".into()));
    let text = match (result, left) {
        (Some(used), false) => other.map_or_else(
            || format!("{what}. The result uses {used}."),
            |chosen| format!("{what}. You chose {chosen}, but the result uses {used}."),
        ),
        (None, false) => format!("{what}. The result no longer has this setting."),
        (Some(used), true) => format!(
            "{what}: {}. {} has {used} now.",
            set.join(", "),
            fields.into
        ),
        (None, true) => format!("{what}: {}.", set.join(", ")),
    };
    Item {
        data: Some(data),
        object: Some(target.clone()),
        name: states::object_name(&[view], reg, data, target),
        text,
        about: About::Field(Box::new(Field {
            item: item.clone(),
            label: overrides::label(view, data, target)
                .or_else(|| view.field_name(reg, data, target))
                .unwrap_or_else(|| "Input".into()),
            inputs,
            used,
            used_input,
            chosen: chosen.cloned(),
        })),
    }
}
