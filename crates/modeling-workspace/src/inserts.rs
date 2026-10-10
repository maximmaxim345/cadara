//! Resolving insert steps against the other documents of a project.

use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::insert::{InsertError, Placement};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::ModelingModule;
use project::{Attachment, AttachmentId, DocumentId};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Lookup<'a> = Box<dyn Fn(DocumentId) -> Option<PersistentData> + 'a>;
type Attachments<'a> = Box<dyn Fn(AttachmentId) -> Option<Arc<Attachment>> + 'a>;

/// Builds inserted documents of one project, refusing cycles back into the
/// documents being built.
pub struct ViewInputs<'a> {
    lookup: Lookup<'a>,
    attachments: Attachments<'a>,
    building: RefCell<Vec<DocumentId>>,
    built: RefCell<BTreeMap<DocumentId, Arc<BuiltModel>>>,
    /// Stack index of the earliest document a cycle reached back to.
    cycle_from: Cell<Option<usize>>,
}

impl<'a> ViewInputs<'a> {
    pub fn new(
        root: DocumentId,
        lookup: impl Fn(DocumentId) -> Option<PersistentData> + 'a,
        attachments: impl Fn(AttachmentId) -> Option<Arc<Attachment>> + 'a,
    ) -> Self {
        Self {
            lookup: Box::new(lookup),
            attachments: Box::new(attachments),
            building: RefCell::new(vec![root]),
            built: RefCell::default(),
            cycle_from: Cell::new(None),
        }
    }

    #[must_use]
    pub fn of_view(view: &'a project::ProjectView, root: DocumentId) -> Self {
        Self::new(
            root,
            move |document| design_of(view, document).cloned(),
            move |id| view.attachment(id).cloned(),
        )
    }

    /// Inserts for building `root`, recording every document read on `view`.
    #[must_use]
    pub fn of_tracked(view: &'a project::TrackedProjectView, root: DocumentId) -> Self {
        Self::new(
            root,
            move |document| {
                let data = project::DataId::from(
                    view.open_document(document)?
                        .open_data_by_type::<ModelingModule>()
                        .next()?,
                );
                Some((*view.open_data_by_id::<ModelingModule>(data)?.persistent()).clone())
            },
            move |id| view.attachment(id).cloned(),
        )
    }
}

impl ProjectInputs for ViewInputs<'_> {
    fn attachment(&self, id: AttachmentId) -> Option<Arc<Attachment>> {
        (self.attachments)(id)
    }

    fn built(&self, document: DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        let depth = self.building.borrow().len();
        if let Some(start) = self.building.borrow().iter().position(|d| *d == document) {
            self.cycle_from
                .set(Some(self.cycle_from.get().map_or(start, |s| s.min(start))));
            return Err(InsertError::Cycle);
        }
        if let Some(built) = self.built.borrow().get(&document) {
            return Ok(Arc::clone(built));
        }
        let design = (self.lookup)(document).ok_or(InsertError::Missing)?;
        let outer = self.cycle_from.take();
        self.building.borrow_mut().push(document);
        let built = Arc::new(design.build_with(self));
        self.building.borrow_mut().pop();
        // Documents inside a cycle fail as a whole, the one closing it keeps its other steps.
        let closed_here = self.cycle_from.get() == Some(depth);
        let inner = self.cycle_from.get().filter(|start| *start < depth);
        self.cycle_from.set(match (outer, inner) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        });
        if inner.is_some() {
            return Err(InsertError::Cycle);
        }
        // What the document closing a cycle builds depends on where the walk entered the cycle.
        if !closed_here {
            self.built.borrow_mut().insert(document, Arc::clone(&built));
        }
        Ok(built)
    }
}

#[must_use]
pub fn design_of(view: &project::ProjectView, document: DocumentId) -> Option<&PersistentData> {
    let data = view
        .open_document(document)?
        .open_data_by_type::<ModelingModule>()
        .next()?
        .id;
    Some(view.open_data_by_id::<ModelingModule>(data)?.persistent)
}

fn inserted_by(design: &PersistentData) -> impl Iterator<Item = DocumentId> + '_ {
    design
        .steps()
        .iter()
        .filter_map(|step| match &step.operation {
            ModelingOperation::Insert(insert) => Some(insert.source),
            _ => None,
        })
}

/// Documents of `view` that insert `document`, directly or through others.
#[must_use]
pub fn users_of(view: &project::ProjectView, document: DocumentId) -> BTreeSet<DocumentId> {
    let inserts: Vec<(DocumentId, Vec<DocumentId>)> = view
        .documents()
        .filter_map(|d| {
            let sources = inserted_by(design_of(view, d.id)?).collect();
            Some((d.id, sources))
        })
        .collect();
    let mut users = BTreeSet::new();
    let mut pending = vec![document];
    while let Some(source) = pending.pop() {
        for (user, sources) in &inserts {
            if sources.contains(&source) && users.insert(*user) {
                pending.push(*user);
            }
        }
    }
    users.remove(&document);
    users
}

/// Gap between a new insert and the parts already in the document.
const INSERT_GAP: f64 = 10.0;

/// Where a new insert of `source` goes: the origin, or beside the parts of `scene` on +X.
#[must_use]
pub fn placement_beside(scene: &BuiltModel, source: &BuiltModel) -> Placement {
    let (Some((_, scene_max)), Some((source_min, _))) =
        (scene.shape.bounding_box(), source.shape.bounding_box())
    else {
        return Placement::default();
    };
    Placement {
        translation: [scene_max[0] + INSERT_GAP - source_min[0], 0.0, 0.0],
        rotation_deg: [0.0; 3],
    }
}
