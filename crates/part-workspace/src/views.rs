//! Named views in a Part: the Views panel, its row menu and the `View` menu entries, and a
//! recall setting the user's eyes and sections (`docs/specs/named-views.md`).

use crate::parts_panel::PanelMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::body::PartId;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::SessionChange;
use modeling_module::ModelingModule;
use module::DataSection;
use render_setup::RenderSetup;
use workspace::Read;
use workspace_kit::look_up::LookUp;
use workspace_kit::views::{self, sketch_blocks, ViewsMessage};

impl PartWorkspace {
    /// Why views neither save nor recall now.
    pub(crate) fn views_blocker(cx: &ViewCx<'_>) -> Option<&'static str> {
        Self::session(cx)
            .active_sketch
            .is_some()
            .then_some(sketch_blocks())
    }

    /// The views of the document, `None` before its first or in the tab of an inline part.
    pub(crate) fn views_setup<'v>(cx: &ViewCx<'v>) -> Option<&'v RenderSetup> {
        views::setup_of(cx.view, cx.document, cx.data)
    }

    /// The Views panel with the user's sections and the document's views, shown once there is one.
    pub(crate) fn views_side<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::SidePanel<'a, Message>> {
        let setup = Self::views_setup(cx);
        let sections = &Self::user(cx).sections;
        views::panel(
            [
                self.analysis
                    .section_rows(sections, Self::draft(cx).is_some())
                    .map(|rows| rows.map(Message::Analysis)),
                self.views
                    .rows(setup, Self::views_blocker(cx))
                    .map(|rows| rows.map(Message::Views)),
            ],
            sections.len() + setup.map_or(0, |setup| setup.views().len()),
            cx.shared.look_ups,
            self.views.renaming(),
            [
                Message::Panel(PanelMessage::Fold(LookUp::Views)),
                Message::Panel(PanelMessage::Open(LookUp::Views)),
            ],
        )
    }

    /// The open row menu of a view.
    pub(crate) fn views_menu<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        self.views
            .row_menu(cx, Self::views_setup(cx), Self::views_blocker(cx))
            .map(|menu| menu.map(Message::Views))
    }

    /// The `View` menu's entries for views, none in the tab of an inline part.
    pub(crate) fn views_menu_items(cx: &ViewCx<'_>) -> Vec<icara::MenuItem<Message>> {
        if !views::owns_views(cx.view, cx.document, cx.data) {
            return Vec::new();
        }
        views::Views::menu_items(cx, Self::views_blocker(cx))
            .into_iter()
            .map(|item| item.map(&Message::Views))
            .collect()
    }

    pub(crate) fn update_views(
        &mut self,
        cx: &mut Cx<'_>,
        message: ViewsMessage,
    ) -> iced::Task<Message> {
        if matches!(message, ViewsMessage::Save | ViewsMessage::Recall(_)) {
            self.analysis.close_view_menu();
        }
        let blocked = Self::views_blocker(&cx.read()).is_some();
        let focus = self.views.update::<ModelingModule, _>(
            cx,
            &self.analysis,
            message,
            blocked,
            |cx, recalled| Self::recall_user_state(cx, recalled.user),
        );
        if focus {
            cx.shared.look_ups.open(LookUp::Views);
            views::focus_name()
        } else {
            iced::Task::none()
        }
    }

    /// Writes the user changes of a recall with the eyes of the session following them.
    fn recall_user_state(cx: &mut Cx<'_>, changes: Vec<UserChange>) {
        if changes.is_empty() {
            return;
        }
        let read = cx.read();
        let steps = Self::steps(&read);
        let session = Self::session(&read);
        let mut user = Self::user(&read).clone();
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let mut cb = project::ChangeBuilder::from(&data);
        for change in changes {
            user.apply(change.clone());
            data.apply_persistent_user(change, &mut cb);
        }
        let ids: std::collections::BTreeSet<uuid::Uuid> = user
            .step_visibility
            .keys()
            .chain(session.step_visibility.keys())
            .copied()
            .collect();
        for id in ids {
            let shown = user.step_visibility.get(&id).copied();
            if session.step_visibility.get(&id).copied() != shown {
                data.apply_session(SessionChange::SetStepVisibility(id, shown), &mut cb);
            }
        }
        let exists = |part: &PartId| match part {
            PartId::Body(id) => steps.iter().any(|s| s.id == id.step),
        };
        for part in session
            .hidden_parts
            .symmetric_difference(&user.hidden_parts)
            .filter(|part| session.hidden_parts.contains(part) || exists(part))
        {
            data.apply_session(SessionChange::TogglePartVisibility(part.clone()), &mut cb);
        }
        cx.commit_user_state(cb);
    }
}
