//! Named views in an Assembly: the Views panel, its row menu and the `View` menu entries, and a
//! recall setting the user's eyes and sections (`docs/specs/named-views.md`).

use crate::panels::RowTarget;
use crate::{AssemblyWorkspace, Cx, Message, ViewCx};
use assembly_module::session::SessionChange;
use assembly_module::user_data::UserChange;
use assembly_module::AssemblyModule;
use module::DataSection;
use render_setup::RenderSetup;
use workspace::Read;
use workspace_kit::look_up::LookUp;
use workspace_kit::views::{self, ViewsMessage};

impl AssemblyWorkspace {
    /// The views of the document, `None` before its first.
    pub(crate) fn views_setup<'v>(cx: &ViewCx<'v>) -> Option<&'v RenderSetup> {
        views::setup_of(cx.view, cx.document, cx.data)
    }

    /// The Views panel with the exploded views, the user's sections and the document's views, shown
    /// once there is one.
    pub(crate) fn views_side<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::SidePanel<'a, Message>> {
        let setup = Self::views_setup(cx);
        let sections = &Self::user(cx).sections;
        views::panel(
            [
                self.explosion_rows(cx),
                self.analysis
                    .section_rows(sections, Self::draft(cx).is_some())
                    .map(|rows| rows.map(Message::Analysis)),
                self.views
                    .rows(setup, None)
                    .map(|rows| rows.map(Message::Views)),
            ],
            Self::assembly(cx).explosions().len()
                + sections.len()
                + setup.map_or(0, |setup| setup.views().len()),
            cx.shared.look_ups,
            self.views.renaming() || matches!(self.renaming, Some((RowTarget::Explosion(_), _))),
            [
                Message::FoldLookUp(LookUp::Views),
                Message::OpenLookUp(LookUp::Views),
            ],
        )
    }

    /// The open row menu of a view.
    pub(crate) fn views_menu<'a>(&'a self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        self.views
            .row_menu(cx, Self::views_setup(cx), None)
            .map(|menu| menu.map(Message::Views))
    }

    /// The `View` menu's entries for views.
    pub(crate) fn views_menu_items(cx: &ViewCx<'_>) -> Vec<icara::MenuItem<Message>> {
        if !views::owns_views(cx.view, cx.document, cx.data) {
            return Vec::new();
        }
        views::Views::menu_items(cx, None)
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
        let mut session = Vec::new();
        let focus = self.views.update::<AssemblyModule, _>(
            cx,
            &self.analysis,
            message,
            false,
            |cx, recalled| {
                Self::recall_user_state(cx, recalled.user);
                session = recalled.session;
            },
        );
        for change in session {
            self.recall_exploded(cx, &change);
        }
        if focus {
            cx.shared.look_ups.open(LookUp::Views);
            views::focus_name()
        } else {
            iced::Task::none()
        }
    }

    /// Shows the parts as far apart as a recalled view does. An open dialog keeps what it shows.
    fn recall_exploded(&mut self, cx: &mut Cx<'_>, change: &SessionChange) {
        let SessionChange::Explode(exploded) = change else {
            return;
        };
        let read = cx.read();
        if Self::draft(&read).is_some() || (exploded.is_none() && self.animation.is_some()) {
            return;
        }
        self.stop_animation(cx);
        if let Some(exploded) = exploded {
            self.slides.show(*exploded);
        }
        if Self::session(&cx.read()).exploded != *exploded {
            Self::commit_session(cx, SessionChange::Explode(*exploded));
        }
    }

    /// Writes the user changes of a recall with the eyes of the session following them.
    fn recall_user_state(cx: &mut Cx<'_>, changes: Vec<UserChange>) {
        if changes.is_empty() {
            return;
        }
        let read = cx.read();
        let session = Self::session(&read);
        let assembly = Self::assembly(&read);
        let mut user = Self::user(&read).clone();
        let data = cx
            .view
            .open_data_by_id::<AssemblyModule>(cx.data)
            .expect("the assembly workspace edits assembly data");
        let mut cb = project::ChangeBuilder::from(&data);
        for change in changes {
            user.apply(change.clone());
            data.apply_persistent_user(change, &mut cb);
        }
        for id in session
            .hidden
            .symmetric_difference(&user.hidden)
            .filter(|id| session.hidden.contains(id) || assembly.instance(**id).is_some())
        {
            data.apply_session(SessionChange::ToggleHidden(*id), &mut cb);
        }
        cx.commit_user_state(cb);
    }
}
