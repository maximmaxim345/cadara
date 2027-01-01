//! Puts writes a command does not declare into its own group.
use super::{
    assembly, drawing, host, material, part, Change, DataId, Operation, ProjectView, Uuid,
};
use assembly_module::{assembly::AssemblyTransaction, AssemblyModule};
use design_tools::{
    effects::{self, Action, Allowed, State},
    BranchLibrary,
};
use drawing_module::DrawingModule;
use modeling_module::{
    expression::{LengthUnit, Parameter, Units},
    operation::{sketch::SketchChange, ModelingChange},
    persistent_data::ModelingTransaction,
    ModelingModule,
};
use project::{fixed, ModuleId};
use std::collections::BTreeMap;

pub type Extra = (&'static str, Change);

/// Tells what a command is about from everything else.
pub struct Named(String);

impl Named {
    pub fn none_of(&self, id: Uuid) -> bool {
        !self.0.contains(&id.to_string())
    }
}

/// Checks the plan as it is, then with every write that must not pass in front
/// of it and after it. Returns the kinds of writes tried.
pub fn judge(
    view: &ProjectView,
    library: BranchLibrary,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> Vec<&'static str> {
    let declared = |group: &[Change]| host::declared(view, library, op, seed, group).is_some();
    let plan = host::declared(view, library, op, seed, group);
    let plan = plan.unwrap_or_else(|| panic!("the plan of {op:?} is refused: {group:?}"));
    assert!(std::ptr::eq(plan.changes(), group));
    assert!(!declared(&[]), "{op:?} may do nothing");
    let shared = material::named_by(view, op);
    // What it makes first, a part or the library, holds nothing yet.
    let own = group.iter().find(|write| {
        matches!(write, Change::Transaction { .. }) && library.write(write).is_none()
    });
    let data = shared.or_else(|| own.map(Change::transaction_target));
    let data = data.expect("a command that names no material changes its document");
    let named = Named(format!("{op:?}"));
    // A command on the library writes nothing in the Part it names.
    let units = ModelingTransaction::SetUnits(Units::default());
    let units = shared.map(|data| Change::new_transaction::<ModelingModule>(data, units));
    let own = units.as_ref().or(own).expect("one of the two is there");
    let mut extras = elsewhere(view, data, own, group);
    extras.extend(repeated(view, library, op, seed, group));
    extras.extend(in_the_library(view, library));
    let tampered = match op {
        Operation::PartEdit { .. } | Operation::SketchEdit { .. } => {
            extras.extend(part::extras(view, data, op, &named, seed));
            let mut tampered = part::tampered(group);
            tampered.extend(material::tampered(library, group));
            tampered
        }
        Operation::AssemblyEdit { edit, .. } => {
            extras.extend(assembly::extras(view, data, edit, &named));
            assembly::tampered(view, data, edit, group)
        }
        Operation::DrawingEdit { edit, .. } => {
            extras.extend(drawing::extras(view, data, edit, &named));
            drawing::tampered(edit, group)
        }
        Operation::ChangeExtrude { .. } => unreachable!("not a command of a batch"),
    };
    let mut tried = Vec::new();
    for (what, extra) in extras {
        let mut after = group.to_vec();
        after.push(extra.clone());
        assert!(!declared(&after), "{op:?} lets {what} follow: {extra:?}");
        let mut before = vec![extra.clone()];
        before.extend_from_slice(group);
        assert!(!declared(&before), "{op:?} lets {what} go first: {extra:?}");
        // Alone, what is repeated here can be the plan itself.
        let written = format!("{extra:?}");
        let planned = group.iter().any(|change| format!("{change:?}") == written);
        assert!(
            planned || !declared(&[extra]),
            "{op:?} lets {what} stand alone"
        );
        tried.push(what);
    }
    for (what, index, change) in tampered {
        let mut group = group.to_vec();
        group[index] = change;
        assert!(!declared(&group), "{op:?} lets {what}: {:?}", group[index]);
        tried.push(what);
    }
    tried
}

trait Transaction {
    fn transaction_target(&self) -> DataId;
    fn moved_to(&self, data: DataId) -> Change;
}

impl Transaction for Change {
    fn transaction_target(&self) -> DataId {
        let Self::Transaction { id, .. } = self else {
            panic!("{self:?} is no transaction");
        };
        *id
    }

    fn moved_to(&self, data: DataId) -> Change {
        let Self::Transaction { args, .. } = self else {
            panic!("{self:?} is no transaction");
        };
        Self::Transaction {
            id: data,
            args: args.clone(),
        }
    }
}

/// Writes outside the data of the command.
fn elsewhere(view: &ProjectView, data: DataId, own: &Change, group: &[Change]) -> Vec<Extra> {
    let owner = view.owner_of(data).unwrap();
    let modeling = view.open_data_by_id::<ModelingModule>(data).is_some();
    let assemblies = view.open_data_by_type::<AssemblyModule>();
    let assemblies: Vec<_> = assemblies.map(|assembly| assembly.id).collect();
    // Also the parts modeled in the Assemblies, which no document has as its primary data.
    let others: Vec<_> = if modeling {
        let parts = view.open_data_by_type::<ModelingModule>();
        parts.map(|part| part.id).collect()
    } else if view.open_data_by_id::<AssemblyModule>(data).is_some() {
        assemblies.clone()
    } else {
        let drawings = view.open_data_by_type::<DrawingModule>();
        drawings.map(|drawing| drawing.id).collect()
    };
    let mut extras: Vec<Extra> = others
        .into_iter()
        .filter(|other| *other != data)
        .map(|other| {
            let what = if view.owner_of(other) == Some(owner) {
                "a write to a part beside it"
            } else {
                "a write to another document"
            };
            (what, own.moved_to(other))
        })
        .collect();
    if modeling {
        extras.extend(assemblies.into_iter().map(|assembly| {
            let tx = AssemblyTransaction::SetParameter(Parameter::new("smuggled", "1 mm"));
            let change = Change::new_transaction::<AssemblyModule>(assembly, tx);
            ("a write to an assembly", change)
        }));
    }
    let missing = DataId::from_uuid(Uuid::new_v4());
    extras.extend([
        ("a write to no document", own.moved_to(missing)),
        (
            "a transaction of another module",
            if modeling {
                Change::new_transaction::<AssemblyModule>(
                    data,
                    AssemblyTransaction::SetLengthUnit(LengthUnit::Inch),
                )
            } else {
                Change::new_transaction::<ModelingModule>(
                    data,
                    ModelingTransaction::SetUnits(Units::default()),
                )
            },
        ),
        ("a deleted document", Change::DeleteDocument(owner)),
        ("deleted data", Change::DeleteData(data)),
        (
            "new data",
            Change::CreateData {
                id: missing,
                module: ModuleId::from_module::<ModelingModule>(),
                owner: Some(owner),
            },
        ),
        (
            "a renamed document",
            Change::RenameDocument {
                id: owner,
                new_name: "Smuggled".into(),
            },
        ),
    ]);
    // Adding the same thing twice would replace or double it.
    let created = group.iter().filter(|change| creates(change));
    extras.extend(created.map(|change| ("a repeated create", change.clone())));
    extras
}

/// Writes to the material library, which only the commands on materials declare, and to other data
/// without a document, which nothing does.
pub const LIBRARY: &[&str] = &[
    "a new material library",
    "another material",
    "another edited material",
    "another deleted material",
    "a material in another library",
    "a new branch list",
];

fn in_the_library(view: &ProjectView, library: BranchLibrary) -> Vec<Extra> {
    use materials::{built_in_named, LibraryChange, Material, MaterialChange, MaterialsModule};
    let ensure = |id, module, purpose: &str| Change::EnsureData {
        id,
        module,
        owner: None,
        purpose: purpose.into(),
    };
    let write = |id, change| Change::new_transaction::<MaterialsModule>(id, change);
    let id = library.id();
    let steel = built_in_named("Steel").unwrap();
    let new = || LibraryChange::Add(Material::new(Uuid::new_v4(), "Smuggled"));
    let missing = DataId::from_uuid(Uuid::new_v4());
    let mut extras = vec![
        ("another material", write(id, new())),
        ("a material in another library", write(missing, new())),
        (
            "a new branch list",
            ensure(missing, fixed::BRANCHES_MODULE, fixed::BRANCH_LIST),
        ),
        (
            "another edited material",
            write(
                id,
                LibraryChange::Edit {
                    id: steel.id,
                    change: MaterialChange::SetName("Smuggled".into()),
                },
            ),
        ),
        (
            "another deleted material",
            write(id, LibraryChange::Delete(steel.id)),
        ),
    ];
    if !library.exists(view) {
        let create = ensure(id, fixed::MATERIALS_MODULE, fixed::MATERIAL_LIBRARY);
        extras.push(("a new material library", create));
    }
    extras
}

/// What the command declares once, a second time.
fn repeated(
    view: &ProjectView,
    library: BranchLibrary,
    op: &Operation,
    seed: Uuid,
    group: &[Change],
) -> Vec<Extra> {
    let effects = effects::of(view, op, seed).unwrap();
    let mut states = BTreeMap::new();
    let mut extras = Vec::new();
    for change in group {
        let Change::Transaction { id, .. } = change else {
            continue;
        };
        let shared = library.write(change).is_some();
        let mut data = effects.data.iter().chain(&effects.cleared);
        let allowed = data.find(|own| own.data == *id).map(|own| &own.allowed);
        let allowed = allowed.unwrap_or(&effects.library);
        let state = states.entry(*id).or_insert_with(|| {
            if shared {
                State::Library(library.read(view).unwrap())
            } else {
                State::open(view, *id).unwrap()
            }
        });
        let write = state.read(change).unwrap();
        state.apply(change);
        let about = |a: &&Allowed| {
            a.action == write.action && a.item == write.item && a.within == write.within
        };
        let covering: Vec<_> = allowed.iter().filter(about).collect();
        // A second create is refused for its taken ID alone.
        let once = matches!(covering[..], [only] if only.most == Some(1));
        if once && write.action != Action::Create {
            extras.push(("a repeated edit", change.clone()));
        }
    }
    extras
}

/// Whether a plan creates something that it does not only put in the place of the same relation or
/// keep in the library.
pub fn creates_new(plan: &[Change]) -> bool {
    let sketch = |change: &Change| {
        let (_, tx) = change.transaction::<ModelingModule>()?;
        match tx {
            ModelingTransaction::Edit {
                change: ModelingChange::Sketch(change),
                ..
            } => Some(change.clone()),
            _ => None,
        }
    };
    let replaced = |new: &Change| {
        matches!(sketch(new), Some(SketchChange::AddConstraint { id, .. }) if plan
            .iter()
            .any(|old| sketch(old) == Some(SketchChange::DeleteConstraint { id })))
    };
    // Beside a body it is one the library has already.
    let kept = |new: &Change| {
        let set = |change: &Change| {
            let tx = change.transaction::<ModelingModule>();
            matches!(tx, Some((_, ModelingTransaction::SetBodyMaterial(_))))
        };
        new.transaction::<materials::MaterialsModule>().is_some() && plan.iter().any(set)
    };
    plan.iter()
        .any(|change| creates(change) && !replaced(change) && !kept(change))
}

pub fn creates(change: &Change) -> bool {
    use drawing_module::DrawingTransaction as Drawing;
    use AssemblyTransaction as Assembly;
    use ModelingTransaction as Part;
    if matches!(change, Change::CreateData { .. }) {
        return true;
    }
    if let Some((_, tx)) = change.transaction::<ModelingModule>() {
        return match tx {
            Part::Create(_) | Part::Group { .. } => true,
            Part::Edit { change, .. } => matches!(
                change,
                ModelingChange::Sketch(
                    SketchChange::AddPoint { .. }
                        | SketchChange::AddEntity { .. }
                        | SketchChange::AddConstraint { .. }
                )
            ),
            _ => false,
        };
    }
    if let Some((_, tx)) = change.transaction::<materials::MaterialsModule>() {
        return matches!(tx, materials::LibraryChange::Add(_));
    }
    if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
        return matches!(
            tx,
            Assembly::AddInstance(_)
                | Assembly::AddJoint(_)
                | Assembly::AddMotionLink(_)
                | Assembly::AddExplosion(_)
                | Assembly::AddPattern(_)
                | Assembly::AddInlinePart(_)
        );
    }
    change
        .transaction::<DrawingModule>()
        .is_some_and(|(_, tx)| {
            matches!(
                tx,
                Drawing::AddSheet(_)
                    | Drawing::AddView { .. }
                    | Drawing::AddNote { .. }
                    | Drawing::AddDimension(_)
            )
        })
}
