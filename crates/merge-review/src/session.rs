//! An open review of a merge.

use crate::check::{Check, Progress};
use crate::states::{document_of, Branches, States};
use crate::{brings, iso, lost, materials, places, sources, Item, Review};
use model_cache::ModelCache;
use project::{
    AcceptMergeError, ChooseError, DataId, MergeProposal, Merged, ModuleRegistry, Project,
    ProjectView, ProjectViewError, ProposeMergeError, ReviewItem,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;

/// An open review: the merge as a proposal, its three states and what it lists, with the choices
/// made so far. Dropping it cancels the merge.
///
/// The models it asked for stay in the cache, and one still building goes on, until
/// [`ModelCache::release_copies`].
///
/// Opening it, a choice and [`Session::refresh`] replay the project, so an app does them away from
/// the thread it draws on where it has another. [`Session::check`] belongs on the drawing thread. It
/// waits for a model only where the cache builds on the thread that asks.
#[derive(Debug)]
pub struct Session {
    proposal: MergeProposal,
    branches: Branches,
    result: Arc<ProjectView>,
    brings: String,
    /// What the changes alone tell, and that of folders.
    told: (Vec<Item>, Vec<Item>),
    check: Check,
    review: Review,
}

impl Session {
    /// The review of `proposal`, listing what the changes alone tell until the models are checked.
    ///
    /// # Errors
    /// Returns an error if a module the project uses is not registered.
    pub fn new(proposal: MergeProposal, reg: &ModuleRegistry) -> Result<Self, ProjectViewError> {
        let mut session = Self {
            branches: Branches::of(&proposal, reg)?,
            result: Arc::new(proposal.result().create_view(reg)?),
            proposal,
            brings: String::new(),
            told: Default::default(),
            check: Check::default(),
            review: Review::default(),
        };
        session.list(reg, None)?;
        Ok(session)
    }

    #[must_use]
    pub const fn proposal(&self) -> &MergeProposal {
        &self.proposal
    }

    /// The open branch before the merge.
    #[must_use]
    pub const fn before(&self) -> &Arc<ProjectView> {
        &self.branches.before
    }

    /// The source as the merge takes it.
    #[must_use]
    pub const fn source(&self) -> &Arc<ProjectView> {
        &self.branches.source
    }

    /// The open branch after the merge with the choices made so far.
    #[must_use]
    pub const fn result(&self) -> &Arc<ProjectView> {
        &self.result
    }

    /// What there is to look at. After a choice it keeps what the models told before until the
    /// check of the new ones is done, so its rows move once.
    #[must_use]
    pub const fn review(&self) -> &Review {
        &self.review
    }

    /// How much the merge brings, in one sentence.
    #[must_use]
    pub fn brings(&self) -> &str {
        &self.brings
    }

    /// Chooses `value` for `item`, or takes the choice back while `None`. Gives back the items
    /// this closed though they had a choice, which goes with them.
    ///
    /// # Errors
    /// Returns an error when the review lists no such item or the value can't be written, and
    /// leaves the review as it was.
    pub fn choose(
        &mut self,
        reg: &ModuleRegistry,
        item: &ReviewItem,
        value: Option<Value>,
    ) -> Result<Vec<ReviewItem>, ChooseError> {
        let dropped = self.proposal.choose(reg, item, value)?;
        let result = Arc::new(self.proposal.result().create_view(reg)?);
        let last = std::mem::replace(&mut self.result, result);
        self.list(reg, Some(&last))?;
        Ok(dropped)
    }

    /// Whether `project` still shows the open branch as this review has it.
    #[must_use]
    pub fn is_current(&self, project: &Project, reg: &ModuleRegistry) -> bool {
        self.proposal.is_current(project, reg)
    }

    /// Works the merge out again on the open branch as `project` shows it now, with the source as
    /// it was taken. Gives back the items whose choice went with them.
    ///
    /// # Errors
    /// Returns an error like [`Project::propose_merge`] and leaves the review as it was.
    pub fn refresh(
        &mut self,
        project: &Project,
        reg: &ModuleRegistry,
    ) -> Result<Vec<ReviewItem>, ProposeMergeError> {
        let dropped = self.proposal.refresh(project, reg)?;
        self.branches = Branches::of(&self.proposal, reg)?;
        self.result = Arc::new(self.proposal.result().create_view(reg)?);
        self.check.forget_open_branch();
        self.list(reg, None)?;
        Ok(dropped)
    }

    /// Writes the merge to `project`, then each choice, see [`MergeProposal::accept`], and what a
    /// choice uses, so it stays when the merge is undone. Undo of the data holding a chosen field
    /// takes the choice back, and that of `tab` where no document holds it.
    ///
    /// # Errors
    /// Returns [`AcceptMergeError::Moved`] when the open branch changed since, before
    /// [`Session::refresh`], and writes nothing then.
    pub fn accept(
        &self,
        project: &mut Project,
        reg: &ModuleRegistry,
        tab: DataId,
    ) -> Result<Merged, AcceptMergeError> {
        let from = project.log().len();
        let scope = |data| crate::undone_in(&self.result, data, tab);
        let merged = self.proposal.accept_in(project, reg, scope)?;
        materials::keep_chosen(project, &self.result, reg, from);
        Ok(merged)
    }

    /// Goes on checking the models for what fails or was repaired in the result alone, one model
    /// at a time and `first` before the others, asking `cache` for those not built yet. `true` once
    /// the last one is checked and the review lists what they told.
    ///
    /// Call it again when a build lands, and on the next frame while [`Session::checking`] tells of
    /// more, as one call looks at built models only for a few milliseconds.
    pub fn check(
        &mut self,
        reg: &ModuleRegistry,
        cache: &Arc<ModelCache>,
        first: Option<DataId>,
    ) -> bool {
        if self.checking().is_none() {
            return false;
        }
        let states = States::of(&self.proposal, &self.branches, &self.result);
        let done = self.check.go_on(&states, reg, cache, first);
        if done {
            self.arrange();
        }
        done
    }

    /// How far the check of the models got, `None` once it is done.
    #[must_use]
    pub fn checking(&self) -> Option<Progress> {
        self.check.progress()
    }

    /// The data whose result did not build, or a branch of it the result has to be compared with, so
    /// problems in it may be missing from the review.
    pub fn unbuilt(&self) -> impl Iterator<Item = DataId> + '_ {
        self.check.unbuilt()
    }

    /// Lists what the changes tell and starts the check of the models that build another way than
    /// on `last`, the result before a choice.
    fn list(
        &mut self,
        reg: &ModuleRegistry,
        last: Option<&ProjectView>,
    ) -> Result<(), ProjectViewError> {
        let states = States::of(&self.proposal, &self.branches, &self.result);
        self.told = told(&states, reg)?;
        self.check.start(&states, last);
        if last.is_none() {
            self.brings = brings::sentence(&states, reg);
        }
        self.arrange();
        Ok(())
    }

    fn arrange(&mut self) {
        let states = States::of(&self.proposal, &self.branches, &self.result);
        let (items, folders) = self.told.clone();
        // The changes tell which branch deleted what a placement shows, its model only that it is gone.
        let told = |found: &Item| {
            let placement = found.object.as_ref().and_then(|o| o.get("instance"));
            let same = |item: &Item| {
                (item.data, &item.object, &item.about) == (found.data, &found.object, &found.about)
            };
            placement.is_some() && self.told.0.iter().any(same)
        };
        let found = self.check.items().filter(|found| !told(found)).cloned();
        let items = items.into_iter().chain(found);
        self.review = Review::of(&states.views(), items.collect(), folders);
    }
}

/// The items the changes alone tell, and those of folders.
fn told(states: &States, reg: &ModuleRegistry) -> Result<(Vec<Item>, Vec<Item>), ProjectViewError> {
    let fields = states.fields();
    let proposal = states.proposal;
    let items = proposal.items().iter();
    let mut items: Vec<Item> = items
        .map(|item| crate::field_item(&fields, reg, item, proposal.chosen(item), false))
        .collect();
    let renamed = lost::renamed(states);
    let mut lost = lost::without_effect(states, reg)?;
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
    // One item stands for everything done in a deleted document.
    let gone = places::deleted(states);
    let views = states.views();
    lost.retain(|lost| {
        let document = lost.data.and_then(|data| document_of(&views, data).0);
        !gone.iter().any(|(id, _)| document == Some(*id))
    });
    items.extend(gone.into_iter().map(|(_, item)| item));
    items.extend(renamed.into_iter().map(|(item, _)| item));
    items.extend(lost);
    items.extend(sources::placements(states, reg));
    items.extend(sources::views(states, reg));
    items.extend(sources::drawn_on_deleted(states, reg));
    items.extend(iso::turned_and_added(states, reg));
    let (numbered, mut folders) = lost::reported(states, reg);
    items.extend(numbered);
    items.extend(places::documents(states));
    items.extend(materials::deleted(states, reg));
    folders.extend(places::folders(states));
    Ok((items, folders))
}
