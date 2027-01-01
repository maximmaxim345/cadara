//! The Insert picker: the assembly's own parts, and the project's Part and
//! Assembly documents as on the Projects page, with the ones that would
//! close a loop greyed.

use crate::boundary::{Message, PickerMessage};
use crate::{AssemblyWorkspace, Cx, ViewCx};
use workspace::Read;
use workspace_kit::kinds::Kind;

use assembly_module::build::SourceError;
use assembly_module::session::DraftItem;
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::picking::screen_ray;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, FolderPath, Path as DocPath, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

const INSERT_FILTER_ID: &str = "insert-filter";

/// Checks whether `source` can be placed in the assembly `host`.
///
/// # Errors
///
/// Returns why it can't, as a sentence the app shows.
pub fn placeable(view: &ProjectView, host: DataId, source: DataId) -> Result<(), String> {
    if source == host {
        return Err("An assembly can't be placed in itself".into());
    }
    let owner_name = || {
        view.owner_of(source)
            .and_then(|d| view.open_document(d))
            .map_or_default(|d| d.name().into_owned())
    };
    assembly_module::references::insertable(view, host, source).map_err(|e| match e {
        SourceError::Loop => format!("{} already uses this assembly", owner_name()),
        SourceError::NotInsertable => workspace_kit::documents::inline_host(view, source)
            .map_or_else(
                || "Only parts and assemblies can be placed".into(),
                |(_, part)| format!("{part} belongs to {}", owner_name()),
            ),
        SourceError::Missing => "There is nothing to place".into(),
        e => e.to_string(),
    })
}

/// Where the ray through `at` meets the ground plane, else the plane through the view's center.
fn ground_point(camera: &Camera, at: iced::Point, bounds: iced::Rectangle) -> [f64; 3] {
    let ray = screen_ray(camera, at, bounds);
    let on_ground = -ray.origin.z / ray.dir.z;
    let t = if ray.dir.z.abs() > GRAZING && on_ground > 0.0 {
        on_ground
    } else {
        (camera.target - ray.origin).dot(camera.front()) / ray.dir.dot(camera.front())
    };
    (ray.origin + ray.dir * t).as_dvec3().to_array()
}

/// Least share of the view direction along Z for a ray to meet the ground plane.
const GRAZING: f32 = 0.05;

/// The open Insert picker.
#[derive(Debug, Clone, Default)]
pub struct InsertPicker {
    pub selected: Option<DataId>,
    pub filter: String,
    pub expanded: BTreeSet<DocPath>,
}

impl AssemblyWorkspace {
    /// Why `source` can't be placed in the assembly on screen.
    pub(crate) fn insertable(cx: &ViewCx<'_>, source: DataId) -> Result<(), String> {
        placeable(cx.view, cx.data, source)
    }

    /// The document `Insert` and Enter place: the only one the filter leaves, else the selected one.
    pub(crate) fn chosen(&self, cx: &ViewCx<'_>) -> Option<DataId> {
        let picker = self.picker.as_ref()?;
        let filter = picker.filter.to_lowercase();
        let only = || {
            let own = Self::assembly(cx).parts().iter();
            let own = own.map(|part| (part.name.clone(), part.data));
            let documents = Self::placeable_documents(cx).into_iter();
            let mut left = own
                .chain(documents.map(|(name, data, ..)| (name, data)))
                .filter(|(name, _)| name.to_lowercase().contains(&filter));
            let (_, data) = left.next()?;
            (left.next().is_none() && Self::insertable(cx, data).is_ok()).then_some(data)
        };
        (!filter.is_empty())
            .then(only)
            .flatten()
            .or(picker.selected)
    }

    /// Opens the picker with the caret in its filter, on a touch screen without it, so no
    /// keyboard covers the list.
    pub(crate) fn open_picker(
        &mut self,
        cx: &mut Cx<'_>,
        selected: Option<DataId>,
    ) -> iced::Task<Message> {
        if Self::draft(&cx.read()).is_some() {
            return iced::Task::none();
        }
        self.close_analysis(&cx.read());
        Self::put_together(cx, "place parts");
        workspace_kit::box_select::end_box_next(cx.viewport);
        cx.request(workspace::Request::ShowView);
        self.picker = Some(InsertPicker {
            selected: selected.filter(|d| Self::insertable(&cx.read(), *d).is_ok()),
            ..InsertPicker::default()
        });
        cx.request(workspace::Request::Thumbnails);
        if icara::density::touch() {
            iced::Task::none()
        } else {
            icara::system_keyboard::focus(INSERT_FILTER_ID)
        }
    }

    /// Opens the Insert draft of `source` beside the parts already placed.
    pub(crate) fn insert(&mut self, cx: &mut Cx<'_>, source: DataId) {
        self.insert_at(cx, source, None);
    }

    /// Opens the Insert draft of `source` with its origin on the ground plane under the window point `at`, else beside the parts.
    pub(crate) fn insert_at(&mut self, cx: &mut Cx<'_>, source: DataId, at: Option<iced::Point>) {
        if Self::draft(&cx.read()).is_some()
            || Self::insertable(&cx.read(), source).is_err()
            || cx.refuses(false)
        {
            return;
        }
        self.picker = None;
        self.close_analysis(&cx.read());
        workspace_kit::box_select::end_box_next(cx.viewport);
        let ground = at.and_then(|at| {
            let camera = &cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()?
                .view
                .camera;
            Some(ground_point(camera, at, cx.viewport.bounds()))
        });
        let placement = if let Some(point) = ground {
            Placement {
                translation: point.map(|v| (v * 100.0).round() / 100.0),
                rotation_deg: [0.0; 3],
            }
        } else if let (Some(scene), Some(source)) = (
            self.cache.built_ready(cx.view, self.data),
            self.cache.built_ready(cx.view, source),
        ) {
            assembly_module::build::placement_beside(&scene, Some(&source))
        } else {
            Placement::default()
        };
        let instance = Self::tool(&cx.read()).new_instance(Uuid::new_v4(), source, placement);
        self.placing = at.is_none().then(|| crate::placing::Placing::of(&instance));
        self.open_draft(cx, DraftItem::Instance(instance), true, false);
    }

    pub(crate) fn update_picker(
        &mut self,
        cx: &mut Cx<'_>,
        message: PickerMessage,
    ) -> iced::Task<Message> {
        match message {
            PickerMessage::Open(selected) => return self.open_picker(cx, selected),
            PickerMessage::Select(source) if Self::insertable(&cx.read(), source).is_err() => {}
            PickerMessage::Select(source) => {
                if let Some(picker) = &mut self.picker {
                    picker.selected = Some(source);
                }
            }
            PickerMessage::Insert(source) => self.insert(cx, source),
            PickerMessage::InsertAt(source, at) => self.insert_at(cx, source, Some(at)),
            PickerMessage::Filter(filter) => {
                if let Some(picker) = &mut self.picker {
                    picker.filter = filter;
                }
            }
            PickerMessage::ToggleFolder(folder) => {
                if let Some(picker) = &mut self.picker {
                    if !picker.expanded.remove(&folder) {
                        picker.expanded.insert(folder);
                    }
                }
            }
            PickerMessage::FromFile => {
                self.picker = None;
                cx.request(workspace::Request::ImportFile { data: cx.data });
            }
            PickerMessage::Close => self.picker = None,
        }
        iced::Task::none()
    }

    /// The documents the picker lists, Assemblies and Parts in the order of the project page, with
    /// their folder. Those that can't be placed here, like the open assembly, come last.
    fn placeable_documents(cx: &ViewCx<'_>) -> Vec<(String, DataId, FolderPath, icara::Icon)> {
        let placed = workspace_kit::document_order::Placed::of(cx.view);
        let mut docs: Vec<_> = cx
            .view
            .documents()
            .filter(|d| {
                let placeable =
                    assembly_module::references::insertable(&**cx.view, cx.data, d.primary());
                !matches!(placeable, Err(SourceError::NotInsertable))
            })
            .filter_map(|d| {
                let kind = cx.shared.kinds.of(d.kind()?)?;
                let folder = d.path().map_or(FolderPath::Root, DocPath::parent);
                let group = placed.group(d.kind(), d.primary());
                let listed = (d.name().into_owned(), d.primary(), folder, kind.icon());
                let blocked = Self::insertable(cx, d.primary()).is_err();
                Some(((blocked, group), listed))
            })
            .collect();
        docs.sort_by(|((a_blocked, a_group), a), ((b_blocked, b_group), b)| {
            let order = workspace_kit::document_order::document_order;
            let blocked = a_blocked.cmp(b_blocked);
            blocked.then_with(|| order((*a_group, &a.0), (*b_group, &b.0)))
        });
        docs.into_iter().map(|(_, listed)| listed).collect()
    }

    /// Wide dialog showing the project's tree of documents to insert, with a preview.
    #[expect(clippy::too_many_lines, reason = "one block per part of the dialog")]
    pub(crate) fn insert_picker<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        use iced::widget::{column, container, row, text};
        let picker = self.picker.as_ref()?;
        let selected = self.chosen(cx);
        // Windows that show dialogs as sheets drop the preview.
        let narrow = !matches!(cx.layout.dialog, workspace::DialogPlace::Float { .. });
        // One held sideways has room for few rows, so the title and the file button go beside the filter.
        let low = matches!(cx.layout.dialog, workspace::DialogPlace::Side { .. });
        let project = workspace_kit::ui::library::project_name(cx.path);
        let mut rows = Vec::new();
        let filter = picker.filter.to_lowercase();
        let grouped = Self::own_part_rows(cx, selected, &filter, &project, &mut rows);
        if filter.is_empty() {
            Self::picker_children(cx, picker, &FolderPath::Root, 0, &mut rows);
        } else {
            for (name, data, folder, kind) in Self::placeable_documents(cx)
                .into_iter()
                .filter(|d| d.0.to_lowercase().contains(&filter))
            {
                let location = workspace_kit::ui::library::folder_names(&folder).join(" / ");
                rows.push(Self::picker_row(
                    cx, selected, data, name, kind, 0, location,
                ));
            }
        }
        let preview: iced::Element<'_, Message> = selected.map_or_else(
            || {
                text("Select a document to see it here.")
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
                    .into()
            },
            |data| {
                let kind = cx.view.module_of(data).and_then(|m| cx.shared.kinds.of(m));
                column![
                    icara::thumbnail(
                        cx.thumbnails.get(&data),
                        Kind::placeholder(kind),
                        220.0,
                        150.0
                    ),
                    text(Self::source_name(cx, data)).size(icara::theme::TEXT_ROW)
                ]
                .spacing(8)
                .align_x(iced::Alignment::Center)
                .into()
            },
        );
        let submit = selected.map_or_else(
            || Message::Picker(PickerMessage::Filter(picker.filter.clone())),
            |d| Message::Picker(PickerMessage::Insert(d)),
        );
        let filter = container(
            icara::search_field("Filter documents", &picker.filter)
                .id(INSERT_FILTER_ID)
                .on_input(|t| Message::Picker(PickerMessage::Filter(t)))
                .on_submit(submit)
                .on_escape(Message::Picker(PickerMessage::Close)),
        )
        .width(if narrow {
            iced::Length::Fill
        } else {
            iced::Length::Fixed(220.0)
        });
        let mut list = row![icara::scrollable(column(rows).spacing(2))
            .height(320)
            .width(iced::Length::Fill)]
        .spacing(12);
        if !narrow {
            list = list.push(container(preview).width(240).center_x(240));
        }
        let heading: Option<iced::Element<'_, Message>> = if low {
            Some(icara::heading("Insert").into())
        } else {
            (!grouped).then(|| text(project).size(icara::theme::TEXT_BODY).into())
        };
        let heading =
            heading.map(|heading| container(heading).padding(iced::Padding::ZERO.right(12)));
        let from_file = icara::pill_button(
            "From file\u{2026}",
            Some(Message::Picker(PickerMessage::FromFile)),
        );
        let (beside, below) = if low {
            (Some(from_file), None)
        } else {
            (None, Some(from_file))
        };
        // The heading keeps its slot while the own parts head the list, so the filter keeps its place and its focus.
        let head = row![
            container(heading).width(if narrow {
                iced::Length::Shrink
            } else {
                iced::Length::Fill
            }),
            filter
        ]
        .push(beside.map(|button| container(button).padding(iced::Padding::ZERO.left(8))))
        .align_y(iced::Alignment::Center);
        let footer = icara::action_footer(
            ("Cancel", Some(Message::Picker(PickerMessage::Close))),
            (
                "Insert",
                selected.map(|d| Message::Picker(PickerMessage::Insert(d))),
            ),
        );
        // The list gives up height down to 48 px.
        let body = icara::share_column(
            [Some(head.into()), Some(list.into()), below.map(Into::into)]
                .into_iter()
                .flatten()
                .collect(),
            1,
            0.0,
            48.0,
            10.0,
        );
        let panel = if low {
            icara::untitled_footed_panel(body, footer)
        } else {
            icara::footed_panel("Insert", body, footer)
        };
        Some(
            container(icara::shield(icara::focus::area(
                panel.width(iced::Length::Fill).max_width(720),
                icara::focus::Area::Dialog,
                1,
            )))
            .center(iced::Length::Fill)
            .padding(if low { [4, 16] } else { [16, 16] })
            .into(),
        )
    }

    /// The "In this assembly" group of the assembly's own parts whose name contains `filter`, above the project's documents, `false` when none match.
    fn own_part_rows(
        cx: &ViewCx<'_>,
        selected: Option<DataId>,
        filter: &str,
        project: &str,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) -> bool {
        use iced::widget::{container, text};
        let own: Vec<_> = Self::assembly(cx)
            .parts()
            .iter()
            .filter(|p| p.name.to_lowercase().contains(filter))
            .collect();
        if own.is_empty() {
            return false;
        }
        let heading = |label: String| -> iced::Element<'static, Message> {
            container(
                text(label)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK),
            )
            .padding([4, 8])
            .into()
        };
        rows.push(heading("In this assembly".into()));
        for part in own {
            rows.push(Self::picker_row(
                cx,
                selected,
                part.data,
                part.name.clone(),
                Kind::placeholder(
                    cx.shared
                        .kinds
                        .of(project::ModuleId::from_module::<ModelingModule>()),
                ),
                0,
                String::new(),
            ));
        }
        rows.push(heading(project.to_string()));
        true
    }

    /// Rows of the folders and documents directly in `parent`, and of every expanded folder below it.
    fn picker_children(
        cx: &ViewCx<'_>,
        picker: &InsertPicker,
        parent: &FolderPath,
        depth: usize,
        rows: &mut Vec<iced::Element<'static, Message>>,
    ) {
        let mut folders: Vec<_> = cx
            .view
            .folders()
            .into_iter()
            .filter(|f| f.parent() == *parent)
            .collect();
        folders
            .sort_by(|a, b| workspace_kit::ui::library::name_order(&a.get_name(), &b.get_name()));
        for folder in folders {
            let expanded = picker.expanded.contains(&folder);
            let toggle = Message::Picker(PickerMessage::ToggleFolder(folder.clone()));
            rows.push(icara::file_row(icara::FileRow {
                depth,
                lead: icara::RowLead::Folder {
                    expanded,
                    on_toggle: toggle.clone(),
                },
                name: icara::ellipsized(
                    folder.get_name().into_owned(),
                    icara::theme::TEXT_ROW,
                    f32::INFINITY,
                ),
                meta: String::new(),
                selected: false,
                highlighted: false,
                drop_target: false,
                landing: None,
                on_press: toggle.clone(),
                // A double click also sends two presses, so a third toggle nets one.
                on_double_click: toggle.clone(),
                on_right_press: toggle.clone(),
                on_tap: None,
                on_long_press: None,
                keys: Some(icara::RowKeys {
                    name: folder.get_name().into_owned(),
                    select: None,
                    open: toggle,
                    on_menu: None,
                    leaves_keys: false,
                }),
            }));
            if expanded {
                Self::picker_children(cx, picker, &FolderPath::Path(folder), depth + 1, rows);
            }
        }
        for (name, data, _, kind) in Self::placeable_documents(cx)
            .into_iter()
            .filter(|d| d.2 == *parent)
        {
            rows.push(Self::picker_row(
                cx,
                picker.selected,
                data,
                name,
                kind,
                depth,
                String::new(),
            ));
        }
    }

    /// The row of one document, greyed with the reason when it can't be placed.
    fn picker_row(
        cx: &ViewCx<'_>,
        selected: Option<DataId>,
        data: DataId,
        name: String,
        icon: icara::Icon,
        depth: usize,
        meta: String,
    ) -> iced::Element<'static, Message> {
        let blocked = Self::insertable(cx, data).err();
        let color = icara::theme::ink(blocked.is_none());
        let label = name.clone();
        let name = iced::widget::container(icara::ellipsized(
            name,
            icara::theme::TEXT_ROW,
            f32::INFINITY,
        ))
        .style(move |_| iced::widget::container::Style {
            text_color: Some(color),
            ..iced::widget::container::Style::default()
        });
        let row = icara::file_row(icara::FileRow {
            depth,
            lead: icara::RowLead::Document(icara::thumbnail(
                cx.thumbnails.get(&data),
                icon,
                64.0,
                40.0,
            )),
            name: name.into(),
            meta,
            selected: selected == Some(data),
            highlighted: false,
            drop_target: false,
            landing: None,
            on_press: Message::Picker(PickerMessage::Select(data)),
            on_double_click: Message::Picker(PickerMessage::Insert(data)),
            on_right_press: Message::Picker(PickerMessage::Select(data)),
            on_tap: None,
            on_long_press: None,
            keys: Some(icara::RowKeys {
                name: label,
                select: Some(Message::Picker(PickerMessage::Select(data))),
                open: Message::Picker(PickerMessage::Insert(data)),
                on_menu: None,
                leaves_keys: false,
            }),
        });
        match blocked {
            Some(reason) => icara::tooltip(row, reason),
            None => row,
        }
    }
}
