//! Keeping an inserted part at the version it has, updating it and following its changes again.

use crate::boundary::{Message, RowMessage};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use icara::menu_item;
use project::{DataId, TakenHistory};
use uuid::Uuid;
use workspace::Read;

impl AssemblyWorkspace {
    /// Why the source of `instance` can't be opened or kept as it is now, `None` while its document is there.
    fn deletion(cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        cx.view
            .module_of(instance.source)
            .is_none()
            .then(|| "Its document was deleted".into())
    }

    /// Why the part instance `id` places can't be opened, `None` when it can.
    pub(crate) fn deleted_source(cx: &ViewCx<'_>, id: Uuid) -> Option<String> {
        Self::deletion(cx, Self::assembly(cx).instance(id)?)
    }

    /// Why the part of `instance` can neither be kept nor followed as it is now, `None` when it can.
    fn source_blocker(cx: &ViewCx<'_>, instance: &Instance) -> Option<String> {
        Self::deletion(cx, instance).or_else(|| {
            cx.view
                .reaches(instance.source, cx.data)
                .then(|| "It contains this assembly".into())
        })
    }

    /// Whether the part of `instance` changed since the version it keeps, and it can take the
    /// changes.
    pub(crate) fn can_update(cx: &ViewCx<'_>, instance: &Instance) -> bool {
        instance.kept.is_some()
            && cx.view.module_of(instance.source).is_some()
            && (cx.view.changed_since_kept(instance.placed())
                || cx.view.module_of(instance.placed()).is_none())
    }

    /// The menu entries of `instance` on the version it places, none for an inline part.
    pub(crate) fn version_items(
        cx: &ViewCx<'_>,
        instance: &Instance,
        free: bool,
    ) -> Vec<icara::MenuItem<Message>> {
        let id = instance.id;
        let entry = |label: &str, blocker: Option<String>, message| {
            blocker.map_or_else(
                || menu_item(label, free.then_some(Message::Row(message))),
                |reason| menu_item(label, None).detail(reason),
            )
        };
        let keep = RowMessage::KeepVersion(id);
        if instance.kept.is_none() {
            if Self::is_inline(cx, instance.source) {
                return Vec::new();
            }
            let blocker = Self::source_blocker(cx, instance);
            return vec![entry("Keep this version", blocker, keep)];
        }
        let update = Self::deletion(cx, instance)
            .or_else(|| (!Self::can_update(cx, instance)).then(|| "No changes since".into()));
        vec![
            entry("Update to latest", update, keep),
            entry(
                "Follow changes",
                Self::source_blocker(cx, instance),
                RowMessage::FollowChanges(id),
            ),
        ]
    }

    /// The version of `source` an instance keeps already, while the part is still the same, so
    /// instances kept one after the other share one build.
    fn version_in_use(cx: &ViewCx<'_>, source: DataId) -> Option<TakenHistory> {
        let current = |i: &&Instance| {
            i.source == source
                && cx.view.module_of(i.placed()).is_some()
                && !cx.view.changed_since_kept(i.placed())
        };
        let mut instances = Self::assembly(cx).instances().iter().filter(current);
        instances.find_map(|i| i.kept.clone())
    }

    /// Keeps the part of instance `id` as it is now, also when an older version of it is kept.
    pub(crate) fn keep_version(cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let Some(instance) = Self::assembly(&read).instance(id) else {
            return;
        };
        let refused = if instance.kept.is_some() {
            !Self::can_update(&read, instance)
        } else {
            Self::is_inline(&read, instance.source)
                || Self::source_blocker(&read, instance).is_some()
        };
        if !refused {
            let kept =
                Self::version_in_use(&read, instance.source).unwrap_or_else(|| TakenHistory {
                    branch: cx.project.current_branch(),
                    taken: cx.project.heads(),
                });
            Self::set_kept(cx, id, Some(kept));
        }
    }

    pub(crate) fn follow_changes(cx: &mut Cx<'_>, id: Uuid) {
        let read = cx.read();
        let follows = Self::assembly(&read)
            .instance(id)
            .is_some_and(|i| i.kept.is_some() && Self::source_blocker(&read, i).is_none());
        if follows {
            Self::set_kept(cx, id, None);
        }
    }

    fn set_kept(cx: &mut Cx<'_>, id: Uuid, kept: Option<TakenHistory>) {
        Self::cancel_part_drag(cx);
        let change = InstanceChange::SetKept(kept);
        Self::commit_tx(cx, AssemblyTransaction::EditInstance { id, change });
    }
}
