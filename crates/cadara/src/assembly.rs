//! Assembly documents: placement, mates, and the assembly panel.

use crate::dialogs::parse_length;
use crate::{App, Message};
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use std::sync::Arc;
use uuid::Uuid;

impl App {
    /// Commits one change to the open assembly's data.
    pub(crate) fn commit_assembly(
        &mut self,
        record: impl FnOnce(&project::DataView<AssemblyModule>, &mut project::ChangeBuilder),
    ) {
        let Some(assembly_data) = self.assembly_data else {
            return;
        };
        let Some(data) = self
            .project_view
            .open_data_by_id::<AssemblyModule>(assembly_data)
        else {
            return;
        };
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        self.project_view = Arc::new(self.project.create_view(&self.reg).unwrap());
    }

    /// The open assembly's saved state.
    pub(crate) fn assembly(&self) -> Option<assembly_module::persistent_data::PersistentData> {
        let data = self
            .project_view
            .open_data_by_id::<AssemblyModule>(self.assembly_data?)?;
        Some(data.persistent.clone())
    }

    /// The open assembly's session state.
    pub(crate) fn assembly_session(&self) -> assembly_module::session_data::SessionData {
        self.assembly_data
            .and_then(|id| self.project_view.open_data_by_id::<AssemblyModule>(id))
            .map(|d| d.session_data.clone())
            .unwrap_or_default()
    }

    /// Assembly editing: placing, removing, and moving part instances.
    pub(crate) fn update_assembly(&mut self, message: Message) {
        use assembly_module::persistent_data::AssemblyTransaction;
        use assembly_module::session_data::SessionChange as AsmSession;
        match message {
            Message::PlacePart(document) => {
                let id = Uuid::new_v4();
                self.offset_draft = std::array::from_fn(|_| "0".to_string());
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Place { id, document }, cb);
                    data.apply_session(AsmSession::Select(Some(id)), cb);
                });
            }
            Message::RemoveInstance(id) => {
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Remove { id }, cb);
                    data.apply_session(AsmSession::Select(None), cb);
                });
            }
            Message::SelectInstance(id) => {
                let offset = self
                    .assembly()
                    .and_then(|a| a.instances.iter().find(|i| i.id == id).map(|i| i.offset))
                    .unwrap_or_default();
                self.offset_draft = offset.map(|v| format!("{v}"));
                self.commit_assembly(|data, cb| {
                    data.apply_session(AsmSession::Select(Some(id)), cb);
                });
            }
            Message::OffsetDraft(axis, text) => {
                if axis < 3 {
                    self.offset_draft[axis] = text;
                }
            }
            Message::CommitOffset => {
                let Some(id) = self.assembly_session().selected else {
                    return;
                };
                let mut offset = [0.0; 3];
                for (slot, draft) in offset.iter_mut().zip(&self.offset_draft) {
                    if draft.trim().is_empty() {
                        continue;
                    }
                    let Some(value) = parse_length(draft) else {
                        return;
                    };
                    *slot = value;
                }
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::SetOffset { id, offset }, cb);
                });
            }
            _ => {}
        }
    }

    /// Mate editing of the open assembly.
    pub(crate) fn update_mates(&mut self, message: Message) {
        use assembly_module::persistent_data::{AssemblyTransaction, Mate};
        let selected = self.assembly_session().selected;
        let solved_pos = |id: Uuid| {
            self.assembly()
                .map(|a| a.solve_positions())
                .and_then(|solved| solved.iter().find(|(i, _)| *i == id).map(|(_, p)| *p))
        };
        match message {
            Message::AddFixedMate => {
                let Some(instance) = selected else { return };
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Fixed { instance },
                        },
                        cb,
                    );
                });
            }
            Message::FastenTo(base) => {
                let Some(instance) = selected.filter(|i| *i != base) else {
                    return;
                };
                let (Some(pa), Some(pb)) = (solved_pos(base), solved_pos(instance)) else {
                    return;
                };
                let delta = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Fastened {
                                a: base,
                                b: instance,
                                delta,
                            },
                        },
                        cb,
                    );
                });
            }
            Message::DistanceTo(base) => {
                let Some(instance) = selected.filter(|i| *i != base) else {
                    return;
                };
                let axis = self.mate_axis.min(2);
                let value = parse_length(&self.mate_value).or_else(|| {
                    let (pa, pb) = (solved_pos(base)?, solved_pos(instance)?);
                    Some(pb[axis] - pa[axis])
                });
                let Some(value) = value else { return };
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(
                        AssemblyTransaction::Constrain {
                            id: Uuid::new_v4(),
                            mate: Mate::Distance {
                                a: base,
                                b: instance,
                                axis,
                                value,
                            },
                        },
                        cb,
                    );
                });
            }
            Message::MateAxis(axis) => self.mate_axis = axis.min(2),
            Message::MateValue(text) => self.mate_value = text,
            Message::RemoveMate(id) => {
                self.commit_assembly(|data, cb| {
                    data.apply_persistent(AssemblyTransaction::Unconstrain { id }, cb);
                });
            }
            _ => {}
        }
    }

    /// Left floating panel of an open assembly: placed instances with
    /// offsets, and the parts available to place.
    pub(crate) fn assembly_panel(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text, text_input};

        let assembly = self.assembly().unwrap_or_default();
        let selected = self.assembly_session().selected;
        let doc_name = |id: project::DocumentId| {
            self.project_view
                .open_document(id)
                .map_or_else(|| "missing".to_string(), |d| d.name().into_owned())
        };
        let mut list = column![].spacing(4);
        if assembly.instances.is_empty() {
            list = list.push(text("No parts placed yet").size(13));
        }
        for instance in &assembly.instances {
            let is_selected = selected == Some(instance.id);
            list = list.push(
                row![
                    icara::tool_button(
                        doc_name(instance.document),
                        is_selected,
                        Some(Message::SelectInstance(instance.id)),
                    )
                    .width(iced::Length::Fill),
                    icara::icon_button("\u{2715}", Some(Message::RemoveInstance(instance.id))),
                ]
                .spacing(2)
                .align_y(iced::Alignment::Center),
            );
            if is_selected {
                let field = |axis: usize, label| {
                    text_input(label, &self.offset_draft[axis])
                        .on_input(move |v| Message::OffsetDraft(axis, v))
                        .on_submit(Message::CommitOffset)
                        .size(13)
                        .width(56)
                };
                list = list.push(
                    row![
                        field(0, "x"),
                        field(1, "y"),
                        field(2, "z"),
                        icara::pill_button("Apply", Some(Message::CommitOffset)),
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                );
                list = self.mates_section(list, &assembly, instance.id, &doc_name);
            }
        }
        list = list.push(text("Place part").size(12));
        for doc in self.project_view.documents() {
            if doc.open_data_by_type::<ModelingModule>().next().is_none() {
                continue;
            }
            let (id, name) = (doc.id, doc.name().into_owned());
            list = list.push(icara::pill_button(name, Some(Message::PlacePart(id))));
        }
        icara::panel("Assembly", list)
            .width(icara::SIDE_PANEL_WIDTH)
            .into()
    }

    /// Mates of the selected instance plus the buttons creating new ones.
    pub(crate) fn mates_section<'a>(
        &'a self,
        mut list: iced::widget::Column<'a, Message>,
        assembly: &assembly_module::persistent_data::PersistentData,
        selected: Uuid,
        doc_name: &impl Fn(project::DocumentId) -> String,
    ) -> iced::widget::Column<'a, Message> {
        use assembly_module::persistent_data::Mate;
        use iced::widget::{row, text};

        let instance_name = |id: Uuid| {
            assembly
                .instances
                .iter()
                .find(|i| i.id == id)
                .map_or_else(|| "?".to_string(), |i| doc_name(i.document))
        };
        for entry in assembly
            .mates
            .iter()
            .filter(|entry| entry.mate.involves(selected))
        {
            let label = match &entry.mate {
                Mate::Fixed { .. } => "Fixed in place".to_string(),
                Mate::Fastened { a, .. } => format!("Fastened to {}", instance_name(*a)),
                Mate::Distance { a, axis, value, .. } => {
                    format!(
                        "{} {value:.3} from {}",
                        ["x", "y", "z"][(*axis).min(2)],
                        instance_name(*a)
                    )
                }
            };
            list = list.push(
                row![
                    text(label).size(12).width(iced::Length::Fill),
                    icara::icon_button("\u{2715}", Some(Message::RemoveMate(entry.id))),
                ]
                .spacing(2)
                .align_y(iced::Alignment::Center),
            );
        }
        list = list.push(text("Mate").size(12));
        list = list.push(icara::pill_button(
            "Fix in place",
            Some(Message::AddFixedMate),
        ));
        let axis_row = row![
            icara::segment_button("x", self.mate_axis == 0, Some(Message::MateAxis(0))),
            icara::segment_button("y", self.mate_axis == 1, Some(Message::MateAxis(1))),
            icara::segment_button("z", self.mate_axis == 2, Some(Message::MateAxis(2))),
            iced::widget::text_input("distance", &self.mate_value)
                .on_input(Message::MateValue)
                .size(13)
                .width(64),
        ]
        .spacing(2)
        .align_y(iced::Alignment::Center);
        list = list.push(axis_row);
        for other in assembly.instances.iter().filter(|i| i.id != selected) {
            list = list.push(
                row![
                    text(doc_name(other.document))
                        .size(12)
                        .width(iced::Length::Fill),
                    icara::pill_button("Fasten", Some(Message::FastenTo(other.id))),
                    icara::pill_button("Dist", Some(Message::DistanceTo(other.id))),
                ]
                .spacing(3)
                .align_y(iced::Alignment::Center),
            );
        }
        list
    }
}
