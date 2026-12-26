//! The Parts panel: one row per connected solid of the own body.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;
use workspace_kit::look_up::LookUp;

use crate::design_panel::{MenuTarget, RenameTarget, StepMessage, RENAME_FIELD};
use crate::flat_pattern::FlatMessage;
use crate::material_dialog::MaterialMessage;
use crate::selection::PickField;

use assembly_module::interference::PieceId;
use icara::menu_item;
use iced::keyboard::{key::Named, Key};
use modeling_module::body::{Body, BodyId, PartId};
use modeling_module::operation::{pattern::PatternSource, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::SessionChange;
use modeling_module::topo::name::SubshapeKind;
use modeling_module::topo::registry::LiveSubshape;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode, SelectedPick};
use occara::shape::Shape;
use uuid::Uuid;

/// Panel messages, see `PartWorkspace::update_panels`.
#[derive(Debug, Clone)]
pub enum PanelMessage {
    ToggleStepVisibility(Uuid),
    ToggleDesignPanel,
    TogglePartsPanel,
    TogglePartVisibility(modeling_module::body::PartId),
    /// Shows only this part, or every part again when it already is the only one shown.
    IsolatePart(modeling_module::body::PartId),
    SelectPart(modeling_module::body::PartId),
    /// The pointer entered or left the row of a part.
    HoverPart(modeling_module::body::PartId, bool),
    /// Folds the Views or the Parameters panel to its title.
    Fold(LookUp),
    Open(LookUp),
}

impl PartWorkspace {
    /// The part's given name, or the default name of its body.
    pub(crate) fn part_title(cx: &ViewCx<'_>, part: &PartId) -> String {
        let PartId::Body(id) = part;
        let model = Self::shown_model(cx);
        let persistent = Self::persistent(cx);
        let name = model.as_ref().map_or_else(
            || persistent.body_name(id),
            |model| persistent.body_name_in(model, id),
        );
        if let Some(name) = name {
            return name.to_string();
        }
        model
            .and_then(|model| {
                model
                    .bodies
                    .iter()
                    .find(|b| b.id == *id)
                    .map(modeling_module::body::Body::default_name)
            })
            .unwrap_or_default()
    }

    /// The entries of this session's hidden parts that hide `part`, also under ids a reorder changed.
    pub(crate) fn hidden_as(cx: &ViewCx<'_>, part: &PartId) -> Vec<PartId> {
        let hidden = &Self::session(cx).hidden_parts;
        let PartId::Body(id) = part;
        Self::shown_model(cx).map_or_else(
            || hidden.get(part).cloned().into_iter().collect(),
            |model| model.parts_of(hidden, id).cloned().collect(),
        )
    }

    pub(crate) fn part_hidden(cx: &ViewCx<'_>, part: &PartId) -> bool {
        !Self::hidden_as(cx, part).is_empty()
    }

    /// Whether `pick` lies on one of the `bodies` of `model`, the piece nearest to it of those
    /// sharing its name.
    fn lies_on(model: &BuiltModel, bodies: &[&Body], pick: &SelectedPick) -> bool {
        let live = model.names.resolve_or_twins(&pick.name);
        let nearest = live.iter().min_by(|a, b| {
            let away = |live: &LiveSubshape| live.fingerprint.distance(&pick.fingerprint);
            away(a).total_cmp(&away(b))
        });
        nearest.is_some_and(|live| {
            bodies.iter().any(|body| match pick.kind {
                SubshapeKind::Face => {
                    (body.shape.faces()).any(|f| Shape::from_face(&f).is_same(&live.shape))
                }
                SubshapeKind::Edge => {
                    (body.shape.edges()).any(|e| Shape::from_edge(&e).is_same(&live.shape))
                }
                SubshapeKind::Vertex => false,
            })
        })
    }

    /// Drops what is selected of parts and sketches hidden since, so no tool works on what nobody
    /// sees. A dialog and a sketch keep what they hold.
    pub(crate) fn drop_hidden_picks(cx: &ViewCx<'_>) {
        Self::drop_hidden_measured(cx);
        let session = Self::session(cx);
        if session.draft.is_some() || session.active_sketch.is_some() {
            return;
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let view = &state.view;
        let sketches = if view.picked_regions.is_empty() && view.picked_curves.is_empty() {
            std::collections::BTreeSet::new()
        } else {
            session.hidden_steps(Self::persistent(cx).steps())
        };
        let model = (!view.selected.is_empty() && !session.hidden_parts.is_empty())
            .then(|| Self::shown_model(cx))
            .flatten();
        let gone: Vec<SelectedPick> = model.map_or_default(|model| {
            let hidden: Vec<&Body> = (model.bodies.iter())
                .filter(|body| Self::part_hidden(cx, &PartId::Body(body.id.clone())))
                .collect();
            (view.selected.iter())
                .filter(|pick| Self::lies_on(&model, &hidden, pick))
                .cloned()
                .collect()
        });
        let of_hidden = |sketch: &Uuid| sketches.contains(sketch);
        if gone.is_empty()
            && !view.picked_regions.iter().any(|(s, _)| of_hidden(s))
            && !view.picked_curves.iter().any(|(s, _)| of_hidden(s))
        {
            return;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.selected.retain(|pick| !gone.contains(pick));
                s.view.picked_regions.retain(|(s, _)| !of_hidden(s));
                s.view.picked_curves.retain(|(s, _)| !of_hidden(s));
            });
    }

    /// Drops the bodies Measure picked that are hidden since.
    fn drop_hidden_measured(cx: &ViewCx<'_>) {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let hidden: Vec<BodyId> = state
            .view
            .picked_bodies
            .iter()
            .filter(|body| Self::part_hidden(cx, &PartId::Body((*body).clone())))
            .cloned()
            .collect();
        if hidden.is_empty() {
            return;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.view.picked_bodies.retain(|body| !hidden.contains(body));
            });
    }

    /// Hides or shows the `parts` as each says, saving the choice for this
    /// user outside undo, like the camera.
    fn set_parts_hidden(cx: &mut Cx<'_>, parts: &[(PartId, bool)]) {
        let read = cx.read();
        let changed: Vec<(PartId, bool)> = parts
            .iter()
            .flat_map(|(part, hide)| {
                let hidden_as = Self::hidden_as(&read, part);
                let toggled = match (*hide, hidden_as.is_empty()) {
                    (true, true) => vec![part.clone()],
                    (true, false) => Vec::new(),
                    (false, _) => hidden_as,
                };
                toggled.into_iter().map(|toggled| (toggled, *hide))
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let mut cb = project::ChangeBuilder::from(&data);
        for (p, hide) in changed {
            data.apply_persistent_user(UserChange::SetPartHidden(p.clone(), hide), &mut cb);
            data.apply_session(SessionChange::TogglePartVisibility(p), &mut cb);
        }
        cx.commit_user_state(cb);
    }

    /// Parts at the cursor with the part number of bodies.
    pub(crate) fn parts(cx: &ViewCx<'_>) -> Vec<(PartId, u32)> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.outbox.parts.clone())
    }

    /// Whether `part` is the only one shown of several parts.
    fn isolated(cx: &ViewCx<'_>, part: &PartId) -> bool {
        let parts = Self::parts(cx);
        parts.len() > 1
            && parts
                .iter()
                .all(|(p, _)| (p == part) != Self::part_hidden(cx, p))
    }

    /// Hides every part but `part` and shows it, or shows every part once it is isolated.
    fn isolate(cx: &mut Cx<'_>, part: &PartId) {
        let read = cx.read();
        let show_all = Self::isolated(&read, part);
        let parts: Vec<(PartId, bool)> = Self::parts(&read)
            .into_iter()
            .map(|(p, _)| {
                let hide = !show_all && p != *part;
                (p, hide)
            })
            .collect();
        Self::set_parts_hidden(cx, &parts);
    }

    /// Closes the eyes of `steps`, or opens them for `!hide`, saving the choice for this
    /// user outside undo, like the camera.
    pub(crate) fn hide_steps(cx: &mut Cx<'_>, steps: &[uuid::Uuid], hide: bool) {
        let read = cx.read();
        let session = Self::session(&read);
        let design = Self::persistent(&read).steps();
        let changes: Vec<SessionChange> = steps
            .iter()
            .filter(|id| session.step_hidden(design, **id) != hide)
            .map(|id| session.set_step_hidden(design, *id, hide))
            .collect();
        if changes.is_empty() {
            return;
        }
        let data = cx
            .view
            .open_data_by_id::<ModelingModule>(cx.data)
            .expect("the part workspace edits part data");
        let mut cb = project::ChangeBuilder::from(&data);
        for change in changes {
            if let SessionChange::SetStepVisibility(id, choice) = &change {
                data.apply_persistent_user(UserChange::SetStepVisibility(*id, *choice), &mut cb);
            }
            data.apply_session(change, &mut cb);
        }
        cx.commit_user_state(cb);
    }

    /// Shows and hides what this user chose in the document when last open,
    /// skipping steps the document no longer has.
    pub(crate) fn restore_hidden(cx: &mut Cx<'_>) {
        let read = cx.read();
        let user = Self::user(&read);
        let session = Self::session(&read);
        let steps = Self::steps(&read);
        let exists = |id: &Uuid| steps.iter().any(|s| s.id == *id);
        let mut changes: Vec<SessionChange> = user
            .step_visibility
            .iter()
            .filter(|(id, shown)| exists(id) && session.step_visibility.get(id) != Some(shown))
            .map(|(id, shown)| SessionChange::SetStepVisibility(*id, Some(*shown)))
            .collect();
        changes.extend(
            user.hidden_parts
                .iter()
                .filter(|part @ PartId::Body(id)| {
                    exists(&id.step) && !session.hidden_parts.contains(part)
                })
                .map(|part| SessionChange::TogglePartVisibility(part.clone())),
        );
        if changes.is_empty() {
            return;
        }
        Self::commit(cx, |data, cb| {
            for change in changes {
                data.apply_session(change, cb);
            }
        });
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn parts_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, text};

        let mut rows = column![];
        let parts = Self::parts(cx);
        if parts.is_empty() {
            rows = rows.push(
                container(
                    text(if self.cache.first_building(cx.data) {
                        "The model is building"
                    } else {
                        "No parts yet"
                    })
                    .size(icara::theme::TEXT_ROW)
                    .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
        }
        let picked = Self::picked_bodies(cx);
        let exported = self
            .export
            .as_ref()
            .map(|dialog| dialog.picked_parts(&self.listed(cx)));
        let library = self.material_library(cx);
        let unit = materials::DensityUnit::for_length(Self::units(cx).length);
        let picks = self.picks_bodies() || self.analysis.measuring();
        for (part, _) in parts {
            let selected = exported.as_ref().map_or_else(
                || self.part_row_selected(cx, &part, &picked),
                |exported| exported.contains(&part),
            );
            let name: icara::NameCell<'_, Message> = match &self.renaming {
                Some(renaming) if renaming.target == RenameTarget::Part(part.clone()) => {
                    icara::NameCell::Editor(icara::commit_outside(
                        icara::name_field(
                            icara::inline_text(
                                RENAME_FIELD,
                                &renaming.text,
                                |text| Message::Step(StepMessage::RenameInput(text)),
                                Message::Step(StepMessage::CommitRename),
                            ),
                            &renaming.text,
                        ),
                        Message::Step(StepMessage::CommitRename),
                        Message::Escape,
                    ))
                }
                _ => Self::part_title(cx, &part).into(),
            };
            let eye = icara::eye_toggle(
                Self::part_hidden(cx, &part),
                Some(Message::Panel(PanelMessage::TogglePartVisibility(
                    part.clone(),
                ))),
            );
            let PartId::Body(id) = &part;
            let body = self.body_material(cx, id);
            let glyph = body.as_ref().and_then(|b| b.look()).map_or(
                icara::RowIcon::Icon(icara::Icon::Part),
                |look| {
                    let fill = workspace_kit::materials::glyph_fill(&look);
                    icara::RowIcon::Filled(icara::Icon::Part, fill)
                },
            );
            let tip = body.map(|b| workspace_kit::materials::material_tip(library, &b, unit));
            let row = icara::tree_row(glyph, name)
                .trailing(iced::Element::from(eye))
                .selected(selected)
                .picks(picks)
                .on_press(Message::Panel(PanelMessage::SelectPart(part.clone())))
                .toggles(exported.is_some())
                .on_double_click(Message::Step(StepMessage::StartRename(RenameTarget::Part(
                    part.clone(),
                ))))
                .on_right_press({
                    let part = part.clone();
                    move |at| Message::OpenMenu(MenuTarget::Part(part.clone()), at)
                })
                .menu_button()
                .on_key({
                    let part = part.clone();
                    move |key| part_key(&part, key)
                });
            let row = match tip {
                Some(tip) => icara::row_tooltip(row, tip),
                None => row.into(),
            };
            rows = rows.push(
                iced::widget::mouse_area(row)
                    .on_enter(Message::Panel(PanelMessage::HoverPart(part.clone(), true)))
                    .on_exit(Message::Panel(PanelMessage::HoverPart(part, false))),
            );
        }
        let body = icara::scrollable(container(rows).padding(iced::Padding {
            left: icara::timeline::GUTTER,
            ..iced::Padding::ZERO
        }));
        icara::collapsible_panel(
            "Parts",
            cx.shared.parts_collapsed,
            Message::Panel(PanelMessage::TogglePartsPanel),
            None,
            body,
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }

    /// Whether the active pick field takes the bodies of pressed Parts rows.
    const fn picks_bodies(&self) -> bool {
        matches!(
            self.active_field,
            Some(PickField::Bodies | PickField::Target | PickField::Tools)
        )
    }

    /// The bodies of the faces and edges selected in the view, in Measure the bodies it picked.
    pub(crate) fn picked_bodies(cx: &ViewCx<'_>) -> Vec<modeling_module::body::BodyId> {
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return Vec::new();
        };
        if state.inbox.pick_mode == PickMode::Measure {
            return state.view.picked_bodies.clone();
        }
        let Some(model) = state
            .view
            .model
            .as_ref()
            .filter(|_| state.inbox.pick_mode == PickMode::Normal)
        else {
            return Vec::new();
        };
        state
            .view
            .selected
            .iter()
            .filter_map(|pick| {
                let face = match pick.kind {
                    SubshapeKind::Face => &pick.name,
                    _ => pick.adjacency.first()?,
                };
                Some(model.0.body_of_face(face)?.id.clone())
            })
            .collect()
    }

    /// The place of the row of `body` in the Parts panel, `None` when no part is that body.
    fn part_place(cx: &ViewCx<'_>, body: &BodyId) -> Option<usize> {
        cx.viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .outbox
            .parts
            .iter()
            .position(|(PartId::Body(part), _)| part == body)
    }

    /// Highlights in the view the part whose row is selected and the one whose row is hovered, also in the Export dialog,
    /// while no draft is open. A hovered row whose part went away or moved under the pointer is
    /// forgotten: its widget then sends no exit, or the exit of another part.
    pub(crate) fn sync_part_highlight(&mut self, cx: &ViewCx<'_>) {
        self.hovered_part
            .take_if(|(body, at)| Self::part_place(cx, body) != Some(*at));
        let shown = Self::draft(cx).is_none();
        let selected = self.body_selected.as_ref().filter(|_| shown);
        let hovered = self
            .hovered_part
            .as_ref()
            .map(|(body, _)| body)
            .filter(|_| shown || self.export.is_some());
        let outlined: Vec<BodyId> = self
            .analysis
            .interference_outlined()
            .filter(|_| self.interfering(cx))
            .into_iter()
            .flatten()
            .filter_map(|piece| match piece {
                PieceId::Body(body) => Some(body.clone()),
                PieceId::Instance(_) => None,
            })
            .collect();
        if cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| {
                s.inbox.selected_body.as_ref() != selected
                    || s.inbox.hovered_body.as_ref() != hovered
                    || s.inbox.outlined_bodies != outlined
            })
        {
            let (selected, hovered) = (selected.cloned(), hovered.cloned());
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.selected_body = selected;
                    s.inbox.hovered_body = hovered;
                    s.inbox.outlined_bodies = outlined;
                });
        }
    }

    /// Whether `part` shows selected, `picked` holding the bodies of the faces and edges selected in the view.
    pub(crate) fn part_row_selected(
        &self,
        cx: &ViewCx<'_>,
        part: &PartId,
        picked: &[modeling_module::body::BodyId],
    ) -> bool {
        match part {
            PartId::Body(body) if self.material.is_some() => self
                .material
                .as_ref()
                .is_some_and(|dialog| dialog.bodies().contains(body)),
            PartId::Body(body) if self.picks_bodies() => {
                Self::draft(cx).is_some_and(|d| match &d.item.operation {
                    ModelingOperation::Pattern(p) => matches!(
                        p.source(),
                        PatternSource::Bodies { bodies, .. } if bodies.contains(body)
                    ),
                    ModelingOperation::Combine(c) => match self.active_field {
                        Some(PickField::Target) => c.target.as_ref() == Some(body),
                        _ => c.tools.contains(body),
                    },
                    ModelingOperation::Split(s) => s.bodies.contains(body),
                    ModelingOperation::Scale(s) => s.bodies.contains(body),
                    _ => false,
                })
            }
            PartId::Body(body) => {
                self.body_selected.as_ref() == Some(body) || picked.contains(body)
            }
        }
    }

    /// Entries of a part's row menu.
    pub(crate) fn part_menu_items(cx: &ViewCx<'_>, part: PartId) -> Vec<icara::MenuItem<Message>> {
        let hidden = Self::part_hidden(cx, &part);
        vec![
            menu_item(
                "Rename",
                Some(Message::Step(StepMessage::StartRename(RenameTarget::Part(
                    part.clone(),
                )))),
            )
            .shortcut("F2"),
            menu_item(
                "Material and color\u{2026}",
                Self::draft(cx)
                    .is_none()
                    .then(|| Message::Material(MaterialMessage::Open(Some(part.clone())))),
            ),
            menu_item(
                if hidden { "Show" } else { "Hide" },
                Some(Message::Panel(PanelMessage::TogglePartVisibility(
                    part.clone(),
                ))),
            )
            .shortcut("H"),
            menu_item(
                if Self::isolated(cx, &part) {
                    "Show all"
                } else {
                    "Isolate"
                },
                (Self::parts(cx).len() > 1)
                    .then(|| Message::Panel(PanelMessage::IsolatePart(part.clone()))),
            ),
            if Self::draft(cx).is_some() {
                menu_item("Flat pattern", None).detail("Close the open dialog first")
            } else if Self::history_tip(cx).is_some() {
                let why = workspace::ReadOnly::HISTORY.short;
                menu_item("Flat pattern", None).detail(why)
            } else {
                let PartId::Body(body) = part.clone();
                menu_item(
                    "Flat pattern",
                    Some(Message::FlatPattern(FlatMessage::Open(body))),
                )
            },
            menu_item(
                "Export\u{2026}",
                Some(Message::Export(crate::export::ExportMessage::Open(Some(
                    part,
                )))),
            ),
        ]
    }

    /// Side panel messages: collapsing the panels, and hiding or selecting parts and steps.
    pub(crate) fn update_panels(&mut self, cx: &mut Cx<'_>, message: PanelMessage) {
        match message {
            PanelMessage::ToggleDesignPanel => {
                cx.shared.design_collapsed = !cx.shared.design_collapsed;
                self.forget_hovered_rows();
            }
            PanelMessage::TogglePartsPanel => {
                cx.shared.parts_collapsed = !cx.shared.parts_collapsed;
                self.forget_hovered_rows();
            }
            PanelMessage::Fold(panel) => cx.shared.look_ups.fold(panel),
            PanelMessage::Open(panel) => cx.shared.look_ups.open(panel),
            PanelMessage::TogglePartVisibility(part) => {
                self.menu = None;
                let hide = !Self::part_hidden(&cx.read(), &part);
                Self::set_parts_hidden(cx, &[(part, hide)]);
            }
            PanelMessage::IsolatePart(part) => {
                self.menu = None;
                Self::isolate(cx, &part);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body))
                if self.picks_bodies() =>
            {
                self.pick_body_row(cx, &body);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body))
                if self.material.is_some() =>
            {
                self.toggle_material_body(body);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body))
                if self.analysis.measuring() =>
            {
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.toggle_measured_body(body);
                    });
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body))
                if self.flat_pattern.is_some() =>
            {
                self.lay_out(&cx.read(), body);
            }
            PanelMessage::SelectPart(modeling_module::body::PartId::Body(body)) => {
                self.blur_tree();
                self.body_selected = Some(body);
            }
            PanelMessage::HoverPart(PartId::Body(body), true) => {
                self.hovered_part = Self::part_place(&cx.read(), &body).map(|at| (body, at));
            }
            PanelMessage::HoverPart(PartId::Body(body), false) => {
                self.hovered_part.take_if(|(hovered, _)| *hovered == body);
            }
            PanelMessage::ToggleStepVisibility(step_id) => {
                self.menu = None;
                let read = cx.read();
                let hidden =
                    Self::session(&read).step_hidden(Self::persistent(&read).steps(), step_id);
                Self::hide_steps(cx, &[step_id], !hidden);
            }
        }
    }
}

/// F2 and H with the keyboard's ring on the row of `part`.
fn part_key(part: &PartId, key: &Key) -> Option<Message> {
    match key.as_ref() {
        Key::Named(Named::F2) => Some(Message::Step(StepMessage::StartRename(RenameTarget::Part(
            part.clone(),
        )))),
        Key::Character("h") => Some(Message::Panel(PanelMessage::TogglePartVisibility(
            part.clone(),
        ))),
        _ => None,
    }
}
