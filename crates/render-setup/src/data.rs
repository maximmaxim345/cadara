use crate::{stored, SavedView};
use module::DataSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// The named views of one document, shared by everyone who opens the project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderSetup {
    /// Every view ever saved, the deleted ones too, which a choice in the review can bring back.
    views: Vec<NamedView>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    deleted: BTreeSet<Uuid>,
    /// The highest number a default name "View N" has taken.
    #[serde(default)]
    last_number: u32,
}

/// A view saved under a name.
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub struct NamedView {
    pub id: Uuid,
    pub name: String,
    pub content: ViewContent,
}

/// What a view shows: the camera, the shape of the view it was saved in and what shows and cuts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewContent {
    /// The camera in the convention of the compatibility promise.
    #[serde(deserialize_with = "stored::Camera::deserialize")]
    pub camera: SavedView,
    /// Vertical field of view in radians of a perspective camera.
    #[serde(
        default = "ViewContent::default_lens",
        deserialize_with = "stored::number"
    )]
    pub lens: f32,
    /// The free area at save time, which a recall shows again: x, y, width, height in logical
    /// pixels of `camera.window`, `None` for the whole of it.
    #[serde(
        default,
        deserialize_with = "stored::optional_numbers",
        skip_serializing_if = "Option::is_none"
    )]
    pub frame: Option<[f32; 4]>,
    /// Where the point the camera looks at shows: x, y in logical pixels of `camera.window`,
    /// `None` for the center of `frame`.
    #[serde(
        default,
        deserialize_with = "stored::optional_numbers",
        skip_serializing_if = "Option::is_none"
    )]
    pub aim: Option<[f32; 2]>,
    /// What shows and what cuts, in the terms of the document's kind.
    pub shown: KindView,
}

impl ViewContent {
    /// The lens of the modeling view, 35 degrees.
    #[must_use]
    pub const fn default_lens() -> f32 {
        35f32.to_radians()
    }

    /// Whether every number can be written as JSON.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.camera.is_finite()
            && self.lens.is_finite()
            && self.frame.iter().flatten().all(|n| n.is_finite())
            && self.aim.iter().flatten().all(|n| n.is_finite())
    }
}

impl Hash for ViewContent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.camera.hash(state);
        self.lens.to_bits().hash(state);
        self.frame.map(|frame| frame.map(f32::to_bits)).hash(state);
        self.aim.map(|aim| aim.map(f32::to_bits)).hash(state);
        self.shown.hash(state);
    }
}

/// The view state of a document kind, written and read only by the module of the document's
/// primary data through its [`crate::ViewKind`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KindView {
    /// The module that wrote `state`.
    pub module: Uuid,
    /// That module's version when it wrote `state`.
    pub version: u32,
    /// The module's own JSON.
    pub state: KindState,
}

/// A JSON value that hashes its text, as transaction args must hash. Object keys stay sorted,
/// so equal states hash alike.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KindState(pub serde_json::Value);

impl Hash for KindState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_string().hash(state);
    }
}

/// A change of the named views of a document.
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum RenderSetupChange {
    /// Adds `view`, `number` being the N of the default name "View N" the save took. Applying
    /// raises `last_number` to it. Leaves out a view with a number that is not finite.
    AddView { view: NamedView, number: u32 },
    /// Replaces the whole content, so two updates never mix. Does nothing when no view has this
    /// id or a number is not finite, and leaves a deleted view deleted.
    SetContent { id: Uuid, content: ViewContent },
    /// Does nothing when no view has this id or the name is empty, and leaves a deleted view
    /// deleted.
    Rename { id: Uuid, name: String },
    /// Removes the view. `last_number` stays.
    Delete(Uuid),
    /// Brings a deleted view back with `field`, as the review does when a user takes an update
    /// or a rename over the delete it competes with.
    Restore { id: Uuid, field: ViewField },
}

/// A field of a view competing writes can disagree on.
#[derive(Debug, Clone, PartialEq, Hash, Serialize, Deserialize)]
pub enum ViewField {
    Content(ViewContent),
    Name(String),
}

impl RenderSetupChange {
    /// Whether applying it to a view that exists does something: every number it holds is
    /// finite and the name it gives is not blank.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Self::AddView { view, .. } => view.content.is_finite(),
            Self::SetContent { content, .. }
            | Self::Restore {
                field: ViewField::Content(content),
                ..
            } => content.is_finite(),
            Self::Rename { name, .. }
            | Self::Restore {
                field: ViewField::Name(name),
                ..
            } => !name.trim().is_empty(),
            Self::Delete(_) => true,
        }
    }
}

impl RenderSetup {
    /// The views in the order they were saved.
    #[must_use]
    pub fn views(&self) -> Vec<&NamedView> {
        self.views
            .iter()
            .filter(|view| !self.deleted.contains(&view.id))
            .collect()
    }

    #[must_use]
    pub fn view(&self, id: Uuid) -> Option<&NamedView> {
        self.views
            .iter()
            .find(|view| view.id == id && !self.deleted.contains(&id))
    }

    /// Whether the view `id` was deleted and can be brought back.
    #[must_use]
    pub fn is_deleted(&self, id: Uuid) -> bool {
        self.deleted.contains(&id)
    }

    /// The view `id`, deleted or not.
    fn stored(&mut self, id: Uuid) -> Option<&mut NamedView> {
        self.views.iter_mut().find(|view| view.id == id)
    }

    /// Drops the deleted views for good.
    pub(crate) fn forget_deleted(&mut self) {
        let deleted = std::mem::take(&mut self.deleted);
        self.views.retain(|view| !deleted.contains(&view.id));
        // The number goes with the views, as no change writes it without one.
        if self.views.is_empty() {
            self.last_number = 0;
        }
    }

    /// The changes that make this render setup of an empty one, without deleted views.
    pub(crate) fn writes(&self) -> Vec<RenderSetupChange> {
        let add = |view: &NamedView| RenderSetupChange::AddView {
            view: view.clone(),
            number: self.last_number,
        };
        self.views.iter().map(add).collect()
    }

    /// The highest number a default name "View N" has taken.
    #[must_use]
    pub const fn last_number(&self) -> u32 {
        self.last_number
    }

    /// The number and default name the next save takes.
    #[must_use]
    pub fn next_name(&self) -> (u32, String) {
        let number = self.last_number.saturating_add(1);
        (number, format!("View {number}"))
    }

    /// The name each view shows with, in order: a name an earlier view shows with gets " (2)",
    /// " (3)" and on, so no two show alike.
    #[must_use]
    pub fn shown_names(&self) -> Vec<(Uuid, String)> {
        let mut taken: BTreeSet<String> = BTreeSet::new();
        self.views()
            .into_iter()
            .map(|view| {
                let mut name = view.name.clone();
                let mut number = 2;
                while !taken.insert(name.clone()) {
                    name = format!("{} ({number})", view.name);
                    number += 1;
                }
                (view.id, name)
            })
            .collect()
    }

    /// The view showing as `name`.
    #[must_use]
    pub fn shown_as(&self, name: &str) -> Option<&NamedView> {
        let id = self
            .shown_names()
            .into_iter()
            .find(|(_, shown)| shown == name)?
            .0;
        self.view(id)
    }

    /// The name `id` shows with.
    #[must_use]
    pub fn shown_name(&self, id: Uuid) -> Option<String> {
        self.shown_names()
            .into_iter()
            .find(|(view, _)| *view == id)
            .map(|(_, name)| name)
    }
}

impl DataSection for RenderSetup {
    type Args = RenderSetupChange;

    fn apply(&mut self, args: Self::Args) {
        let valid = args.is_valid();
        match args {
            RenderSetupChange::AddView { view, number } => {
                self.last_number = self.last_number.max(number);
                if valid && self.stored(view.id).is_none() {
                    self.views.push(view);
                }
            }
            _ if !valid => {}
            RenderSetupChange::SetContent { id, content } => {
                if let Some(view) = self.stored(id) {
                    view.content = content;
                }
            }
            RenderSetupChange::Rename { id, name } => {
                if let Some(view) = self.stored(id) {
                    view.name = name;
                }
            }
            RenderSetupChange::Delete(id) => {
                if self.stored(id).is_some() {
                    self.deleted.insert(id);
                }
            }
            RenderSetupChange::Restore { id, field } => {
                if let Some(view) = self.stored(id) {
                    match field {
                        ViewField::Content(content) => view.content = content,
                        ViewField::Name(name) => view.name = name,
                    }
                    self.deleted.remove(&id);
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            RenderSetupChange::AddView { .. } => "Save view",
            RenderSetupChange::SetContent { .. } => "Update view",
            RenderSetupChange::Rename { .. } => "Rename view",
            RenderSetupChange::Delete(_) => "Delete view",
            RenderSetupChange::Restore { .. } => "Restore view",
        }
        .into()
    }
}

/// The user, session and shared data of the render setup, which hold nothing.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoState;

impl DataSection for NoState {
    type Args = ();

    fn apply(&mut self, (): Self::Args) {}

    fn undo_history_name((): &Self::Args) -> String {
        String::new()
    }
}
