//! Named views: saving what the user sees under a name, recalling it on any screen shape, and
//! the Views panel and `View` menu entries every workspace shows (`docs/specs/named-views.md`).

use crate::analysis::{Analysis, UserSections};
use crate::look_up::{LookUp, LookUps};
use crate::words;
use modeling_workspace::viewport::camera::FOV;
use modeling_workspace::viewport::state::{ModelingViewportState, ViewPlace};
use project::{Change, DataId, ProjectView};
use render_setup::{
    kind_view, recall_changes, NotFinite, Recalled, RenderSetup, RenderSetupChange,
    RenderSetupModule, ViewContent, ViewKind,
};
use std::collections::HashMap;
use texts::common;
use uuid::Uuid;

/// The id of the field a view's name is typed into.
const VIEW_RENAME_FIELD: &str = "view-rename";

/// The id of the list of the Views panel.
const VIEWS_SCROLL: &str = "views-scroll";

/// Why views do not save or recall while a sketch is open, which holds its own camera.
#[must_use]
pub fn sketch_blocks() -> &'static str {
    words::kit_finish_sketch_first()
}

/// Why the toolbar greys out while a dialog is open.
#[must_use]
pub fn open_dialog_tip() -> &'static str {
    words::kit_end_dialog_first()
}

#[derive(Debug, Clone)]
pub enum ViewsMessage {
    /// Saves what the user sees as a new view.
    Save,
    Recall(Uuid),
    /// Saves what the user sees into the view.
    Update(Uuid),
    StartRename(Uuid),
    /// F2: renames the view last saved, recalled or renamed.
    RenameSelected,
    RenameInput(String),
    CommitRename,
    CancelRename,
    Rename(Uuid, String),
    Delete(Uuid),
    OpenMenu(Uuid, iced::Point),
    CloseMenu,
    HoverMenu,
}

impl ViewsMessage {
    /// Whether the message changes no view, so it works while the tab shows an earlier state in
    /// History, where a recall moves only what that state shows.
    #[must_use]
    pub const fn reads(&self) -> bool {
        matches!(
            self,
            Self::Recall(_)
                | Self::CancelRename
                | Self::OpenMenu(..)
                | Self::CloseMenu
                | Self::HoverMenu
        )
    }
}

/// The views of one tab in the Views panel: the row menu and the name being typed.
#[derive(Debug, Clone, Default)]
pub struct Views {
    menu: Option<(Uuid, iced::Point)>,
    renaming: Option<(Uuid, String)>,
    /// The view last saved or recalled, which F2 renames.
    selected: Option<Uuid>,
    /// Names of the views this tab deleted, for the tips of Undo and Redo.
    deleted: HashMap<Uuid, String>,
}

/// The render setup of the document of the tab, `None` before its first view or in a tab of
/// data other than the document's primary data, which has no views.
#[must_use]
pub fn setup_of(
    view: &ProjectView,
    document: project::DocumentId,
    data: DataId,
) -> Option<&RenderSetup> {
    owns_views(view, document, data)
        .then(|| render_setup::setup(view, document))
        .flatten()
}

/// Whether the tab of `data` keeps views: it shows the document's primary data, not an inline
/// part.
#[must_use]
pub fn owns_views(view: &ProjectView, document: project::DocumentId, data: DataId) -> bool {
    view.open_document(document)
        .is_some_and(|d| d.primary() == data)
}

/// What the user of the tab sees now, as the content of a view, `None` without a drawn view.
/// The section the open Section panel of `analysis` drafts cuts it like the saved ones.
fn content<M: ViewKind + UserSections, S>(
    cx: &workspace::Context<'_, S>,
    analysis: &Analysis,
) -> Option<Result<ViewContent, NotFinite>> {
    let data = cx.view.open_data_by_id::<M>(cx.data)?;
    let mut user = data.persistent_user.clone();
    let sections = analysis.cutting_sections(M::sections(&user));
    M::set_sections(&mut user, sections);
    let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
    let (camera, ViewPlace { frame, aim }) = state.named_view();
    Some(
        kind_view::<M>(cx.project, data.persistent, &user, data.session_data).map(|shown| {
            ViewContent {
                camera,
                lens: FOV,
                frame,
                aim,
                shown,
            }
        }),
    )
}

/// The name of a view in its row, cut with an ellipsis and whole in its tip where it doesn't fit.
fn name_cell<'a>(name: String) -> iced::Element<'a, ViewsMessage> {
    iced::widget::responsive(move |room| {
        let cell = icara::ellipsized(name.clone(), icara::theme::TEXT_ROW, f32::INFINITY);
        if icara::text_width(&name, icara::theme::TEXT_ROW) > room.width {
            icara::tooltip(cell, name.clone())
        } else {
            cell
        }
    })
    .height(iced::Length::Shrink)
    .into()
}

/// The Views panel: the rows of `lists` below each other, `count` in all, `None` without any. It
/// is only its title row where `look_ups` has it folded, and folds by itself unless a name is
/// `typing`.
pub fn panel<'a, M: Clone + 'a, const LISTS: usize>(
    lists: [Option<iced::Element<'a, M>>; LISTS],
    count: usize,
    look_ups: LookUps,
    typing: bool,
    [fold, open]: [M; 2],
) -> Option<workspace::SidePanel<'a, M>> {
    if count == 0 {
        return None;
    }
    let folded = || -> iced::Element<'a, M> {
        icara::folded_panel(words::kit_views(), count, open.clone())
            .style(icara::theme::panel_translucent_style)
            .width(iced::Length::Fill)
            .into()
    };
    if look_ups.folded(LookUp::Views) {
        return Some(folded().into());
    }
    let rows = iced::widget::column(lists.into_iter().flatten());
    let body = icara::scrollable(iced::widget::container(rows).padding(iced::Padding {
        left: icara::timeline::GUTTER,
        ..iced::Padding::ZERO
    }))
    .id(VIEWS_SCROLL);
    Some(workspace::SidePanel {
        panel: icara::collapsible_panel(words::kit_views(), false, fold, None, body)
            .style(icara::theme::panel_translucent_style)
            .width(iced::Length::Fill)
            .into(),
        folded: (look_ups.folds(LookUp::Views) && !typing).then(folded),
    })
}

/// Hands the keys to the field a view's name is typed into, its text selected and its row
/// scrolled into the Views panel.
pub fn focus_name<M: Send + 'static>() -> iced::Task<M> {
    icara::system_keyboard::focus(VIEW_RENAME_FIELD)
        .chain(iced::widget::operation::select_all(VIEW_RENAME_FIELD))
        .chain(icara::show_field(VIEWS_SCROLL, VIEW_RENAME_FIELD))
}

impl Views {
    /// Whether a view's name is being typed.
    #[must_use]
    pub const fn renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// The name typed for a view of `document`, `None` while none is.
    #[must_use]
    pub fn typed(
        &self,
        view: &ProjectView,
        document: project::DocumentId,
    ) -> Option<workspace::Typed> {
        let (id, typed) = self.renaming.clone()?;
        let name = render_setup::setup(view, document)?.shown_name(id)?;
        workspace::Typed::name(name, &typed, move |_, view| {
            render_setup::setup(view, document).is_some_and(|setup| setup.view(id).is_some())
        })
    }

    /// Closes the open row menu.
    pub const fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    /// Ends typing a view's name without renaming it.
    pub fn cancel_rename(&mut self) -> bool {
        self.renaming.take().is_some()
    }

    /// Whether F2 renames a view: one was saved, recalled or renamed in this tab.
    #[must_use]
    pub const fn selected(&self) -> bool {
        self.selected.is_some()
    }

    /// Handles `message` for the tab of `cx` of the kind `M`, with views greyed while `blocked`.
    /// A view saved or updated keeps the cut of the open Section panel of `analysis`.
    /// `recalled` writes the changes of a recall with whatever the workspace keeps beside them. Returns whether the name field takes the keys.
    pub fn update<M: ViewKind + UserSections, S>(
        &mut self,
        cx: &mut workspace::Context<'_, S>,
        analysis: &Analysis,
        message: ViewsMessage,
        blocked: bool,
        recalled: impl FnOnce(&mut workspace::Context<'_, S>, Recalled<M>),
    ) -> bool {
        if !matches!(
            message,
            ViewsMessage::HoverMenu | ViewsMessage::OpenMenu(..)
        ) {
            self.menu = None;
        }
        if !owns_views(cx.view, cx.document, cx.data) {
            return false;
        }
        let setup = render_setup::setup(cx.view, cx.document).cloned();
        let shown = |id: Uuid| setup.as_ref().and_then(|s| s.view(id).cloned());
        match message {
            ViewsMessage::Save if !blocked => return self.save::<M, S>(cx, analysis),
            ViewsMessage::Recall(id) if !blocked => {
                let Some(view) = shown(id) else {
                    return false;
                };
                let Some(user) = cx.view.open_data_by_id::<M>(cx.data) else {
                    return false;
                };
                match recall_changes::<M>(user.persistent_user, &view) {
                    Ok(changes) => {
                        cx.viewport
                            .state
                            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                                let ViewContent { frame, aim, .. } = view.content;
                                s.recall_view(&view.content.camera, ViewPlace { frame, aim });
                            });
                        recalled(cx, changes);
                        cx.request(workspace::Request::ShowView);
                        self.selected = Some(id);
                    }
                    Err(error) => cx.request(workspace::Request::Notice(error.to_string())),
                }
            }
            ViewsMessage::Update(id) if !blocked => match content::<M, S>(cx, analysis) {
                Some(Ok(content)) if shown(id).is_some() => {
                    if Self::change(cx, RenderSetupChange::SetContent { id, content }) {
                        self.selected = Some(id);
                    }
                }
                Some(Err(error)) => cx.request(workspace::Request::Notice(error.to_string())),
                _ => {}
            },
            ViewsMessage::StartRename(id) => {
                if let Some(view) = shown(id) {
                    self.selected = Some(id);
                    self.renaming = Some((id, view.name));
                    cx.request(workspace::Request::ShowPanels);
                    return true;
                }
            }
            ViewsMessage::RenameInput(text) => {
                if let Some((_, typed)) = &mut self.renaming {
                    *typed = text;
                }
            }
            ViewsMessage::RenameSelected => {
                if let Some(id) = self.selected.filter(|id| shown(*id).is_some()) {
                    return self.update::<M, S>(
                        cx,
                        analysis,
                        ViewsMessage::StartRename(id),
                        blocked,
                        recalled,
                    );
                }
            }
            ViewsMessage::CommitRename | ViewsMessage::OpenMenu(..) => {
                // A hold opens the row menu without the tap that normally ends typing.
                if let Some((id, name)) = self.renaming.take() {
                    Self::rename(cx, setup.as_ref(), id, &name);
                }
                if let ViewsMessage::OpenMenu(id, at) = message {
                    self.menu = Some((id, at));
                }
            }
            ViewsMessage::CancelRename => self.renaming = None,
            ViewsMessage::Rename(id, name) => Self::rename(cx, setup.as_ref(), id, &name),
            ViewsMessage::Delete(id) => {
                if let Some(name) = setup.as_ref().and_then(|s| s.shown_name(id)) {
                    self.renaming = self.renaming.take().filter(|(r, _)| *r != id);
                    if Self::change(cx, RenderSetupChange::Delete(id)) {
                        self.deleted.insert(id, name);
                    }
                }
            }
            ViewsMessage::Save
            | ViewsMessage::Recall(_)
            | ViewsMessage::Update(_)
            | ViewsMessage::CloseMenu
            | ViewsMessage::HoverMenu => {}
        }
        false
    }

    /// # Panics
    /// Panics when the render setup module is not registered.
    fn save<M: ViewKind + UserSections, S>(
        &mut self,
        cx: &mut workspace::Context<'_, S>,
        analysis: &Analysis,
    ) -> bool {
        if let Some(refusal) = cx.project.write_refusal() {
            cx.request(workspace::Request::FileError(refusal.to_string()));
            return false;
        }
        let Some(content) = content::<M, S>(cx, analysis) else {
            return false;
        };
        let planned = content
            .map_err(render_setup::SaveError::from)
            .and_then(|content| render_setup::plan_save(cx.project, cx.view, cx.document, content));
        let planned = match planned {
            Ok(planned) => planned,
            Err(error) => {
                cx.request(workspace::Request::Notice(error.to_string()));
                return false;
            }
        };
        if let Some(ensure) = planned.ensure {
            if !cx.commit_in(ensure, planned.data) {
                return false;
            }
        }
        cx.commit_in(planned.changes, cx.view.home_of(planned.data));
        self.selected = Some(planned.view);
        self.renaming = Some((planned.view, planned.name));
        cx.request(workspace::Request::ShowPanels);
        true
    }

    fn rename<S>(
        cx: &mut workspace::Context<'_, S>,
        setup: Option<&RenderSetup>,
        id: Uuid,
        name: &str,
    ) {
        let name = name.trim().to_string();
        let unchanged = setup
            .and_then(|s| s.view(id))
            .is_none_or(|view| view.name == name);
        if !name.is_empty() && !unchanged {
            Self::change(cx, RenderSetupChange::Rename { id, name });
        }
    }

    /// Applies `change`, and returns whether the project took it.
    fn change<S>(cx: &mut workspace::Context<'_, S>, change: RenderSetupChange) -> bool {
        match render_setup::plan_change(cx.view, cx.document, change) {
            Ok(cb) => {
                let setup = render_setup::setup_id(cx.view, cx.document);
                let scope = setup.map_or(cx.data, |setup| cx.view.home_of(setup));
                return cx.commit_in(cb, scope);
            }
            Err(render_setup::ChangeViewError::UnknownView) => {}
            Err(error) => cx.request(workspace::Request::Notice(error.to_string())),
        }
        false
    }

    /// The `View` menu's `Save view`, greyed with `blocker` as its detail while that is set.
    #[must_use]
    pub fn menu_items<S>(
        cx: &workspace::ViewContext<'_, S>,
        blocker: Option<&'static str>,
    ) -> Vec<icara::MenuItem<ViewsMessage>> {
        let free = blocker.is_none();
        let mut save = icara::menu_item(words::kit_view_save(), free.then_some(ViewsMessage::Save))
            .icon(icara::Icon::LookAt);
        if let Some(blocker) = blocker {
            save = save.detail(blocker);
        }
        cx.guard_menu(vec![icara::menu_separator(), save], ViewsMessage::reads)
    }

    /// One row per view, `None` while the document has none. Rows recall only while `blocker` is
    /// unset, which they show as their tip.
    #[must_use]
    pub fn rows<'a>(
        &'a self,
        setup: Option<&RenderSetup>,
        blocker: Option<&'static str>,
    ) -> Option<iced::Element<'a, ViewsMessage>> {
        let setup = setup.filter(|s| !s.views().is_empty())?;
        let rows = setup.shown_names().into_iter().map(|(id, name)| {
            let cell: icara::NameCell<'a, ViewsMessage> = match &self.renaming {
                Some((renaming, text)) if *renaming == id => {
                    icara::NameCell::Editor(icara::commit_outside(
                        icara::system_keyboard(
                            icara::inline_text(
                                VIEW_RENAME_FIELD,
                                text,
                                ViewsMessage::RenameInput,
                                ViewsMessage::CommitRename,
                            ),
                            text,
                        ),
                        ViewsMessage::CommitRename,
                        ViewsMessage::CancelRename,
                    ))
                }
                _ => icara::NameCell::Editor(name_cell(name)),
            };
            let mut row = icara::tree_row(icara::RowIcon::Icon(icara::Icon::LookAt), cell)
                .selected(self.selected == Some(id))
                .on_double_click(ViewsMessage::StartRename(id))
                .on_right_press(move |at| ViewsMessage::OpenMenu(id, at));
            if blocker.is_none() {
                row = row.on_press(ViewsMessage::Recall(id));
            } else {
                row = row.on_press(ViewsMessage::CloseMenu);
            }
            let row: iced::Element<'a, ViewsMessage> = match blocker {
                Some(tip) => icara::tooltip(row, tip),
                None => row.into(),
            };
            row
        });
        Some(iced::widget::column(rows).into())
    }

    /// The open row menu of a view, kept inside the view of `cx`, greyed but for Rename and Delete while
    /// `blocker` is set.
    #[must_use]
    pub fn row_menu<'a, S>(
        &'a self,
        cx: &workspace::ViewContext<'_, S>,
        setup: Option<&RenderSetup>,
        blocker: Option<&'static str>,
    ) -> Option<iced::Element<'a, ViewsMessage>> {
        let (id, position) = self.menu?;
        setup?.view(id)?;
        let free = blocker.is_none();
        let items = vec![
            icara::menu_item(
                words::kit_view_recall(),
                free.then_some(ViewsMessage::Recall(id)),
            ),
            icara::menu_item(
                words::kit_view_update(),
                free.then_some(ViewsMessage::Update(id)),
            ),
            icara::menu_separator(),
            icara::menu_item(common::common_rename(), Some(ViewsMessage::StartRename(id)))
                .shortcut("F2"),
            icara::menu_item(common::common_delete(), Some(ViewsMessage::Delete(id))),
        ];
        let items = cx.guard_menu(items, ViewsMessage::reads);
        let window = cx.viewport.bounds();
        let height = icara::menu::menu_height(&items);
        let position = iced::Point::new(
            position
                .x
                .clamp(0.0, (window.width - icara::menu::MENU_WIDTH).max(0.0)),
            position.y.clamp(0.0, (window.height - height).max(0.0)),
        );
        Some(icara::context_menu(
            position,
            &items,
            None,
            |_| ViewsMessage::HoverMenu,
            ViewsMessage::CloseMenu,
        ))
    }

    /// What Undo, or Redo for `redo`, of `changes` would reach among the views, as its tip
    /// names it: "saving View 1", "updating Front", "renaming to Front", "deleting Front".
    #[must_use]
    pub fn history_name(&self, changes: &[Change], setup: Option<&RenderSetup>) -> Option<String> {
        let name = |id: Uuid| {
            setup
                .and_then(|s| s.shown_name(id))
                .or_else(|| self.deleted.get(&id).cloned())
        };
        changes
            .iter()
            .filter_map(|c| c.transaction::<RenderSetupModule>())
            .map(|(_, change)| match change {
                RenderSetupChange::AddView { view, .. } => words::kit_undo_saving_view(&view.name),
                RenderSetupChange::SetContent { id, .. } => name(*id).map_or_else(
                    || words::kit_undo_updating_a_view().into(),
                    |name| words::kit_undo_updating_view(&name),
                ),
                RenderSetupChange::Rename { name, .. } => crate::history::renaming(name),
                RenderSetupChange::Delete(id) => name(*id).map_or_else(
                    || words::kit_undo_deleting_a_view().into(),
                    |name| crate::history::deleting(&name),
                ),
                RenderSetupChange::Restore { id, .. } => name(*id).map_or_else(
                    || words::kit_undo_restoring_a_view().into(),
                    |name| words::kit_undo_restoring_view(&name),
                ),
            })
            .next()
    }

    /// The notice of an undo, or a redo for `!undo`, of the change its tip named `reached`, when
    /// it changed the views from `before` to `after`.
    #[must_use]
    pub fn undo_notice(
        undo: bool,
        reached: Option<&str>,
        before: Option<&RenderSetup>,
        after: Option<&RenderSetup>,
    ) -> Option<String> {
        (before != after).then(|| {
            reached.map_or_else(
                || crate::history::last_change_notice(undo),
                |reached| crate::history::reached_notice(undo, reached),
            )
        })
    }

    /// The debug dump lines of the views of `setup`, with the user's own camera and what the
    /// user's data shows in the terms of `M`.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn dump<M: ViewKind>(
        &self,
        view: &ProjectView,
        document: project::DocumentId,
        data: DataId,
        viewport: &viewport::Viewport,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let owns = owns_views(view, document, data);
        let id = render_setup::setup_id(view, document);
        let setup = id.and_then(|id| view.open_data_by_id::<RenderSetupModule>(id));
        lines.push(format!(
            "debug dump views: owns={owns} setup={} owner={:?} last_number={} views={} renaming={:?}",
            id.map_or_else(|| "none".into(), |id| id.uuid().to_string()),
            id.and_then(|id| view.owner_of(id)).map(project::DocumentId::uuid),
            setup.as_ref().map_or(0, |s| s.persistent.last_number()),
            setup.as_ref().map_or(0, |s| s.persistent.views().len()),
            self.renaming.as_ref().map(|(_, text)| text),
        ));
        if let Some(setup) = &setup {
            for (named, (_, name)) in setup
                .persistent
                .views()
                .iter()
                .zip(setup.persistent.shown_names())
            {
                lines.push(format!(
                    "debug dump view: {name} id={} content={}",
                    named.id,
                    serde_json::to_string(&named.content).unwrap_or_default()
                ));
            }
        }
        let camera = viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map(|s| s.view_of(&s.view.camera));
        let user = view.open_data_by_id::<M>(data).map(|data| {
            M::view_state(
                data.persistent,
                data.persistent_user,
                data.session_data,
                &[],
            )
        });
        lines.push(format!(
            "debug dump view user: camera={} shown={}",
            camera.map_or_else(String::new, |c| serde_json::to_string(&c)
                .unwrap_or_default()),
            user.map_or_else(String::new, |u| u.to_string()),
        ));
        lines
    }
}

/// The views message a debug driver message names, the views found by the name they show with.
#[cfg(debug_driver)]
#[must_use]
pub fn debug_message(name: &str, arg: &str, setup: Option<&RenderSetup>) -> Option<ViewsMessage> {
    let find = |name: &str| setup?.shown_as(name).map(|v| v.id);
    Some(match name {
        "saveview" => ViewsMessage::Save,
        "recallview" => ViewsMessage::Recall(find(arg)?),
        "updateview" => ViewsMessage::Update(find(arg)?),
        "deleteview" => ViewsMessage::Delete(find(arg)?),
        "renameview" => {
            let (old, new) = arg.split_once('=')?;
            ViewsMessage::Rename(find(old)?, new.to_string())
        }
        "viewsmenu" => ViewsMessage::OpenMenu(find(arg)?, iced::Point::new(200.0, 400.0)),
        _ => return None,
    })
}
