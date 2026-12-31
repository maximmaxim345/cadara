//! `Replace file…` of an Assembly imported from a file: the new file is compared with every part
//! of the Assembly away from the drawing thread, and the dialog says what stays, changes, comes and
//! goes before Accept writes anything.

use crate::step_dialog::{counted, Asks, StepImport, StepImportMessage};
use crate::step_import::StepTarget;
use crate::{App, Message};
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use model_io::step_import::replace::{files_before, Gone, GoneItem, Picks, Plan, PlanError, Use};
use modeling_module::operation::import::{not_compared, Outline, Replacement, Revision};
use modeling_module::step_error::ImportError;
use project::{AttachmentId, DataId, DocumentId, ProjectView};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;
use workspace_kit::documents::{and_list, instance_name};
use workspace_kit::step_file::{Comparing, Reading, StepFile};
use workspace_kit::ui::numbers::file_size;

/// Height a list of what stays or goes scrolls past.
const LIST_HEIGHT: f32 = 180.0;

/// What a new file does to the Assembly holding `data`.
pub struct FileReplace {
    data: DataId,
    /// The files the Assembly and those in it were imported from.
    before: HashMap<AttachmentId, Outline>,
    unread: HashMap<AttachmentId, Unread>,
    /// The plan and the view it was made on.
    plan: Option<(Arc<ProjectView>, Result<Plan, PlanError>)>,
    compared: HashMap<Replacement, Result<Revision, String>>,
    comparing: Option<(Vec<Replacement>, Comparing)>,
    /// What the user checked for removal or kept, the latest last.
    chosen: Vec<(GoneItem, bool)>,
    /// What goes with Accept.
    removed: HashSet<GoneItem>,
    /// The Parts and steps with a file of their own that take the new one after all.
    taken: HashSet<(DataId, Uuid)>,
}

/// A file an Assembly was imported from that is not read yet, or why it can't be.
enum Unread {
    Reading(Reading),
    Failed(String),
}

/// Whether `data` is an Assembly imported from a file.
pub fn is_imported(view: &ProjectView, data: DataId) -> bool {
    view.open_data_by_id::<AssemblyModule>(data)
        .is_some_and(|assembly| !assembly.persistent.files().is_empty())
}

/// Says that the file the Assembly holding `data` was imported from can't be read because of `why`.
fn unreadable(view: &ProjectView, data: DataId, why: &str) -> String {
    let owner = view.owner_of(data).and_then(|id| view.open_document(id));
    let name = owner.map_or_else(String::new, |document| document.name().into_owned());
    format!("The file {name} has can't be read. {why}")
}

impl FileReplace {
    /// Follows `view` and takes what a thread or worker finished for the new `file`.
    fn poll(&mut self, view: &Arc<ProjectView>, cache: &Arc<ModelCache>, file: &StepFile) {
        let planned = self.plan.as_ref().map(|(on, _)| on);
        if !planned.is_some_and(|on| Arc::ptr_eq(on, view)) {
            self.plan = None;
            if !self.read_before(view, cache) {
                return;
            }
            let new = file.contents.id();
            let plan = Plan::of(view, self.data, &self.before, &file.outline, new);
            self.plan = Some((Arc::clone(view), plan));
            self.work_out_removed();
        }
        if let Some((replacements, comparing)) = &self.comparing {
            let Some(outcomes) = comparing.take_outcome() else {
                return;
            };
            let outcomes = replacements.iter().cloned().zip(outcomes);
            self.compared.extend(outcomes);
            self.comparing = None;
        }
        let waiting: Vec<Replacement> = self
            .plan()
            .into_iter()
            .flat_map(|plan| plan.steps(&self.taken))
            .map(|replaced| &replaced.replacement)
            .filter(|replacement| !self.compared.contains_key(*replacement))
            .cloned()
            .collect();
        if !waiting.is_empty() {
            let (view, contents) = (Arc::clone(view), Arc::clone(&file.contents));
            let comparing = Comparing::start(cache, view, waiting.clone(), contents);
            self.comparing = Some((waiting, comparing));
        }
    }

    /// Whether the files a plan on `view` needs are read, reading those that are not.
    fn read_before(&mut self, view: &Arc<ProjectView>, cache: &Arc<ModelCache>) -> bool {
        let files = files_before(view, self.data);
        let needed = |id: &AttachmentId| files.iter().any(|(file, _)| file == id);
        self.unread.retain(|id, _| needed(id));
        self.before.retain(|id, _| needed(id));
        for (id, owner) in &files {
            if self.before.contains_key(id) {
                continue;
            }
            let unread = self.unread.entry(*id).or_insert_with(|| {
                view.attachment(*id).map_or_else(
                    || Unread::Failed(unreadable(view, *owner, "It is not on this computer yet.")),
                    |file| Unread::Reading(Reading::again(Arc::clone(cache), Arc::clone(file))),
                )
            });
            let outcome = match unread {
                Unread::Reading(reading) => reading.take_outcome(),
                Unread::Failed(_) => None,
            };
            match outcome {
                None => {}
                Some(Ok(read)) => {
                    self.unread.remove(id);
                    self.before.insert(*id, read.outline);
                }
                Some(Err(e)) => *unread = Unread::Failed(unreadable(view, *owner, &e)),
            }
        }
        self.unread.is_empty()
    }

    fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()?.1.as_ref().ok()
    }

    /// The names found for each replaced part, `None` while one is not compared or can't be.
    fn revisions(&self) -> Option<Vec<&Revision>> {
        let replaced = self.plan()?.steps(&self.taken);
        replaced
            .map(|replaced| self.compared.get(&replaced.replacement)?.as_ref().ok())
            .collect()
    }

    pub fn ready(&self) -> bool {
        self.revisions().is_some() && !self.leaves_nothing()
    }

    /// Whether every part of the Assembly would lose its shape.
    fn leaves_nothing(&self) -> bool {
        let new_parts = self.plan().map_or(0, |plan| plan.new_parts);
        let revisions = self.revisions().unwrap_or_default();
        new_parts == 0
            && !revisions.is_empty()
            && revisions.iter().all(|revision| revision.faces.after == 0)
    }

    /// Notes whether `item` is removed.
    pub fn choose(&mut self, item: GoneItem, remove: bool) {
        self.chosen.retain(|(chosen, _)| *chosen != item);
        self.chosen.push((item, remove));
        self.work_out_removed();
    }

    fn work_out_removed(&mut self) {
        let plan = self.plan();
        self.removed = plan.map_or_else(HashSet::new, |plan| plan.removed(&self.chosen));
    }

    /// Notes whether a step with a file of its own takes the new one.
    pub fn take(&mut self, step: (DataId, Uuid), take: bool) {
        if take {
            self.taken.insert(step);
        } else {
            self.taken.remove(&step);
        }
    }

    /// What keeps the file from being used.
    fn failure(&self) -> Option<String> {
        let failed = self.unread.values().find_map(|unread| match unread {
            Unread::Failed(e) => Some(e.clone()),
            Unread::Reading(_) => None,
        });
        if failed.is_some() {
            return failed;
        }
        if let Some((_, Err(e))) = &self.plan {
            return Some(e.to_string());
        }
        let replaced = self.plan()?.steps(&self.taken);
        let failed = replaced
            .filter_map(|replaced| self.compared.get(&replaced.replacement))
            .find_map(|compared| compared.as_ref().err().cloned());
        failed.or_else(|| {
            self.leaves_nothing()
                .then(|| ImportError::Numbers.to_string())
        })
    }

    /// What Accept will do with the new file `outline` describes, such as
    /// `11 parts unchanged, 2 changed, 1 new, 1 gone`.
    fn told(&self, outline: &Outline) -> Vec<String> {
        let Some(plan) = self.plan() else {
            return if self.failure().is_none() {
                vec!["Comparing\u{2026}".into()]
            } else {
                Vec::new()
            };
        };
        if self.comparing.is_some() {
            let parts = counted(plan.steps(&self.taken).count(), "part", "parts");
            return vec![format!("Comparing {parts}\u{2026}")];
        }
        let Some(revisions) = self.revisions() else {
            return Vec::new();
        };
        let unchanged = revisions.iter().filter(|r| r.faces.unchanged()).count();
        let parts = [
            (unchanged, "unchanged"),
            (revisions.len() - unchanged, "changed"),
            (plan.new_parts, "new"),
            (plan.gone_parts(), "gone"),
        ];
        let mut lines = vec![listed(parts, "part")];
        let instances = plan
            .gone
            .iter()
            .filter(|gone| matches!(gone.what, GoneItem::Instance { .. }));
        let places = [
            (plan.new_places, "new"),
            (plan.moved, "moved"),
            (instances.count(), "gone"),
        ];
        if places.iter().any(|(count, _)| *count > 0) {
            lines.push(listed(places, "placement"));
        }
        if plan.stay > 0 {
            lines.push(format!(
                "{} you moved or joined {} here.",
                counted(plan.stay, "part", "parts"),
                if plan.stay == 1 { "stays" } else { "stay" }
            ));
        }
        lines.extend(outline.warnings());
        let damaged = revisions.iter().flat_map(|revision| &revision.not_compared);
        let damaged: BTreeSet<&String> = damaged.collect();
        let damaged: Vec<String> = damaged.into_iter().cloned().collect();
        lines.extend(not_compared(&damaged));
        lines
    }
}

/// `counts` with the word of each, the first one also naming what is counted, like
/// `2 placements new, 1 gone`. Those of 0 are left out.
fn listed<const N: usize>(counts: [(usize, &str); N], what: &str) -> String {
    let mut words = Vec::new();
    for (count, word) in counts {
        if count == 0 {
            continue;
        }
        let what = match (words.is_empty(), count) {
            (false, _) => String::new(),
            (true, 1) => format!(" {what}"),
            (true, _) => format!(" {what}s"),
        };
        words.push(format!("{count}{what} {word}"));
    }
    words.join(", ")
}

impl App {
    /// Asks whether `file` takes the place of the one its Assembly was imported from.
    pub(crate) fn ask_file_replace(&mut self, target: StepTarget, file: StepFile) {
        let Some(data) = target.place.data() else {
            return;
        };
        let view = self.project_view_of(&target.project);
        if !view.is_some_and(|view| is_imported(view, data)) {
            self.report_file_error(format!(
                "{} was not used, its Assembly was deleted.",
                target.file_name()
            ));
            return;
        }
        let replace = FileReplace {
            data,
            before: HashMap::new(),
            unread: HashMap::new(),
            plan: None,
            compared: HashMap::new(),
            comparing: None,
            chosen: Vec::new(),
            removed: HashSet::new(),
            taken: HashSet::new(),
        };
        self.ask_step_import(StepImport {
            id: Uuid::new_v4(),
            target,
            file,
            asks: Asks::Replace(Box::new(replace)),
        });
    }

    /// Follows the projects of the new files that wait, and takes what was compared.
    pub(crate) fn poll_file_replaces(&mut self) {
        for index in 0..self.step_imports.len() {
            let path = &self.step_imports[index].target.project;
            let view = self.project_view_of(path).map(Arc::clone);
            let cache = self.model_cache_of(path).map(Arc::clone);
            let import = &mut self.step_imports[index];
            if let (Asks::Replace(replace), Some(view), Some(cache)) =
                (&mut import.asks, view, cache)
            {
                replace.poll(&view, &cache, &import.file);
            }
        }
    }

    /// Writes the new `file` as one entry of the undo history of its Assembly.
    pub(crate) fn replace_file(
        &mut self,
        target: &StepTarget,
        file: StepFile,
        replace: &FileReplace,
    ) {
        let (Some(plan), Some(revisions)) = (replace.plan(), replace.revisions()) else {
            return;
        };
        let deleted: Vec<DocumentId> = replace
            .removed
            .iter()
            .filter_map(|item| match item {
                GoneItem::Document(document) => Some(*document),
                GoneItem::Instance { .. } => None,
            })
            .collect();
        let before = self.project_view_of(&target.project).cloned();
        if let Some(view) = &before {
            self.leave_documents(&target.project, view, &deleted);
        }
        let picks = Picks {
            removed: replace.removed.clone(),
            taken: replace.taken.clone(),
        };
        let StepFile { contents, outline } = file;
        let name = target.file_name();
        let result = self.edit_project(&target.project, Some(replace.data), |view, cb| {
            plan.record(view, cb, &name, contents, &outline, &revisions, &picks)
        });
        match result {
            Ok(()) => {
                if let Some(before) = &before {
                    self.refresh_outdated(&target.project, before);
                }
                self.end_lessons_in(&target.project, &deleted);
            }
            Err(e) => self.report_file_error(format!("Replacing the file failed. {e}")),
        }
    }

    /// The dialog saying what the file of `import` does to its Assembly.
    pub(crate) fn replace_dialog(
        &self,
        import: &StepImport,
        replace: &FileReplace,
    ) -> icara::Dialog<'_, Message> {
        use iced::widget::{column, container, text};

        let line = |line: String| {
            text(line)
                .size(icara::theme::TEXT_BODY)
                .wrapping(text::Wrapping::WordOrGlyph)
        };
        let size = file_size(import.file.contents.len());
        let mut body = column![line(format!(
            "File: {} ({size})",
            import.target.file_name()
        ))]
        .push(
            self.file_before(&import.target.project, replace.data)
                .map(|was| line(format!("was {was}")).color(icara::theme::DIMMED_INK)),
        )
        .spacing(8)
        .extend(
            replace
                .told(&import.file.outline)
                .into_iter()
                .map(|told| line(told).into()),
        );
        let kept: Vec<iced::Element<'_, Message>> = replace
            .plan()
            .into_iter()
            .flat_map(|plan| &plan.kept)
            .map(|kept| {
                let step = (kept.step.part, kept.step.step);
                let taken = replace.taken.contains(&step);
                let own = &kept.step.replacement.import.file_name;
                let label = if taken {
                    format!("{} takes {}", kept.name, import.target.file_name())
                } else {
                    format!("{} keeps {own}", kept.name)
                };
                icara::checkbox(label, taken, move |take| {
                    Message::StepImport(StepImportMessage::Take(step, take))
                })
            })
            .collect();
        if !kept.is_empty() {
            let list = icara::scrollable(column(kept).spacing(6).width(iced::Length::Fill));
            body = body.push(icara::caption(
                "Has a file of its own, check to take the new one",
                container(list).max_height(LIST_HEIGHT),
            ));
        }
        let gone: Vec<iced::Element<'_, Message>> = replace
            .plan()
            .into_iter()
            .flat_map(|plan| &plan.gone)
            .map(|gone| {
                let what = gone.what;
                icara::checkbox(
                    self.gone_label(&import.target.project, gone),
                    replace.removed.contains(&what),
                    move |remove| Message::StepImport(StepImportMessage::Remove(what, remove)),
                )
            })
            .collect();
        if !gone.is_empty() {
            let list = icara::scrollable(column(gone).spacing(6).width(iced::Length::Fill));
            body = body.push(icara::caption(
                "No longer in the file, checked to remove",
                container(list).max_height(LIST_HEIGHT),
            ));
        }
        let failure = replace
            .failure()
            .map(|e| icara::status_block(vec![icara::StatusLine::error(e)]));
        let accept = Message::StepImport(StepImportMessage::Accept);
        icara::Dialog::new("Replace file".to_owned(), body)
            .hint(failure)
            .actions(
                (
                    "Cancel",
                    Some(Message::StepImport(StepImportMessage::Cancel(import.id))),
                ),
                ("Accept", replace.ready().then_some(accept)),
            )
    }

    /// The item listed at `index` of the dialog on screen and whether it is checked.
    #[cfg(debug_driver)]
    pub(crate) fn nth_gone(&self, index: usize) -> Option<(GoneItem, bool)> {
        let Asks::Replace(replace) = &self.shown_step_import()?.asks else {
            return None;
        };
        let gone = replace.plan()?.gone.get(index)?;
        Some((gone.what, replace.removed.contains(&gone.what)))
    }

    /// The step listed at `index` of those with a file of their own and whether it is checked.
    #[cfg(debug_driver)]
    pub(crate) fn nth_kept(&self, index: usize) -> Option<((DataId, Uuid), bool)> {
        let Asks::Replace(replace) = &self.shown_step_import()?.asks else {
            return None;
        };
        let kept = &replace.plan()?.kept.get(index)?.step;
        let step = (kept.part, kept.step);
        Some((step, replace.taken.contains(&step)))
    }

    fn file_before(&self, project: &Path, data: DataId) -> Option<String> {
        let view = self.project_view_of(project)?;
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
        let file = assembly.persistent.files().first()?;
        Some(file.file_name.clone())
    }

    /// The name of `gone` with how often it is placed and what uses it.
    fn gone_label(&self, project: &Path, gone: &Gone) -> String {
        let name = match gone.what {
            GoneItem::Document(_) => gone.name.clone(),
            GoneItem::Instance { assembly, instance } => self
                .project_view_of(project)
                .and_then(|view| {
                    let assembly = view.open_data_by_id::<AssemblyModule>(assembly)?;
                    let instances = assembly.persistent.instances();
                    Some(instance_name(view, instances, instance))
                })
                .unwrap_or_else(|| gone.name.clone()),
        };
        let placed = (gone.placed > 1).then(|| format!("placed {} times", gone.placed));
        let used = gone.used.as_ref().map(|used| match used {
            Use::Placed(users) => format!("used in {}", and_list(users)),
            Use::Changed => "changed here".into(),
            Use::MovedOrJoined => "moved or joined here".into(),
        });
        let told = [Some(name), placed, used];
        told.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}
