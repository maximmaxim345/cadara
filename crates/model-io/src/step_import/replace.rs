//! A new file for an Assembly imported from one: its parts and placements are matched with those
//! the file before gave, so what the user built on them stays.

use super::{folder_of, Documents, Importer, Names, Placed, Variant};
use assembly_module::assembly::{
    Assembly, AssemblyTransaction, FileOrigin, ImportedFile, Instance, InstanceChange,
};
use assembly_module::AssemblyModule;
use modeling_module::occurrence::{isometry, placement};
use modeling_module::operation::import::{
    FileFormat, FilePart, Outline, OutlineContent, Replacement, Revision,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{
    Attachment, AttachmentId, ChangeBuilder, DataId, DocumentId, PathCreationError, ProjectView,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use uuid::Uuid;

/// Why a file can't take the place of the one an Assembly was imported from.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("The Assembly was not imported from a file.")]
    NotImported,
    #[error("It has no assembly named \"{0}\".")]
    NoAssembly(String),
}

/// Error of [`Plan::record`].
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("No document can be made for a new part. {0}")]
    Path(#[from] PathCreationError),
}

/// What a new file does to an Assembly imported from another one, before the project changes.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// The Import steps that take their part from the new file.
    pub replaced: Vec<ReplacedStep>,
    /// Parts of the new file that get a Part of their own.
    pub new_parts: usize,
    /// Placements of the new file that get an instance.
    pub new_places: usize,
    /// What the new file no longer holds.
    pub gone: Vec<Gone>,
    /// Instances the new file places elsewhere that go there.
    pub moved: usize,
    /// Instances the new file places elsewhere that stay, since the user moved or joined them.
    pub stay: usize,
    /// Import steps the user gave a file of their own whose part has another name.
    pub kept: Vec<KeptStep>,
    assemblies: Vec<ReplacedAssembly>,
    /// The documents of the project that stand for products of the new file.
    existing: HashMap<Variant, DataId>,
}

/// An Import step that takes its part from the new file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedStep {
    pub part: DataId,
    pub step: Uuid,
    pub replacement: Replacement,
}

/// An Import step that keeps its own file unless the user has it take the new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptStep {
    pub step: ReplacedStep,
    /// The name of its Part.
    pub name: String,
}

/// What the user picked in a [`Plan`].
#[derive(Debug, Clone, Default)]
pub struct Picks {
    /// What of [`Plan::gone`] is removed.
    pub removed: HashSet<GoneItem>,
    /// The Part and step of what in [`Plan::kept`] takes the new file.
    pub taken: HashSet<(DataId, Uuid)>,
}

/// What the new file no longer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gone {
    pub what: GoneItem,
    /// The name of its document.
    pub name: String,
    /// How often the Assembly places it.
    pub placed: usize,
    /// Whether it is a Part, else an Assembly.
    pub part: bool,
    /// Why the user may miss it, `None` when nothing uses it.
    pub used: Option<Use>,
    /// The primary data of its document.
    data: DataId,
    /// The instances that go with it, each with its Assembly.
    places: Vec<(DataId, Uuid)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GoneItem {
    /// A Part or nested Assembly with its instances.
    Document(DocumentId),
    /// One instance of a document that stays.
    Instance { assembly: DataId, instance: Uuid },
}

/// What uses something the new file no longer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Use {
    /// Another document places it.
    Placed(Vec<String>),
    /// It was changed since the import.
    Changed,
    /// An instance of it was moved or joined since the import.
    MovedOrJoined,
}

/// An Assembly of the file that stays, and what changes in it.
#[derive(Debug, Clone)]
struct ReplacedAssembly {
    data: DataId,
    file: Uuid,
    part: Option<Variant>,
    instances: Vec<(Uuid, InstanceChange)>,
    new: Vec<Placed>,
}

/// A file an Assembly was imported from.
struct Before<'a> {
    outline: &'a Outline,
    documents: Documents,
    /// The products of the new file that take the place of its own.
    stays: HashMap<Variant, Variant>,
}

/// What the file of an Assembly says about it.
struct Own<'a> {
    attachment: AttachmentId,
    file: Uuid,
    before: &'a Before<'a>,
    /// The assembly of the file it is, `None` when it holds all the file places.
    part: Option<Variant>,
    places: &'a [Placed],
}

/// A document an Assembly places as its file says.
struct Found {
    data: DataId,
    /// What the files of the Assemblies placing it call it.
    parts: Vec<(AttachmentId, Variant)>,
    /// The Assemblies and instances a file placed it as.
    places: Vec<(DataId, Uuid)>,
}

/// Goes through the documents the Assemblies place as their files say.
struct Search<'a> {
    view: &'a ProjectView,
    before: &'a HashMap<AttachmentId, Before<'a>>,
    seen: HashSet<DataId>,
    /// Each after those it places.
    found: Vec<Found>,
    listed: HashMap<DataId, usize>,
}

/// Where an instance the file before placed goes in the new one.
struct Pairs {
    /// For each placement before the one that takes its place.
    after: Vec<Option<usize>>,
    /// The placements of the new file that take no other's place.
    new: Vec<usize>,
}

impl Plan {
    /// Plans replacing the file the Assembly `top` was imported from by the one `new` describes,
    /// added as `attachment`. `old` describes each of [`files_before`], since an Assembly in it may
    /// have got a file of its own.
    ///
    /// # Errors
    /// Returns [`PlanError`] when `top` was not imported or `new` lacks its assembly.
    pub fn of(
        view: &ProjectView,
        top: DataId,
        old: &HashMap<AttachmentId, Outline>,
        new: &Outline,
        attachment: AttachmentId,
    ) -> Result<Self, PlanError> {
        let after = Documents::of(new);
        let before = old.iter().map(|(id, outline)| {
            let documents = Documents::of(outline);
            let made = documents.made.iter().map(|made| made.variant);
            let stays = made
                .filter_map(|part| Some((part, after.counterpart(new, outline, part)?)))
                .collect();
            let before = Before {
                outline,
                documents,
                stays,
            };
            (*id, before)
        });
        let before: HashMap<AttachmentId, Before<'_>> = before.collect();
        let own = Own::of(view, top, &before).ok_or(PlanError::NotImported)?;
        let named = own.part.and_then(|part| own.before.stays.get(&part));
        let named = named.and_then(|part| Some((after.places.get(part)?, *part)));
        let nested = own.part.filter(|_| own.part != own.before.documents.root);
        let (new_top, new_part) = match (named, nested) {
            (Some((places, part)), _) => (places.as_slice(), Some(part)),
            (None, None) => (after.top.as_slice(), after.root),
            (None, Some(part)) => {
                let name = &own.before.outline.products[part.product].name;
                return Err(PlanError::NoAssembly(name.clone()));
            }
        };
        let found = Search::below(view, top, &before);
        let counterpart = |document: &Found| {
            let mut parts = document.parts.iter();
            parts.find_map(|(file, part)| before[file].stays.get(part).copied())
        };
        let mut plan = Self::default();
        for document in &found {
            for (file, part) in &document.parts {
                if let Some(counterpart) = before[file].stays.get(part) {
                    plan.existing.entry(*counterpart).or_insert(document.data);
                }
            }
        }
        plan.place(view, top, &own, new_top, new_part);
        let mut gone = Vec::new();
        for document in &found {
            let Some(counterpart) = counterpart(document) else {
                gone.push(document);
                continue;
            };
            if let Some(places) = after.places.get(&counterpart) {
                if let Some(own) = Own::of(view, document.data, &before) {
                    plan.place(view, document.data, &own, places, Some(counterpart));
                }
            } else {
                let parts = document.file_parts(&before);
                plan.replace_steps(
                    view,
                    document.data,
                    &parts,
                    &counterpart.file_part(new),
                    attachment,
                );
            }
        }
        let made = plan.needed(&after);
        plan.new_parts = made
            .iter()
            .filter(|variant| !after.places.contains_key(variant))
            .count();
        plan.list_gone_documents(view, &gone, &before);
        Ok(plan)
    }

    /// Plans the instances of one Assembly of the file.
    fn place(
        &mut self,
        view: &ProjectView,
        data: DataId,
        own: &Own<'_>,
        after: &[Placed],
        part: Option<Variant>,
    ) {
        let (file, before, stays) = (own.file, own.places, &own.before.stays);
        let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) else {
            return;
        };
        let assembly = &assembly.persistent;
        let tracked = tracked(assembly, before);
        // A file saved with a placement read differently since still pairs by where it placed them.
        let mut saved = before.to_vec();
        for (_, origin, index) in &tracked {
            if !same_place(&placement(&saved[*index].at), &origin.placement) {
                saved[*index].at = isometry(&origin.placement);
            }
        }
        let pairs = Pairs::of(&saved, after, stays);
        let mut instances = Vec::new();
        for (instance, origin, index) in tracked {
            let mut change = |change| instances.push((instance.id, change));
            let Some(place) = pairs.after[index].map(|index| &after[index]) else {
                change(InstanceChange::SetOrigin(None));
                if stays.contains_key(&before[index].variant) {
                    self.gone.push(Gone {
                        what: GoneItem::Instance {
                            assembly: data,
                            instance: instance.id,
                        },
                        name: view
                            .owner_of(instance.source)
                            .map_or_else(String::new, |owner| name_of(view, owner)),
                        placed: 1,
                        part: is_part(view, instance.source),
                        used: instance_use(assembly, instance),
                        data: instance.source,
                        places: vec![(data, instance.id)],
                    });
                }
                continue;
            };
            let mut new = place.origin(file);
            if same_place(&new.placement, &origin.placement) {
                // Rounding in the file is no move, nor may it make the instance look moved.
                new.placement = origin.placement;
            } else if touched(assembly, instance) {
                self.stay += 1;
            } else {
                self.moved += 1;
                change(InstanceChange::SetPlacement(new.placement));
            }
            if new != *origin {
                change(InstanceChange::SetOrigin(Some(Box::new(new))));
            }
        }
        self.new_places += pairs.new.len();
        self.assemblies.push(ReplacedAssembly {
            data,
            file,
            part,
            instances,
            new: pairs
                .new
                .iter()
                .map(|index| after[*index].clone())
                .collect(),
        });
    }

    /// Plans the Import steps of `data` bringing in what a file calls one of `parts`, which `new`
    /// takes the place of. A step the user gave a file with a part of another name keeps it.
    fn replace_steps(
        &mut self,
        view: &ProjectView,
        data: DataId,
        parts: &[FilePart],
        new: &FilePart,
        attachment: AttachmentId,
    ) {
        let Some(modeled) = view.open_data_by_id::<ModelingModule>(data) else {
            return;
        };
        for step in modeled.persistent.steps() {
            let ModelingOperation::Import(import) = &step.operation else {
                continue;
            };
            // A step for a whole file is one the user added.
            let Some(part) = &import.part else {
                continue;
            };
            if import.attachment == attachment {
                continue;
            }
            let replaced = ReplacedStep {
                part: data,
                step: step.id,
                replacement: Replacement {
                    import: import.clone(),
                    part: Some(new.clone()),
                    format: FileFormat::Step,
                },
            };
            if parts.contains(part) {
                self.replaced.push(replaced);
            } else {
                let owner = view.owner_of(data);
                self.kept.push(KeptStep {
                    step: replaced,
                    name: owner.map_or_else(String::new, |owner| name_of(view, owner)),
                });
            }
        }
    }

    /// The steps that take the new file when the user has those of `taken` do so too.
    pub fn steps<'a>(
        &'a self,
        taken: &'a HashSet<(DataId, Uuid)>,
    ) -> impl Iterator<Item = &'a ReplacedStep> {
        let kept = self.kept.iter().map(|kept| &kept.step);
        let kept = kept.filter(|step| taken.contains(&(step.part, step.step)));
        self.replaced.iter().chain(kept)
    }

    /// What of [`Self::gone`] is removed when the user checked or unchecked the items of `chosen`
    /// in that order. The others go when nothing uses them. What an Assembly places stays with it,
    /// unless the user checked it after that Assembly was kept.
    #[must_use]
    pub fn removed(&self, chosen: &[(GoneItem, bool)]) -> HashSet<GoneItem> {
        let mut choices = Choices {
            gone: self.gone.iter().map(|gone| (gone.data, gone)).collect(),
            chosen: chosen.iter().map(|(item, _)| *item).zip(1..).collect(),
            remove: chosen.iter().copied().collect(),
            kept: HashMap::new(),
        };
        let gone = self.gone.iter();
        gone.filter(|gone| choices.kept(gone).is_none())
            .map(|gone| gone.what)
            .collect()
    }

    fn list_gone_documents(
        &mut self,
        view: &ProjectView,
        gone: &[&Found],
        before: &HashMap<AttachmentId, Before<'_>>,
    ) {
        let placed = Placements::of(view);
        // An Assembly comes after what it places, so what is kept is known before what it places.
        let mut kept: HashSet<DataId> = HashSet::new();
        let mut listed = Vec::new();
        for document in gone.iter().rev() {
            let Some(owner) = view.owner_of(document.data) else {
                continue;
            };
            let used = placed
                .outside(view, document, &kept)
                .or_else(|| {
                    let parts = document.file_parts(before);
                    edited(view, document.data, &parts).then_some(Use::Changed)
                })
                .or_else(|| {
                    let mut uses = document.places.iter().filter_map(|(assembly, instance)| {
                        let assembly = view.open_data_by_id::<AssemblyModule>(*assembly)?;
                        let assembly = &assembly.persistent;
                        instance_use(assembly, assembly.instance(*instance)?)
                    });
                    uses.next()
                });
            if used.is_some() {
                kept.insert(document.data);
            }
            listed.push(Gone {
                what: GoneItem::Document(owner),
                name: name_of(view, owner),
                placed: document.places.len(),
                part: is_part(view, document.data),
                used,
                data: document.data,
                places: document.places.clone(),
            });
        }
        listed.reverse();
        listed.append(&mut self.gone);
        self.gone = listed;
    }

    /// The products of the new file, described by `documents`, that need a document of their own.
    fn needed(&self, documents: &Documents) -> HashSet<Variant> {
        let mut needed = HashSet::new();
        let mut places: Vec<&Placed> = self.assemblies.iter().flat_map(|a| &a.new).collect();
        while let Some(place) = places.pop() {
            if !self.existing.contains_key(&place.variant) && needed.insert(place.variant) {
                places.extend(documents.places.get(&place.variant).into_iter().flatten());
            }
        }
        needed
    }

    /// How many parts the new file no longer holds.
    #[must_use]
    pub fn gone_parts(&self) -> usize {
        let parts = self.gone.iter().filter(|gone| gone.part);
        parts
            .filter(|gone| matches!(gone.what, GoneItem::Document(_)))
            .count()
    }

    /// Records in `cb` the file `contents` named `name`, which `outline` describes, in place of the
    /// one `top` was imported from, with the names `revisions` found for [`Self::steps`] and as
    /// `picks` says.
    ///
    /// # Errors
    /// Returns [`RecordError`] when no document can be made for a new part.
    ///
    /// # Panics
    /// If `self` was not planned on `view`, `revisions` are not as many as the steps or a
    /// [`ChangeBuilder`] of a different project was passed.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        view: &ProjectView,
        cb: &mut ChangeBuilder,
        name: &str,
        contents: Arc<Attachment>,
        outline: &Outline,
        revisions: &[&Revision],
        picks: &Picks,
    ) -> Result<(), RecordError> {
        let steps: Vec<&ReplacedStep> = self.steps(&picks.taken).collect();
        assert_eq!(steps.len(), revisions.len(), "a revision for each part");
        let removed = &picks.removed;
        let top = self.assemblies.first().expect("a plan holds its Assembly");
        let attachment = cb.add_shared_attachment(contents);
        let gone = || self.gone.iter().filter(|gone| removed.contains(&gone.what));
        let dropped: HashSet<(DataId, Uuid)> = gone()
            .flat_map(|gone| gone.places.iter().copied())
            .collect();
        let deleted: Vec<DocumentId> = gone()
            .filter_map(|gone| match gone.what {
                GoneItem::Document(document) => Some(document),
                GoneItem::Instance { .. } => None,
            })
            .collect();

        let open = |assembly| {
            view.open_data_by_id::<AssemblyModule>(assembly)
                .expect("the plan was made on this view")
        };
        let mut import = Importer {
            view,
            attachment,
            file_name: name.to_owned(),
            folder: folder_of(view, top.data).unwrap_or(project::FolderPath::Root),
            outline,
            // New documents show lengths like the Assembly they come into.
            length: open(top.data).persistent.units().length,
            documents: Documents::of(outline),
            made: self.existing.clone(),
        };
        let mut missing_files = outline.missing_files.clone();
        for assembly in &self.assemblies {
            let file = ImportedFile {
                id: assembly.file,
                attachment,
                file_name: name.to_owned(),
                part: assembly.part.map(|part| part.file_part(outline)),
                // The Assembly the file is replaced for tells them, as in an import.
                missing_files: std::mem::take(&mut missing_files),
            };
            let data = open(assembly.data);
            data.apply_persistent(AssemblyTransaction::ReplaceFile(file), cb);
        }
        for (replaced, revision) in steps.into_iter().zip(revisions) {
            let data = view
                .open_data_by_id::<ModelingModule>(replaced.part)
                .expect("the plan was made on this view");
            let replacement = replaced.replacement.clone();
            replacement.record(&data, cb, replaced.step, name, attachment, revision);
        }

        let needed = self.needed(&import.documents);
        let mut names = Names::of(view);
        for index in 0..import.documents.made.len() {
            if needed.contains(&import.documents.made[index].variant) {
                import.add(cb, &mut names, index)?;
            }
        }
        for assembly in &self.assemblies {
            let data = open(assembly.data);
            for (id, change) in &assembly.instances {
                if !dropped.contains(&(assembly.data, *id)) {
                    let (id, change) = (*id, change.clone());
                    data.apply_persistent(AssemblyTransaction::EditInstance { id, change }, cb);
                }
            }
            let mut numbers: HashMap<DataId, u32> = HashMap::new();
            for place in &assembly.new {
                let source = import.made[&place.variant];
                let number = numbers
                    .entry(source)
                    .or_insert_with(|| data.persistent.next_number(source));
                let instance = import.instance(assembly.file, place, *number);
                *number = number.saturating_add(1);
                data.apply_persistent(AssemblyTransaction::AddInstance(instance), cb);
            }
        }
        for (assembly, instance) in dropped {
            let owner = view.owner_of(assembly);
            if !owner.is_some_and(|owner| deleted.contains(&owner)) {
                open(assembly).apply_persistent(AssemblyTransaction::RemoveInstance(instance), cb);
            }
        }
        for document in deleted {
            if let Some(document) = view.open_document(document) {
                document.delete(cb);
            }
        }
        Ok(())
    }
}

/// Works out what of [`Plan::gone`] stays.
struct Choices<'a> {
    /// The documents that are gone, by their data.
    gone: HashMap<DataId, &'a Gone>,
    /// When the user last checked or unchecked an item, counted from 1.
    chosen: HashMap<GoneItem, usize>,
    remove: HashMap<GoneItem, bool>,
    kept: HashMap<GoneItem, Option<usize>>,
}

impl Choices<'_> {
    /// Since which choice `gone` stays, 0 for one that stays by itself, `None` when it goes.
    fn kept(&mut self, gone: &Gone) -> Option<usize> {
        if let Some(kept) = self.kept.get(&gone.what) {
            return *kept;
        }
        let with = gone
            .places
            .iter()
            .filter_map(|(by, _)| self.gone.get(by).copied())
            .filter(|by| by.data != gone.data)
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|by| self.kept(by))
            .max();
        let at = self.chosen.get(&gone.what).copied().unwrap_or_default();
        let kept = match self.remove.get(&gone.what) {
            Some(true) => with.filter(|with| *with > at),
            Some(false) => Some(at.max(with.unwrap_or_default())),
            None => with.or_else(|| gone.used.is_some().then_some(0)),
        };
        self.kept.insert(gone.what, kept);
        kept
    }
}

impl Documents {
    /// The product `part` names, while it makes a document.
    fn find(&self, outline: &Outline, part: &FilePart) -> Option<Variant> {
        let mut made = self.made.iter().map(|made| made.variant);
        made.find(|variant| {
            let product = &outline.products[variant.product];
            (&product.name, product.nth, variant.scale) == (&part.product, part.nth, part.scale)
        })
    }

    /// What of this file, described by `outline`, takes the place of `part` of the file `old`
    /// describes: the part or assembly of the same name and scale.
    fn counterpart(&self, outline: &Outline, old: &Outline, part: Variant) -> Option<Variant> {
        let assembly = |outline: &Outline, variant: Variant| {
            matches!(
                outline.products[variant.product].content,
                OutlineContent::Assembly(_)
            )
        };
        self.find(outline, &part.file_part(old))
            .filter(|found| assembly(outline, *found) == assembly(old, part))
    }
}

impl<'a> Own<'a> {
    /// `None` when `data` is no Assembly imported from one of `before`.
    fn of(
        view: &ProjectView,
        data: DataId,
        before: &'a HashMap<AttachmentId, Before<'a>>,
    ) -> Option<Self> {
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
        let file = assembly.persistent.files().first()?;
        let before = before.get(&file.attachment)?;
        let documents = &before.documents;
        let part = match &file.part {
            None => None,
            Some(part) => Some(documents.find(before.outline, part)?),
        };
        let places = match part.filter(|_| part != documents.root) {
            None => &documents.top,
            Some(part) => documents.places.get(&part)?,
        };
        Some(Self {
            attachment: file.attachment,
            file: file.id,
            before,
            part,
            places,
        })
    }
}

impl<'a> Search<'a> {
    /// What the Assembly `top` and those below it place.
    fn below(
        view: &'a ProjectView,
        top: DataId,
        before: &'a HashMap<AttachmentId, Before<'a>>,
    ) -> Vec<Found> {
        let mut search = Self {
            view,
            before,
            seen: HashSet::new(),
            found: Vec::new(),
            listed: HashMap::new(),
        };
        search.visit(top);
        search.found
    }

    fn visit(&mut self, data: DataId) {
        if !self.seen.insert(data) {
            return;
        }
        let assembly = self.view.open_data_by_id::<AssemblyModule>(data);
        let own = Own::of(self.view, data, self.before);
        let (Some(assembly), Some(own)) = (assembly, own) else {
            return;
        };
        for (instance, _, index) in tracked(assembly.persistent, own.places) {
            self.visit(instance.source);
            let found = &mut self.found;
            let at = *self.listed.entry(instance.source).or_insert_with(|| {
                found.push(Found {
                    data: instance.source,
                    parts: Vec::new(),
                    places: Vec::new(),
                });
                found.len() - 1
            });
            let part = (own.attachment, own.places[index].variant);
            if !self.found[at].parts.contains(&part) {
                self.found[at].parts.push(part);
            }
            self.found[at].places.push((data, instance.id));
        }
    }
}

impl Found {
    fn file_parts(&self, before: &HashMap<AttachmentId, Before<'_>>) -> Vec<FilePart> {
        let parts = self.parts.iter();
        parts
            .map(|(file, part)| part.file_part(before[file].outline))
            .collect()
    }
}

/// The files the Assembly `top` and those it places as their files say were imported from, that
/// of `top` first, each with the document that has it. [`Plan::of`] needs all of them.
#[must_use]
pub fn files_before(view: &ProjectView, top: DataId) -> Vec<(AttachmentId, DataId)> {
    let mut files: Vec<(AttachmentId, DataId)> = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = VecDeque::from([top]);
    while let Some(data) = pending.pop_front() {
        let assembly = view
            .open_data_by_id::<AssemblyModule>(data)
            .filter(|_| seen.insert(data));
        let Some(assembly) = assembly else {
            continue;
        };
        let Some(file) = assembly.persistent.files().first() else {
            continue;
        };
        if files.iter().all(|(listed, _)| *listed != file.attachment) {
            files.push((file.attachment, data));
        }
        let instances = assembly.persistent.instances().iter();
        let placed = instances.filter(|instance| instance.origin.is_some());
        pending.extend(placed.map(|instance| instance.source));
    }
    files
}

/// The instances of `assembly` a file placed as `placed` says, with the index there.
fn tracked<'a>(
    assembly: &'a Assembly,
    placed: &[Placed],
) -> Vec<(&'a Instance, &'a FileOrigin, usize)> {
    let by_name: HashMap<(&str, u32), usize> = placed
        .iter()
        .enumerate()
        .map(|(index, place)| ((place.name.as_str(), place.nth), index))
        .collect();
    let instances = assembly.instances().iter();
    instances
        .filter_map(|instance| {
            let origin = instance.origin.as_deref()?;
            let index = by_name.get(&(origin.occurrence.as_str(), origin.nth))?;
            Some((instance, origin, *index))
        })
        .collect()
}

/// Whether a placement of the new file may take the place of one before.
type Same<'a> = dyn Fn(&Placed, &Placed) -> bool + 'a;

impl Pairs {
    /// Pairs placements of the same part: those in the same place, then those of the same name in
    /// the order the files list them.
    fn of(before: &[Placed], after: &[Placed], stays: &HashMap<Variant, Variant>) -> Self {
        let mut pairs = Self {
            after: vec![None; before.len()],
            new: Vec::new(),
        };
        let mut free = vec![true; after.len()];
        let mut by_part: HashMap<Variant, Vec<usize>> = HashMap::new();
        for (index, place) in after.iter().enumerate() {
            by_part.entry(place.variant).or_default().push(index);
        }
        let lies = |a: &Placed, b: &Placed| same_place(&placement(&a.at), &placement(&b.at));
        let same: [&Same; 4] = [
            // Several of one name can lie in one place, at the origin where the file is damaged.
            &|a, b| a.name == b.name && a.nth == b.nth && lies(a, b),
            &|a, b| a.name == b.name && lies(a, b),
            &lies,
            &|a, b| a.name == b.name,
        ];
        for same in same {
            for (index, place) in before.iter().enumerate() {
                let candidates = stays.get(&place.variant).and_then(|v| by_part.get(v));
                let Some(candidates) = candidates.filter(|_| pairs.after[index].is_none()) else {
                    continue;
                };
                let mut open = candidates.iter().copied().filter(|index| free[*index]);
                if let Some(pair) = open.find(|index| same(place, &after[*index])) {
                    free[pair] = false;
                    pairs.after[index] = Some(pair);
                }
            }
        }
        pairs.new = (0..after.len()).filter(|index| free[*index]).collect();
        pairs
    }
}

/// Every placement of a document in an Assembly of the project.
struct Placements(HashMap<DataId, Vec<(DataId, Uuid)>>);

impl Placements {
    fn of(view: &ProjectView) -> Self {
        let mut placed: HashMap<DataId, Vec<(DataId, Uuid)>> = HashMap::new();
        for document in view.documents() {
            for assembly in document.open_data_by_type::<AssemblyModule>() {
                for instance in assembly.persistent.instances() {
                    let at = (assembly.id, instance.id);
                    placed.entry(instance.source).or_default().push(at);
                }
            }
        }
        Self(placed)
    }

    /// The documents that place `document` other than the file did, or that stay in the project as
    /// one of `kept` does.
    fn outside(&self, view: &ProjectView, document: &Found, kept: &HashSet<DataId>) -> Option<Use> {
        let places = self.0.get(&document.data).into_iter().flatten();
        let mut users: Vec<String> = places
            .filter(|place| !document.places.contains(place) || kept.contains(&place.0))
            .filter_map(|(assembly, _)| Some(name_of(view, view.owner_of(*assembly)?)))
            .collect();
        users.sort();
        users.dedup();
        (!users.is_empty()).then_some(Use::Placed(users))
    }
}

/// Whether the user changed the document holding `data` since what files call `parts` became it.
fn edited(view: &ProjectView, data: DataId, parts: &[FilePart]) -> bool {
    if let Some(modeled) = view.open_data_by_id::<ModelingModule>(data) {
        let modeled = &modeled.persistent;
        let imported = matches!(modeled.steps(), [step] if matches!(
            &step.operation,
            ModelingOperation::Import(import) if import.part.as_ref().is_some_and(|part| parts.contains(part))
        ));
        return !imported || modeled.names_bodies() || !modeled.parameters().is_empty();
    }
    view.open_data_by_id::<AssemblyModule>(data)
        .is_some_and(|assembly| {
            let assembly = &assembly.persistent;
            let mut instances = assembly.instances().iter();
            !assembly.joints().is_empty()
                || !assembly.parts().is_empty()
                || !assembly.parameters().is_empty()
                || instances.any(|i| i.origin.is_none() || instance_use(assembly, i).is_some())
        })
}

/// Whether the user moved or joined `instance`, which then stays where it is.
fn touched(assembly: &Assembly, instance: &Instance) -> bool {
    let origin = instance.origin.as_ref();
    let moved = origin.is_none_or(|origin| !same_place(&origin.placement, &instance.placement));
    moved
        || !instance.expressions.is_empty()
        || assembly
            .joints()
            .iter()
            .any(|joint| joint.uses(instance.id))
}

fn instance_use(assembly: &Assembly, instance: &Instance) -> Option<Use> {
    let origin = instance.origin.as_ref();
    let named = !instance.name.is_empty()
        && origin.is_some_and(|origin| origin.occurrence != instance.name);
    if touched(assembly, instance) {
        Some(Use::MovedOrJoined)
    } else {
        (named || !instance.overrides.is_empty()).then_some(Use::Changed)
    }
}

/// Whether two placements differ by rounding alone.
fn same_place(a: &Placement, b: &Placement) -> bool {
    /// In mm, and for the turn the length a rotation moves the ends of the axes by.
    const NEAR: f64 = 1e-6;
    let (a, b) = (isometry(a), isometry(b));
    let turned =
        a.rotation.to_rotation_matrix().into_inner() - b.rotation.to_rotation_matrix().into_inner();
    (a.translation.vector - b.translation.vector).norm() <= NEAR && turned.norm() <= NEAR
}

fn is_part(view: &ProjectView, data: DataId) -> bool {
    view.open_data_by_id::<ModelingModule>(data).is_some()
}

fn name_of(view: &ProjectView, document: DocumentId) -> String {
    let document = view.open_document(document);
    document.map_or_else(String::new, |document| document.name().into_owned())
}
