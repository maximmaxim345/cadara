//! What the shell and both workspaces say of documents, inline parts and instances.

use assembly_module::assembly::{Assembly, Instance};
use assembly_module::AssemblyModule;
use modeling_module::number::Unit;
use modeling_module::occurrence::Occurrence;
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use uuid::Uuid;

pub use assembly_module::names::{inline_host, instance_name, source_name};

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
