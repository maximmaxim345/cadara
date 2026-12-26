//! Names of documents, inline parts and instances, and the inline parts that
//! read a parameter, which the shell and both workspaces show.

use assembly_module::assembly::{Assembly, Instance};
use assembly_module::build::BuiltAssembly;
use assembly_module::session::DraftItem;
use assembly_module::AssemblyModule;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::{Formulas, InnerFormulas, ParameterReads};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::{Arc, Weak};
use uuid::Uuid;

/// The assembly holding `data` as one of its own parts, and the part's name.
#[must_use]
pub fn inline_host(
    view: &project::ProjectView,
    data: project::DataId,
) -> Option<(project::DataId, String)> {
    let primary = view.open_document(view.owner_of(data)?)?.primary();
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(primary)?;
    let part = assembly
        .persistent
        .parts()
        .iter()
        .find(|p| p.data == data)?;
    Some((primary, part.name.clone()))
}

/// The name of `source`: its document's, or the inline part's.
#[must_use]
pub fn source_name(view: &ProjectView, source: DataId) -> String {
    let Some(document) = view.owner_of(source).and_then(|d| view.open_document(d)) else {
        return "Missing part".into();
    };
    inline_host(view, source).map_or_else(|| document.name().into_owned(), |(_, name)| name)
}

/// The name the instance `id` of `instances` shows: its own, else its
/// source's, numbered past the source's first placement.
#[must_use]
pub fn instance_name(view: &ProjectView, instances: &[Instance], id: Uuid) -> String {
    let Some(instance) = instances.iter().find(|i| i.id == id) else {
        return "Missing part".into();
    };
    if !instance.name.is_empty() {
        return instance.name.clone();
    }
    let name = source_name(view, instance.source);
    match instance.number {
        0 | 1 => name,
        n if name.ends_with(|c: char| c.is_ascii_digit()) => format!("{name} ({n})"),
        n => format!("{name} {n}"),
    }
}

/// The name `occurrence` shows: that of its instance in `instances`, a copy of a pattern numbered
/// after its original, as in "Bolt #2".
#[must_use]
pub fn occurrence_name(
    view: &ProjectView,
    instances: &[Instance],
    occurrence: &Occurrence,
) -> String {
    occurrence.copy.map_or_else(
        || instance_name(view, instances, occurrence.id),
        |copy| {
            let name = instance_name(view, instances, copy.instance);
            format!("{name} #{}", copy.number)
        },
    )
}

/// `a`, `a and b`, `a, b and c`.
#[must_use]
pub fn and_list(names: &[String]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

/// The names of the documents besides its own that show `data` itself, not only an assembly
/// holding it.
fn shown_in(view: &ProjectView, data: DataId) -> Vec<String> {
    let own = view.owner_of(data);
    let mut names: Vec<String> = (view.documents())
        .filter(|document| Some(document.id) != own)
        .filter(|document| view.references(document.primary()).contains(&data))
        .map(|document| document.name().into_owned())
        .collect();
    names.sort_by(|a, b| crate::ui::library::name_order(a, b));
    names
}

/// Like [`and_list`], past three names the first two and how many others follow.
#[must_use]
pub fn few_list(names: &[String]) -> String {
    match names {
        [first, second, rest @ ..] if rest.len() > 1 => {
            format!("{first}, {second} and {} others", rest.len())
        }
        _ => and_list(names),
    }
}

/// "Pattern 1 follows it and will place no copies.", `None` without patterns.
#[must_use]
pub fn emptied_sentence(patterns: &[String]) -> Option<String> {
    (!patterns.is_empty()).then(|| {
        let verb = if patterns.len() == 1 {
            "follows"
        } else {
            "follow"
        };
        format!("{} {verb} it and will place no copies.", and_list(patterns))
    })
}

/// The confirm before the inline part `part` of `assembly` goes.
///
/// It names the instances, joints, motion links and patterns that go with it, and the drawings
/// showing it. `built` is the assembly as built, if it is.
pub fn delete_part_question(
    view: &ProjectView,
    assembly: DataId,
    part: DataId,
    built: Option<&BuiltAssembly>,
) -> String {
    let name = inline_host(view, part).map_or_else(String::new, |(_, n)| n);
    let Some(host) = view.open_data_by_id::<AssemblyModule>(assembly) else {
        return format!("Delete {name}?");
    };
    let assembly = &host.persistent;
    let instances = assembly.instances();
    let placed = assembly.placements_of(part);
    let removal = assembly.removal(&placed, built);
    let joints = removal.joints.iter().chain(&removal.on_copies);
    let links = removal.links.iter();
    let links = links.filter_map(|id| assembly.motion_link(*id));
    let patterns = |ids: &[Uuid]| {
        let patterns = ids.iter().filter_map(|id| assembly.pattern(*id));
        patterns.map(|p| p.name.clone()).collect::<Vec<_>>()
    };
    let going: Vec<String> = placed
        .iter()
        .map(|id| instance_name(view, instances, *id))
        .chain(joints.filter_map(|id| Some(assembly.joint(*id)?.name.clone())))
        .chain(links.map(|link| link.name.clone()))
        .chain(patterns(&removal.patterns))
        .collect();
    let question = if going.is_empty() {
        format!("Delete {name}?")
    } else {
        let verb = if going.len() == 1 { "goes" } else { "go" };
        format!("Delete {name}? {} {verb} with it.", and_list(&going))
    };
    let question = match emptied_sentence(&patterns(&removal.emptied)) {
        Some(emptied) => format!("{question} {emptied}"),
        None => question,
    };
    let question = match shown_in(view, part).as_slice() {
        [] => question,
        [user] => format!("{question} {user} uses it."),
        users => format!("{question} {} use it.", and_list(users)),
    };
    with_draft_note(view, &[part], question)
}

/// `question` followed by "Its unfinished edit goes too." when one of the parts `data` has an
/// open draft, which goes with them.
#[must_use]
pub fn with_draft_note(view: &ProjectView, data: &[DataId], question: String) -> String {
    let drafted = data.iter().any(|data| {
        view.open_data_by_id::<ModelingModule>(*data)
            .is_some_and(|part| part.session_data.draft.is_some())
    });
    if drafted {
        format!("{question} Its unfinished edit goes too.")
    } else {
        question
    }
}

/// The inline parts of `assembly` whose steps or parameters read its parameter `name`.
#[must_use]
pub fn reading_parts(view: &ProjectView, assembly: &Assembly, name: &str) -> Vec<DataId> {
    assembly
        .parts()
        .iter()
        .map(|p| p.data)
        .filter(|data| {
            view.open_data_by_id::<ModelingModule>(*data)
                .is_some_and(|part| {
                    let own = part.persistent.parameters();
                    let draft = part.session_data.draft.as_ref().map(|d| &d.item);
                    own.iter().all(|p| p.name != name)
                        && (own.readers(name).len() > 1
                            || !part.persistent.parameter_uses(name, draft).is_empty())
                })
        })
        .collect()
}

/// The parameters of `assembly` with all that reads them: its numbers, `draft` in place of its
/// item, and its inline parts with their open drafts and as its instances override them.
#[must_use]
pub fn formulas<'a>(
    view: &'a ProjectView,
    assembly: &'a Assembly,
    draft: Option<&'a DraftItem>,
) -> Formulas<'a> {
    let mut formulas = assembly.formulas(draft);
    for part in assembly.parts() {
        let Some(data) = view.open_data_by_id::<ModelingModule>(part.data) else {
            continue;
        };
        let step = data.session_data.draft.as_ref().map(|d| &d.item);
        let inputs: Vec<_> = data.persistent.inputs(step).collect();
        let table = data.persistent.parameters();
        for instance in assembly.instances() {
            let instance = match draft {
                Some(DraftItem::Instance(drafted)) if drafted.id == instance.id => drafted,
                _ => instance,
            };
            if instance.source != part.data || instance.overrides.is_empty() {
                continue;
            }
            let mut overridden = table.clone();
            overridden.apply_overrides(&instance.overrides);
            formulas.parts.push(InnerFormulas {
                table: Cow::Owned(overridden),
                inputs: inputs.clone(),
            });
        }
        formulas.parts.push(InnerFormulas {
            table: Cow::Borrowed(table),
            inputs,
        });
    }
    formulas
}

/// How the parameters of an assembly read, worked out once per view of the project.
#[derive(Debug, Default)]
pub struct HostReads(RefCell<Option<(Weak<ProjectView>, Arc<ParameterReads>)>>);

impl HostReads {
    /// How the parameters of `assembly`, always the same one, read in `view`.
    #[must_use]
    pub fn of(&self, view: &Arc<ProjectView>, assembly: DataId) -> Option<Arc<ParameterReads>> {
        let mut kept = self.0.borrow_mut();
        if let Some((of, reads)) = &*kept {
            if std::ptr::eq(of.as_ptr(), Arc::as_ptr(view)) {
                return Some(Arc::clone(reads));
            }
        }
        let data = view.open_data_by_id::<AssemblyModule>(assembly)?;
        let draft = data.session_data.draft.as_ref().map(|d| &d.draft.item);
        let formulas = formulas(view, data.persistent, draft);
        let reads = Arc::new(formulas.reads(data.persistent.units()));
        *kept = Some((Arc::downgrade(view), Arc::clone(&reads)));
        Some(reads)
    }
}
