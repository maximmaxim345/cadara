#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! What the review of a merge lists (`docs/specs/branches.md` sections 6 and 7): the fields both
//! branches set to different inputs, the changes the merge left without effect and what fails or
//! was repaired in the result alone, grouped by document and worded for the user.
//!
//! [`review_merge`] reads a [`MergeProposal`] and [`review_left`] the items a branch still has
//! open. Both replay the project and [`review_merge`] also builds models, so an app calls them
//! away from the thread it draws on.

mod findings;
mod lost;
mod places;
mod states;

pub use findings::Builds;
use project::{
    DataId, DocumentId, LogKey, MergeProposal, MergeSide, ModuleRegistry, Project, ProjectView,
    ProjectViewError, ReviewItem, UserId,
};
use serde_json::Value;
use states::{States, Writers};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::SystemTime;

/// Everything one review lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    /// Sorted by the name of the document, what belongs to no document first.
    pub groups: Vec<Group>,
}

/// The items of one document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// `None` for items about folders.
    pub document: Option<DocumentId>,
    /// The path of the document, in the result where it is there.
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
}

/// A field with competing inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The item as the project has it, which a choice takes.
    pub item: ReviewItem,
    /// The label of the field, such as `Depth`.
    pub label: String,
    pub inputs: Vec<Input>,
    /// The value the result uses, with its unit, `None` when it no longer has the field.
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
    /// Which branches made it, `None` when the items come from no merge.
    pub side: Option<MergeSide>,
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
        let mut groups: BTreeMap<(String, Option<DocumentId>), Vec<Item>> = BTreeMap::new();
        if !folders.is_empty() {
            groups.insert((String::new(), None), folders);
        }
        for item in items {
            let key = item.data.map(|data| states::document_of(views, data));
            let (document, name) = key.unwrap_or_default();
            groups.entry((name, document)).or_default().push(item);
        }
        let groups = groups.into_iter().map(|((name, document), mut items)| {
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

/// What `proposal` brings for the user to look at, with the choices made so far.
///
/// With `builds` it also lists what fails or was repaired in the result alone, building the
/// documents both branches change. Without them it lists what the changes alone tell, to show
/// while the models build.
///
/// # Errors
/// Returns an error if a module the project uses is not registered.
pub fn review_merge(
    proposal: &MergeProposal,
    reg: &ModuleRegistry,
    builds: Option<&Builds>,
) -> Result<Review, ProjectViewError> {
    let states = States::of(proposal, reg)?;
    let fields = states.fields();
    let mut items: Vec<Item> = proposal
        .items()
        .iter()
        .map(|item| {
            let chosen = proposal.chosen(item);
            field_item(&fields, reg, item, chosen, false)
        })
        .collect();
    let renamed = lost::renamed(&states, reg);
    let mut lost = lost::without_effect(&states, reg)?;
    lost.retain(|lost| {
        let name = lost
            .object
            .as_ref()
            .and_then(|object| object.get("parameter")?.as_str());
        let told = |(item, typed): &(Item, _)| {
            item.data == lost.data && name.is_some_and(|name| BTreeSet::contains(typed, name))
        };
        !renamed.iter().any(told)
    });
    items.extend(renamed.into_iter().map(|(item, _)| item));
    items.extend(lost);
    let (numbered, mut folders) = lost::reported(&states, reg);
    items.extend(numbered);
    items.extend(places::documents(&states));
    folders.extend(places::folders(&states));
    if let Some(builds) = builds {
        items.extend(findings::only_in_result(&states, builds, reg));
    }
    Ok(Review::of(&states.views(), items, folders))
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
        let merge = project.merge_behind(reg, &item)?;
        let sides = merge.as_ref().map(|merge| merge.sides(reg, &item.keys));
        let from = merge.as_ref().map(|merge| names.of(merge.from));
        let into = names.of(item.branch);
        let fields = Fields {
            view: &view,
            writers: &writers,
            sides: Box::new(|key| {
                let at = item.keys.iter().position(|k| k == key)?;
                sides.as_ref()?[at]
            }),
            into: &into,
            from: from.as_deref(),
        };
        items.push(field_item(&fields, reg, &item, None, true));
    }
    Ok(Review::of(&[&view], items, Vec::new()))
}

/// Which branch made a change.
type Sides<'a> = Box<dyn Fn(&LogKey) -> Option<MergeSide> + 'a>;

/// What wording a field reads besides its item.
struct Fields<'a> {
    view: &'a ProjectView,
    writers: &'a Writers,
    sides: Sides<'a>,
    into: &'a str,
    /// The source of the merge that brought it.
    from: Option<&'a str>,
}

fn joined(a: Option<MergeSide>, b: Option<MergeSide>) -> Option<MergeSide> {
    match (a, b) {
        (a, b) if a == b => a,
        (None, side) | (side, None) => side,
        _ => Some(MergeSide::Both),
    }
}

/// What the changes of `item` did, without what the result uses.
fn what_happened(fields: &Fields, item: &ReviewItem, inputs: &[Input]) -> String {
    let across = inputs.iter().any(|i| i.side == Some(MergeSide::Into))
        && inputs.iter().any(|i| i.side == Some(MergeSide::From));
    if item.put_back.is_empty() {
        let what = if across {
            "Both branches changed this"
        } else {
            "Two changes made apart set this"
        };
        return what.into();
    }
    let (back, changed): (Vec<_>, Vec<_>) = item
        .keys
        .iter()
        .partition(|key| item.put_back.contains(key));
    let on = |keys: &[&LogKey], side| keys.iter().all(|key| (fields.sides)(key) == Some(side));
    let (into, from) = (fields.into, fields.from.unwrap_or("the other branch"));
    if on(&changed, MergeSide::Into) && on(&back, MergeSide::From) {
        format!("{into} changed this, and a later change on {from} put it back")
    } else if on(&changed, MergeSide::From) && on(&back, MergeSide::Into) {
        format!("{from} changed this, and a later change on {into} put it back")
    } else {
        "One change set this, and another made apart put it back".into()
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
    let text = |value: &Value| view.value_text(reg, data, target, value);
    let mut inputs: Vec<Input> = Vec::new();
    for (key, value) in &item.alternatives {
        let side = (fields.sides)(key);
        if let Some(input) = inputs.iter_mut().find(|input| same(&input.value, value)) {
            input.side = joined(input.side, side);
            input.changes.push(*key);
            continue;
        }
        inputs.push(Input {
            value: value.clone(),
            text: String::new(),
            side,
            author: fields.writers.author(key),
            changes: vec![*key],
        });
    }
    // The open branch's input comes first, whoever wrote first.
    inputs.sort_by_key(|input| matches!(input.side, Some(MergeSide::From)));
    let branch = |side| match side {
        Some(MergeSide::Into) => Some(fields.into),
        Some(MergeSide::From) => fields.from,
        _ => None,
    };
    for input in &mut inputs {
        let place = branch(input.side).map(|name| format!("As on {name}"));
        input.text = text(&input.value)
            .or(place)
            .unwrap_or_else(|| "Another input".into());
    }
    // Two picks of three edges read alike, and only their branch tells them apart.
    let texts: Vec<String> = inputs.iter().map(|input| input.text.clone()).collect();
    for input in &mut inputs {
        let alike = texts.iter().filter(|text| **text == input.text).count() > 1;
        if let Some(name) = branch(input.side).filter(|_| alike) {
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
    let used = current
        .as_ref()
        .map(|now| shown(now).unwrap_or_else(|| "Another input".into()));
    let set: Vec<String> = inputs
        .iter()
        .map(|input| {
            let who = branch(input.side).map(str::to_string);
            who.map_or_else(
                || input.text.clone(),
                |who| format!("{} on {who}", input.text),
            )
        })
        .collect();
    let what = what_happened(fields, item, &inputs);
    let other = chosen.filter(|chosen| !current.as_ref().is_some_and(|now| same(chosen, now)));
    let other = other.map(|chosen| shown(chosen).unwrap_or_else(|| "another input".into()));
    let text = match (&used, left) {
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
            label: view
                .field_name(reg, data, target)
                .unwrap_or_else(|| "Input".into()),
            inputs,
            used,
            used_input,
            chosen: chosen.cloned(),
        })),
    }
}
