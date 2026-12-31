//! The parts and assemblies inside placed assemblies: their rows, names and menus, and selecting
//! them. Only the document that places them changes them.

use crate::boundary::{Message, RowMessage};
use crate::panels::{with_tip, RowTarget};
use crate::patterns::ROW_INDENT;
use crate::suggestions::{hide_tile, tile};
use crate::{words, AssemblyWorkspace, Cx, ViewCx};
use assembly_module::tool::pattern::PatternField;
use assembly_module::AssemblyModule;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::pick_list::PickCandidate;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::shared::Shared;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;
use workspace::{Read, Suggestion};
use workspace_kit::documents::{inline_host, occurrence_name, source_name};
use workspace_kit::kinds::Kind;
use workspace_kit::pick_list::Label;

/// The row of the occurrence `index` of `model`, which the assembly `within` places at `path`.
struct InsideRow {
    model: Arc<BuiltModel>,
    index: usize,
    within: DataId,
    path: Vec<Uuid>,
    indent: f32,
}

/// The name of `placed` among the parts of the assembly `within`.
fn name_in(cx: &ViewCx<'_>, within: DataId, placed: &Occurrence) -> String {
    let assembly = cx.view.open_data_by_id::<AssemblyModule>(within);
    let instances = assembly
        .as_ref()
        .map_or_default(|a| a.persistent.instances());
    occurrence_name(cx.view, instances, placed)
}

impl AssemblyWorkspace {
    /// The part or assembly selected inside a placed one, as the instances down to it.
    pub(crate) fn selected_inside(cx: &ViewCx<'_>) -> Option<Vec<Uuid>> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        match &state.view.selected_inside[..] {
            [path] => Some(path.clone()),
            _ => None,
        }
    }

    /// The name of what the instances of `path` place, in the assembly placing it.
    pub(crate) fn placed_name(cx: &ViewCx<'_>, path: &[Uuid]) -> String {
        if let [instance] = path {
            return Self::instance_name(cx, *instance);
        }
        Self::shown_model(cx)
            .and_then(|model| match model.placed_at(path)?.path[..] {
                [.., within, placed] => Some(name_in(cx, within.data, placed)),
                _ => None,
            })
            .unwrap_or_else(|| "Missing part".into())
    }

    /// The name of what the instances of `path` place with the assembly placing it, like
    /// "Bolt 2 in Gearbox 1", without one for an instance of the open assembly.
    pub(crate) fn inside_name(cx: &ViewCx<'_>, path: &[Uuid]) -> String {
        let name = Self::placed_name(cx, path);
        match path {
            [within @ .., _] if !within.is_empty() => {
                format!("{name} in {}", Self::placed_name(cx, within))
            }
            _ => name,
        }
    }

    /// The name of the document that changes what lies at `path` inside a placed assembly.
    pub(crate) fn placing_source(cx: &ViewCx<'_>, path: &[Uuid]) -> String {
        let within = &path[..path.len().saturating_sub(1)];
        Self::shown_model(cx)
            .and_then(|model| Some(model.placed_at(within)?.occurrence().data))
            .map_or_else(|| "its assembly".into(), |data| source_name(cx.view, data))
    }

    /// Why what lies at `path` inside a placed assembly can't be moved, joined or deleted here.
    pub(crate) fn inside_blocker(cx: &ViewCx<'_>, path: &[Uuid]) -> String {
        format!("Change it in {}", Self::placing_source(cx, path))
    }

    /// Says so when Move or Ground is asked of a part inside a placed assembly.
    pub(crate) fn refuse_inside(cx: &mut Cx<'_>) {
        let read = cx.read();
        if let Some(path) = Self::selected_inside(&read) {
            let reason = Self::inside_blocker(&read, &path);
            cx.request(workspace::Request::Notice(reason));
        }
    }

    /// Opens the document of what the instances of `path` place, with `select` of it selected.
    pub(crate) fn open_placed(cx: &mut Cx<'_>, path: &[Uuid], select: Option<Uuid>) {
        let data = Self::shown_model(&cx.read())
            .and_then(|model| Some(model.placed_at(path)?.occurrence().data));
        if let Some((data, document)) = data.and_then(|d| Some((d, cx.view.owner_of(d)?))) {
            cx.request(workspace::Request::OpenTab {
                document,
                data,
                select,
            });
        }
    }

    /// Opens the assembly that places what lies at `path` inside a placed one, with that selected,
    /// so it can be edited in place there.
    pub(crate) fn open_around(cx: &mut Cx<'_>, path: &[Uuid]) {
        if let [within @ .., placed] = path {
            Self::open_placed(cx, within, Some(*placed));
        }
    }

    /// A press on the row of what lies at `path` inside a placed assembly: picks it into Measure,
    /// or the placed assembly into the Parts field of a pattern, while that is open, else selects
    /// it.
    pub(crate) fn select_inside(&mut self, cx: &Cx<'_>, path: Vec<Uuid>) {
        if self.pattern_field == Some(PatternField::Parts) {
            Self::click_part_row(cx, path.first().copied());
            return;
        }
        let measuring = self.analysis.measuring();
        if !measuring {
            self.selected_joint = None;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if measuring {
                    s.toggle_measured_placed(path);
                } else if s.inbox.pick_mode == PickMode::Normal {
                    s.view.selected = Shared::default();
                    s.view.select_placed(path);
                }
            });
    }

    /// Unfolds the rows down to a part the view selected inside a placed assembly.
    pub(crate) fn unfold_to_selection(&mut self, cx: &ViewCx<'_>) {
        let selected = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.view.selected_inside.clone());
        let picked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox
                    .withdraw(|request| matches!(request, ViewRequest::PlacedPicked))
            })
            .unwrap_or_default();
        if picked {
            // The rows of a part picked again may be folded.
            self.shown_inside.clear();
        }
        if selected == self.shown_inside {
            return;
        }
        for path in selected.iter().filter(|p| !self.shown_inside.contains(p)) {
            self.open_inside
                .extend((1..path.len()).map(|depth| path[..depth].to_vec()));
            let built = self.built(cx);
            let copy = built
                .iter()
                .flat_map(|b| b.copies.iter())
                .find(|c| path.first() == Some(&c.id));
            self.open_patterns.extend(copy.map(|c| c.pattern));
        }
        self.shown_inside = selected;
    }

    /// `line`, the row of the instance or copy `id` that sits in by `indent`, with an arrow when
    /// it places an assembly and, while that is unfolded, the rows of what the assembly holds.
    pub(crate) fn row_with_inside<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        id: Uuid,
        indent: f32,
        line: iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let built = self.built(cx);
        let placed = built
            .as_ref()
            .and_then(|b| b.model.occurrences.iter().find(|o| o.id == id));
        let Some(placed) = placed else {
            return vec![beside_arrow(indent, None, line)];
        };
        let path = vec![id];
        let open = self.open_inside.contains(&path);
        let mut inside = Vec::new();
        if open {
            self.push_inside(&mut inside, &path, placed, indent);
        }
        let arrow = (!placed.source.occurrences.is_empty()).then_some((open, path));
        let mut rows = vec![beside_arrow(indent, arrow, line)];
        if !inside.is_empty() {
            let selected = cx
                .viewport
                .state
                .plugin_state::<ModelingViewportState>()
                .map_or_default(|s| s.view.selected_inside.clone());
            let cx = *cx;
            rows.push(icara::rows_in_view(inside.len(), move |at| {
                let row = &inside[at];
                let placed = &row.model.occurrences[row.index];
                let selected = selected.contains(&row.path);
                let line = self.inside_row(&cx, row.within, placed, &row.path, selected);
                let arrow = (!placed.source.occurrences.is_empty())
                    .then(|| (self.open_inside.contains(&row.path), row.path.clone()));
                beside_arrow(row.indent, arrow, line)
            }));
        }
        rows
    }

    /// Adds the rows of what `placed` at `path` holds, and of the unfolded assemblies among it, to
    /// `rows`.
    fn push_inside(
        &self,
        rows: &mut Vec<InsideRow>,
        path: &[Uuid],
        placed: &Occurrence,
        indent: f32,
    ) {
        let indent = indent + ROW_INDENT;
        for (index, within) in placed.source.occurrences.iter().enumerate() {
            let path = [path, &[within.id]].concat();
            let unfolded = self.open_inside.contains(&path).then(|| path.clone());
            rows.push(InsideRow {
                model: Arc::clone(&placed.source),
                index,
                within: placed.data,
                path,
                indent,
            });
            if let Some(path) = unfolded {
                self.push_inside(rows, &path, within, indent);
            }
        }
    }

    /// The row of `placed`, which the assembly `within` places, at `path`.
    fn inside_row<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        within: DataId,
        placed: &Occurrence,
        path: &[Uuid],
        selected: bool,
    ) -> iced::Element<'a, Message> {
        let kind = cx
            .view
            .module_of(placed.data)
            .and_then(|module| cx.shared.kinds.of(module));
        let glyph = Kind::placeholder(kind);
        let own = inline_host(cx.view, placed.data).is_some_and(|(host, _)| host == within);
        let target = RowTarget::Inside(path.to_vec());
        let eye = icara::eye_toggle(
            Self::session(cx).hidden_inside.contains(path),
            Some(Message::Row(RowMessage::ToggleHiddenInside(path.to_vec()))),
        );
        let row = icara::tree_row(
            if own {
                icara::RowIcon::Icon(glyph)
            } else {
                icara::RowIcon::Linked(glyph)
            },
            icara::NameCell::Label(name_in(cx, within, placed)),
        )
        .trailing(eye)
        .selected(selected)
        .picks(self.analysis.measuring())
        .on_press(Message::Row(RowMessage::SelectInside(path.to_vec())))
        .on_double_click(Message::Row(RowMessage::OpenInside(path.to_vec())))
        .on_right_press(move |at| Message::OpenMenu(target.clone(), at));
        with_tip(row, self.placed_material_tip(cx, path, placed.data))
    }

    /// Entries of the menu of a row inside a placed assembly.
    pub(crate) fn inside_menu(cx: &ViewCx<'_>, path: &[Uuid]) -> Vec<icara::MenuItem<Message>> {
        use icara::menu_item;
        let hidden = Self::session(cx).hidden_inside.contains(path);
        let around = menu_item(
            words::assembly_open_named(Self::placing_source(cx, path)),
            Some(Message::Row(RowMessage::OpenAround(path.to_vec()))),
        );
        // Who can only view would not edit it there either.
        let edits = cx.read_only.is_none() && !Self::places_assembly(cx, path);
        let mut items = vec![
            if edits {
                around.detail(words::assembly_edit_there(Self::placed_name(cx, path)))
            } else {
                around
            },
            menu_item(
                words::assembly_open(),
                Some(Message::Row(RowMessage::OpenInside(path.to_vec()))),
            ),
            menu_item(
                if hidden { "Show" } else { "Hide" },
                Some(Message::Row(RowMessage::ToggleHiddenInside(path.to_vec()))),
            ),
        ];
        let reason = Self::inside_blocker(cx, path);
        items.extend(
            ["Move", "Ground", "Delete"].map(|label| menu_item(label, None).detail(&*reason)),
        );
        items
    }

    /// Whether what the instances of `path` place is an assembly.
    fn places_assembly(cx: &ViewCx<'_>, path: &[Uuid]) -> bool {
        Self::shown_model(cx)
            .and_then(|model| {
                Some(
                    !model
                        .placed_at(path)?
                        .occurrence()
                        .source
                        .occurrences
                        .is_empty(),
                )
            })
            .unwrap_or_default()
    }

    /// Open, for the assembly placing the part and for the part, and Hide or Show.
    pub(crate) fn inside_suggestions(cx: &ViewCx<'_>, path: &[Uuid]) -> Vec<Suggestion<Message>> {
        let model = Self::shown_model(cx);
        let kind = |path: &[Uuid]| {
            let data = model.as_ref()?.placed_at(path)?.occurrence().data;
            cx.shared.kinds.of(cx.view.module_of(data)?)
        };
        let within = &path[..path.len().saturating_sub(1)];
        vec![
            tile(
                &words::assembly_open_named(Self::placing_source(cx, path)),
                Kind::placeholder(kind(within)),
                Message::Row(RowMessage::OpenAround(path.to_vec())),
            ),
            tile(
                words::assembly_open(),
                Kind::placeholder(kind(path)),
                Message::Row(RowMessage::OpenInside(path.to_vec())),
            ),
            hide_tile(
                Self::session(cx).hidden_inside.contains(path),
                "Hide",
                "Show",
                RowMessage::ToggleHiddenInside(path.to_vec()),
            ),
        ]
    }

    /// The open pick list as a menu at the held press, on a part inside the part's menu.
    pub(crate) fn pick_list_layer<'a>(
        &self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        if let Some(menu) = self.part_menu_layer(cx) {
            return Some(menu);
        }
        workspace_kit::pick_list::layer(
            cx.viewport,
            |candidates| Self::candidate_labels(cx, candidates),
            Message::PickList,
        )
    }

    /// What the entries of a pick list show: a face or edge with its part, and each part with the
    /// assembly placing it.
    pub(crate) fn candidate_labels(cx: &ViewCx<'_>, candidates: &[PickCandidate]) -> Vec<String> {
        let of = |kind: &'static str, name: &TopoName| {
            let path: Vec<Uuid> = name.instances().collect();
            if path.is_empty() {
                kind.into()
            } else {
                Label::Of(kind, Self::placed_name(cx, &path))
            }
        };
        let labels: Vec<Label> = candidates
            .iter()
            .map(|candidate| match candidate {
                PickCandidate::Pick(hit) if hit.kind == SubshapeKind::Edge => of("Edge", &hit.name),
                PickCandidate::Pick(hit) | PickCandidate::FaceEdges(hit, _) => {
                    of("Face", &hit.name)
                }
                PickCandidate::Placed(path) => Self::inside_name(cx, path).into(),
                PickCandidate::Plane(PlaneCandidate::World(plane)) => {
                    format!("{plane:?} plane").into()
                }
                PickCandidate::Plane(PlaneCandidate::Face(face)) => of("Face", &face.name),
                PickCandidate::Plane(PlaneCandidate::Datum(_)) => "Datum".into(),
                PickCandidate::Body(_) => "Body".into(),
                PickCandidate::Point(..) => "Point".into(),
                PickCandidate::Region(..) => "Region".into(),
                PickCandidate::Curve(..) => "Curve".into(),
            })
            .collect();
        workspace_kit::pick_list::numbered(&labels)
    }

    /// The instances down to what the indices of `at`, like `0/1`, count to: the n-th instance or
    /// copy the assembly places, then the n-th of what that one places.
    #[cfg(debug_driver)]
    pub(crate) fn debug_path(model: &BuiltModel, at: &str) -> Option<Vec<Uuid>> {
        let mut occurrences = &model.occurrences;
        let mut path = Vec::new();
        for index in at.split('/') {
            let placed = occurrences.get(index.parse::<usize>().ok()?)?;
            path.push(placed.id);
            occurrences = &placed.source.occurrences;
        }
        Some(path)
    }

    /// The selection inside placed assemblies, what is hidden there and the unfolded rows, and the open pick list.
    #[cfg(debug_driver)]
    pub(crate) fn inside_dump(
        &self,
        cx: &ViewCx<'_>,
        state: &ModelingViewportState,
    ) -> Vec<String> {
        let names = |paths: &mut dyn Iterator<Item = &Vec<Uuid>>| -> Vec<String> {
            paths.map(|path| Self::inside_name(cx, path)).collect()
        };
        let mut lines = vec![format!(
            "debug dump inside: selected={:?} hidden={:?} unfolded={:?}",
            names(&mut state.view.selected_inside.iter()),
            names(&mut Self::session(cx).hidden_inside.iter()),
            names(&mut self.open_inside.iter()),
        )];
        if let Some(list) = &state.tools.pick_list {
            lines.push(format!(
                "debug dump pick list: at={:?} hovered={:?} {:?}",
                list.at,
                list.hovered,
                Self::candidate_labels(cx, &list.candidates)
            ));
        }
        if let Some(items) = self.part_menu_items(cx) {
            // The first line is the name, the entries follow, with a separator among them.
            let says = |(index, item): (usize, &icara::MenuItem<Message>)| {
                let greyed = index > 0 && !item.is_enabled();
                format!("{}{}", item.label, if greyed { " (greyed)" } else { "" })
            };
            let shown = items.iter().filter(|item| !item.label.is_empty());
            let entries: Vec<String> = shown.enumerate().map(says).collect();
            lines.push(format!("debug dump part menu: {entries:?}"));
        }
        lines
    }
}

/// `line` sitting in by `indent`, beside the arrow unfolding the rows at the path of `arrow`.
fn beside_arrow(
    indent: f32,
    arrow: Option<(bool, Vec<Uuid>)>,
    line: iced::Element<'_, Message>,
) -> iced::Element<'_, Message> {
    use iced::widget::{container, row};
    let inset = |left| iced::Padding {
        left,
        ..iced::Padding::ZERO
    };
    match arrow {
        None => container(line)
            .padding(inset(icara::timeline::GUTTER + indent))
            .into(),
        Some((open, path)) => container(
            row![
                icara::gutter_chevron(open, Message::Row(RowMessage::ToggleInside(path))),
                line,
            ]
            .align_y(iced::Alignment::Center),
        )
        .padding(inset(indent))
        .into(),
    }
}
