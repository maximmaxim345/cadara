//! Names of documents, inline parts and instances, and the inline parts that
//! read a parameter, which the shell and both workspaces show.

use assembly_module::assembly::{Assembly, Instance};
use assembly_module::AssemblyModule;
use modeling_module::number::Unit;
use modeling_module::occurrence::Occurrence;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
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

/// The confirm before the inline part `part` of `assembly` goes, naming the instances, joints and patterns that go with it.
pub fn delete_part_question(view: &ProjectView, assembly: DataId, part: DataId) -> String {
    let name = inline_host(view, part).map_or_else(String::new, |(_, n)| n);
    let Some(host) = view.open_data_by_id::<AssemblyModule>(assembly) else {
        return format!("Delete {name}?");
    };
    let instances = host.persistent.instances();
    let placed: Vec<Uuid> = instances
        .iter()
        .filter(|i| i.source == part)
        .map(|i| i.id)
        .collect();
    let going: Vec<String> = placed
        .iter()
        .map(|id| instance_name(view, instances, *id))
        .chain(
            host.persistent
                .joints()
                .iter()
                .filter(|j| placed.iter().any(|id| j.uses(*id)))
                .map(|j| j.name.clone()),
        )
        .chain(
            host.persistent
                .patterns_going_with(&placed)
                .into_iter()
                .filter_map(|id| Some(host.persistent.pattern(id)?.name.clone())),
        )
        .collect();
    let question = if going.is_empty() {
        format!("Delete {name}?")
    } else {
        let verb = if going.len() == 1 { "goes" } else { "go" };
        format!("Delete {name}? {} {verb} with it.", and_list(&going))
    };
    with_draft_note(view, &[part], question)
}

/// `question` followed by the comments on other parts that `documents` hold and that go with them,
/// like "Also deletes 2 comments on Bracket.", and whether other comments there count anew then.
#[must_use]
pub fn with_comments_note(
    view: &ProjectView,
    documents: &[project::DocumentId],
    question: String,
) -> String {
    let lost = annotations::lost_with(view, documents);
    let left = lost.iter().any(|(data, _)| {
        annotations::threads_about(view, *data).iter().any(|left| {
            let owner = view.owner_of(left.saved_in);
            owner.is_none_or(|owner| !documents.contains(&owner))
        })
    });
    let mut lost: Vec<_> = lost
        .into_iter()
        .map(|(data, count)| (source_name(view, data), count))
        .collect();
    lost.sort();
    let lost: Vec<String> = lost
        .into_iter()
        .map(|(name, count)| {
            let plural = if count == 1 { "" } else { "s" };
            format!("{count} comment{plural} on {name}")
        })
        .collect();
    if lost.is_empty() {
        question
    } else {
        let renumbered = if left {
            " Later ones get new numbers."
        } else {
            ""
        };
        format!("{question} Also deletes {}.{renumbered}", and_list(&lost))
    }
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

/// The units of the numbers of `assembly` and of its inline parts that read its parameter `name`.
#[must_use]
pub fn parameter_units(view: &ProjectView, assembly: &Assembly, name: &str) -> Vec<Unit> {
    let mut units = assembly.parameter_units(name);
    for data in reading_parts(view, assembly, name) {
        let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
            continue;
        };
        let draft = part.session_data.draft.as_ref().map(|d| &d.item);
        for unit in part.persistent.parameter_units(name, draft) {
            if !units.contains(&unit) {
                units.push(unit);
            }
        }
    }
    units
}
