//! STEP and STL files imported as new documents of a project.
//!
//! A file becomes one Part with every solid, or an Assembly for each assembly of the file and a
//! Part for each of its parts. It also imports into an open document, as a step of a Part or as
//! documents placed in an Assembly.

use assembly_module::assembly::{
    AssemblyTransaction, FileOrigin, ImportedFile, Instance, InstanceTarget,
};
use assembly_module::number::Expressions;
use assembly_module::AssemblyModule;
use modeling_module::expression::{LengthUnit, ParameterOverrides};
use modeling_module::occurrence::placement;
use modeling_module::operation::import::{
    FileFormat, FilePart, Import, Outline, OutlineContent, PlacedProduct, Scale,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::session_data::{Rollback, SessionChange};
use modeling_module::ModelingModule;
use nalgebra::{Isometry3, Matrix3, Rotation3, Translation3, UnitQuaternion};
use project::{
    Attachment, AttachmentId, ChangeBuilder, DataId, DocumentId, FolderPath, Path as DocPath,
    PathCreationError, ProjectView,
};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

pub mod replace;

/// Records in `cb` a document named after `file` in `folder`, numbered when the name is taken.
///
/// Its Import step holds `contents` of `format`, read ahead or not, and it shows lengths in
/// `length`. Returns the new document and its data.
///
/// # Errors
/// Returns [`PathCreationError`] when no document path can be made of the
/// name in `folder`.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn add_document(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    folder: &FolderPath,
    file: &Path,
    contents: Arc<Attachment>,
    format: FileFormat,
    length: LengthUnit,
) -> Result<(DocumentId, DataId), PathCreationError> {
    let name = Names::of(view).free(&stem(file));
    let attachment = cb.add_shared_attachment(contents);
    let mut doc = view.create_document::<ModelingModule>(cb, DocPath::in_folder(folder, &name)?);
    let id = doc.id;
    let mut data = doc.primary_data::<ModelingModule>();
    if let Some(units) = ModelingTransaction::start_in(length) {
        data.apply_persistent(units);
    }
    let step = import_step(Uuid::new_v4(), None, file, attachment, format);
    data.apply_persistent(step);
    Ok((id, data.into()))
}

/// Creates the step `id` importing every solid of `attachment`, a file of `format`, before the step `before`.
fn import_step(
    id: Uuid,
    before: Option<Uuid>,
    file: &Path,
    attachment: AttachmentId,
    format: FileFormat,
) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id,
        before,
        name: file_name(file),
        operation: ModelingOperation::Import(Import {
            attachment,
            file_name: file_name(file),
            placed_as_written: true,
            part: None,
            names: None,
            format,
        }),
        part_number: None,
        joins_touching: true,
        folder: None,
    })
}

/// Records in `cb` an Import step of `contents`, a file of `format`, where the history marker of the Part `part`
/// stands, which moves past it. Returns the id of the step, `None` without such a Part.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn add_step(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    part: DataId,
    file: &Path,
    contents: Arc<Attachment>,
    format: FileFormat,
) -> Option<Uuid> {
    let data = view.open_data_by_id::<ModelingModule>(part)?;
    let id = Uuid::new_v4();
    let before = data.session_data.new_step_position(data.persistent.steps());
    let attachment = cb.add_shared_attachment(contents);
    data.apply_persistent(import_step(id, before, file, attachment, format), cb);
    if data.session_data.rollback != Rollback::End {
        data.apply_session(SessionChange::SetRollback(Rollback::After(id)), cb);
    }
    Some(id)
}

/// Records in `cb` an instance of `source`, new in the same change, in the Assembly `assembly`,
/// grounded when it is the first. Returns its id, `None` without such an Assembly.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn add_instance(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    assembly: DataId,
    source: DataId,
    placement: Placement,
) -> Option<Uuid> {
    let data = view.open_data_by_id::<AssemblyModule>(assembly)?;
    let id = Uuid::new_v4();
    let instance = Instance {
        id,
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: data.persistent.next_number(source),
        placement,
        grounded: data.persistent.instances().is_empty(),
        expressions: Expressions::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    };
    data.apply_persistent(AssemblyTransaction::AddInstance(instance), cb);
    Some(id)
}

/// What importing a file as an Assembly makes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Parts, each once.
    pub parts: usize,
    /// How often the file places them.
    pub placed: usize,
    /// Assemblies, the top one included.
    pub assemblies: usize,
    /// Solids of all placed parts, which importing it as one Part makes bodies of.
    pub bodies: usize,
}

/// What importing a file as an Assembly makes, before the project changes.
#[must_use]
pub fn counts(outline: &Outline) -> Counts {
    let documents = Documents::of(outline);
    let assemblies = documents.made.iter().filter(|d| d.assembly).count();
    Counts {
        parts: documents.made.len() - assemblies,
        placed: documents.leaves(&documents.top, &|_| 1),
        assemblies: assemblies + usize::from(documents.root.is_none()),
        bodies: documents.leaves(&documents.top, &|part| {
            let product = &outline.products[part.product];
            match product.content {
                OutlineContent::Part { solids } if !product.damaged => solids,
                _ => 0,
            }
        }),
    }
}

/// The folder of the document holding `data`, `None` when no document does.
#[must_use]
pub fn folder_of(view: &ProjectView, data: DataId) -> Option<FolderPath> {
    let document = view.open_document(view.owner_of(data)?)?;
    Some(document.path().map_or(FolderPath::Root, DocPath::parent))
}

/// The folder [`add_assembly`] makes for `file` in `folder`, numbered when something lies there.
///
/// # Errors
/// Returns [`PathCreationError`] when no path can be made in `folder`.
pub fn free_folder(
    view: &ProjectView,
    folder: &FolderPath,
    file: &Path,
) -> Result<DocPath, PathCreationError> {
    let name = stem(file);
    let mut path = DocPath::in_folder(folder, &name)?;
    let mut number = 2;
    while view.path_taken(&path) {
        path = DocPath::in_folder(folder, &format!("{name} {number}"))?;
        number += 1;
    }
    Ok(path)
}

/// Records in `cb` a folder in `folder` named after `file`, a Part for each part of the file and
/// an Assembly for each assembly placing them grounded.
///
/// All of them read `contents` and show lengths in `length`. Returns the top Assembly and its data.
///
/// # Errors
/// Returns [`PathCreationError`] when no path can be made in `folder`.
///
/// # Panics
/// If a [`ChangeBuilder`] of a different project was passed.
pub fn add_assembly(
    view: &ProjectView,
    cb: &mut ChangeBuilder,
    folder: &FolderPath,
    file: &Path,
    contents: Arc<Attachment>,
    outline: &Outline,
    length: LengthUnit,
) -> Result<(DocumentId, DataId), PathCreationError> {
    let mut names = Names::of(view);
    let stem = stem(file);
    let inside = free_folder(view, folder, file)?;
    view.create_folder(cb, inside.clone())
        .expect("the path is free");
    let mut import = Importer {
        view,
        attachment: cb.add_shared_attachment(contents),
        file_name: file_name(file),
        folder: FolderPath::Path(inside),
        outline,
        length,
        documents: Documents::of(outline),
        made: HashMap::new(),
    };
    // The top Assembly takes the plain name before a part of the same name does.
    let top_name = import.documents.root.map_or_else(
        || stem.clone(),
        |root| named(&import.outline.products[root.product].name, || stem.clone()),
    );
    let top_name = names.free(&top_name);
    for index in 0..import.documents.made.len() {
        let made = import.documents.made[index].variant;
        if Some(made) != import.documents.root {
            import.add(cb, &mut names, index)?;
        }
    }
    let part = import.documents.root.map(|root| root.file_part(outline));
    let top = std::mem::take(&mut import.documents.top);
    let missing = outline.missing_files.clone();
    import.add_placing(cb, &top_name, part, missing, &top)
}

/// A product as the file scales it, which is a document of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Variant {
    product: usize,
    scale: Scale,
}

impl Variant {
    fn file_part(self, outline: &Outline) -> FilePart {
        let product = &outline.products[self.product];
        FilePart {
            product: product.name.clone(),
            nth: product.nth,
            scale: self.scale,
        }
    }
}

struct Made {
    variant: Variant,
    assembly: bool,
}

/// A placement of a document in an Assembly.
#[derive(Debug, Clone)]
struct Placed {
    name: String,
    nth: u32,
    at: Isometry3<f64>,
    variant: Variant,
}

impl Placed {
    fn origin(&self, file: Uuid) -> FileOrigin {
        FileOrigin {
            file,
            occurrence: self.name.clone(),
            nth: self.nth,
            placement: placement(&self.at),
        }
    }
}

/// The documents a file becomes. Parts without solids and assemblies of nothing else make none.
#[derive(Default)]
struct Documents {
    /// Every document but a top Assembly the file names no assembly for, each after those it places.
    made: Vec<Made>,
    /// The assembly of the file the top Assembly is, `None` when the file places several products.
    root: Option<Variant>,
    /// What the top Assembly places.
    top: Vec<Placed>,
    places: HashMap<Variant, Vec<Placed>>,
}

impl Documents {
    fn of(outline: &Outline) -> Self {
        let mut documents = Self::default();
        let top = documents.place(outline, &outline.roots, Scale::default());
        let root = match top.as_slice() {
            [only]
                if only.at == Isometry3::identity()
                    && documents.places.contains_key(&only.variant) =>
            {
                Some(only.variant)
            }
            _ => None,
        };
        documents.top = root.map_or(top, |root| documents.places[&root].clone());
        documents.root = root;
        documents
    }

    /// The placements `placed` of a product scaled by `scale`, making the documents they need.
    fn place(&mut self, outline: &Outline, placed: &[PlacedProduct], scale: Scale) -> Vec<Placed> {
        let mut same: HashMap<&str, u32> = HashMap::new();
        placed
            .iter()
            .filter_map(|place| {
                let count = same.entry(&place.name).or_default();
                let nth = *count;
                *count += 1;
                let variant = Variant {
                    product: place.product,
                    scale: Scale::new(scale.factor() * place.scale.factor()),
                };
                self.make(outline, variant).then(|| Placed {
                    name: place.name.clone(),
                    nth,
                    at: rigid(place, scale.factor()),
                    variant,
                })
            })
            .collect()
    }

    /// Whether `variant` makes a document, which is listed then.
    fn make(&mut self, outline: &Outline, variant: Variant) -> bool {
        if self.made.iter().any(|made| made.variant == variant) {
            return true;
        }
        let assembly = match &outline.products[variant.product].content {
            OutlineContent::Part { solids: 0 } => return false,
            OutlineContent::Part { .. } => false,
            OutlineContent::Assembly(placed) => {
                let inside = self.place(outline, placed, variant.scale);
                if inside.is_empty() {
                    return false;
                }
                self.places.insert(variant, inside);
                true
            }
        };
        self.made.push(Made { variant, assembly });
        true
    }

    /// The sum of `count` over the parts `placed` places, through its assemblies.
    fn leaves(&self, placed: &[Placed], count: &impl Fn(Variant) -> usize) -> usize {
        placed
            .iter()
            .map(|place| {
                self.places
                    .get(&place.variant)
                    .map_or_else(|| count(place.variant), |inner| self.leaves(inner, count))
            })
            .sum()
    }
}

/// The rigid part of `place` in an assembly scaled by `scale`.
fn rigid(place: &PlacedProduct, scale: f64) -> Isometry3<f64> {
    let [x, y, z] = place.location;
    let turn = Matrix3::new(x[0], x[1], x[2], y[0], y[1], y[2], z[0], z[1], z[2]);
    let turn = Rotation3::from_matrix_unchecked(turn);
    Isometry3::from_parts(
        Translation3::new(x[3] * scale, y[3] * scale, z[3] * scale),
        UnitQuaternion::from_rotation_matrix(&turn),
    )
}

struct Importer<'a> {
    view: &'a ProjectView,
    attachment: AttachmentId,
    file_name: String,
    folder: FolderPath,
    outline: &'a Outline,
    length: LengthUnit,
    documents: Documents,
    made: HashMap<Variant, DataId>,
}

impl Importer<'_> {
    /// Records the document listed at `index`, named after its product.
    fn add(
        &mut self,
        cb: &mut ChangeBuilder,
        names: &mut Names,
        index: usize,
    ) -> Result<(), PathCreationError> {
        let Made { variant, assembly } = self.documents.made[index];
        let nameless = || {
            let alike = self.documents.made[..=index]
                .iter()
                .filter(|made| made.assembly == assembly);
            let kind = if assembly { "Assembly" } else { "Part" };
            format!("{kind} {}", alike.count())
        };
        let mut name = named(&self.outline.products[variant.product].name, nameless);
        if variant.scale.mirrors() {
            name += " (mirrored)";
        }
        if variant.scale.resizes() {
            name += " (scaled)";
        }
        let name = names.free(&name);
        let part = variant.file_part(self.outline);
        let data = if let Some(placed) = self.documents.places.remove(&variant) {
            self.add_placing(cb, &name, Some(part), vec![], &placed)?.1
        } else {
            self.add_part(cb, &name, part)?
        };
        self.made.insert(variant, data);
        Ok(())
    }

    fn add_part(
        &self,
        cb: &mut ChangeBuilder,
        name: &str,
        part: FilePart,
    ) -> Result<DataId, PathCreationError> {
        let path = DocPath::in_folder(&self.folder, name)?;
        let mut document = self.view.create_document::<ModelingModule>(cb, path);
        let mut data = document.primary_data::<ModelingModule>();
        if let Some(units) = ModelingTransaction::start_in(self.length) {
            data.apply_persistent(units);
        }
        data.apply_persistent(ModelingTransaction::Create(Create {
            id: Uuid::new_v4(),
            before: None,
            name: self.file_name.clone(),
            operation: ModelingOperation::Import(Import {
                attachment: self.attachment,
                file_name: self.file_name.clone(),
                placed_as_written: true,
                part: Some(part),
                names: None,
                format: FileFormat::Step,
            }),
            part_number: None,
            folder: None,
            joins_touching: true,
        }));
        Ok(data.into())
    }

    /// Records an Assembly placing `placed`, whose documents are recorded already, and noting the
    /// `missing_files` of the import.
    fn add_placing(
        &self,
        cb: &mut ChangeBuilder,
        name: &str,
        part: Option<FilePart>,
        missing_files: Vec<String>,
        placed: &[Placed],
    ) -> Result<(DocumentId, DataId), PathCreationError> {
        let path = DocPath::in_folder(&self.folder, name)?;
        let mut document = self.view.create_document::<AssemblyModule>(cb, path);
        let id = document.id;
        let mut data = document.primary_data::<AssemblyModule>();
        if let Some(units) = AssemblyTransaction::start_in(self.length) {
            data.apply_persistent(units);
        }
        let file = Uuid::new_v4();
        data.apply_persistent(AssemblyTransaction::AddFile(ImportedFile {
            id: file,
            attachment: self.attachment,
            file_name: self.file_name.clone(),
            part,
            missing_files,
        }));
        let mut numbers: HashMap<Variant, u32> = HashMap::new();
        for place in placed {
            let number = numbers.entry(place.variant).or_default();
            *number += 1;
            let instance = self.instance(file, place, *number);
            data.apply_persistent(AssemblyTransaction::AddInstance(instance));
        }
        Ok((id, data.into()))
    }

    /// The instance `place` of the noted `file` makes, the `number`-th of its recorded document.
    fn instance(&self, file: Uuid, place: &Placed, number: u32) -> Instance {
        let product = &self.outline.products[place.variant.product].name;
        Instance {
            id: Uuid::new_v4(),
            source: self.made[&place.variant],
            target: InstanceTarget::Whole,
            // Without a name of its own an instance follows the name of its document.
            name: if place.name == *product {
                String::new()
            } else {
                place.name.clone()
            },
            number,
            placement: placement(&place.at),
            grounded: true,
            expressions: Expressions::default(),
            overrides: ParameterOverrides::new(),
            origin: Some(Box::new(place.origin(file))),
            flexible: None,
        }
    }
}

/// `name`, or what `nameless` gives when it is blank.
fn named(name: &str, nameless: impl FnOnce() -> String) -> String {
    let name = name.trim();
    if name.is_empty() {
        nameless()
    } else {
        name.to_owned()
    }
}

fn file_name(file: &Path) -> String {
    file.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn stem(file: &Path) -> String {
    file.file_stem()
        .map_or_else(|| "Imported".into(), |s| s.to_string_lossy().into_owned())
}

/// The names of the documents of a project.
struct Names {
    taken: HashSet<String>,
    /// The last number given to each name, so many equal names stay quick to number.
    last: HashMap<String, usize>,
}

impl Names {
    fn of(view: &ProjectView) -> Self {
        Self {
            taken: view.documents().map(|d| d.name().into_owned()).collect(),
            last: HashMap::new(),
        }
    }

    /// Takes `name`, numbered when it is taken.
    fn free(&mut self, name: &str) -> String {
        let last = self.last.entry(name.to_owned()).or_default();
        loop {
            *last += 1;
            let free = if *last == 1 {
                name.to_owned()
            } else {
                format!("{name} {last}")
            };
            if self.taken.insert(free.clone()) {
                return free;
            }
        }
    }
}
