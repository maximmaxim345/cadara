//! The 3D path dialog: its points, one of them open with its numbers, and their numbers in the view.

use crate::numbers::Number;
use crate::value_box::unfocus;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::path::{Path3d, PathBase, PathPoint, PointValue};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::tool::path::FEWEST_POINTS;
use modeling_module::tool::StepTool;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

/// The scrolling list of points in the floating dialog.
const POINT_LIST: iced::widget::Id = iced::widget::Id::new("path-points");
/// The row of the open point with its numbers.
const OPEN_POINT: iced::widget::Id = iced::widget::Id::new("path-open-point");

/// Radius of the numbered dot on a point in the view.
const DOT_RADIUS: f32 = 10.0;

/// Messages of the 3D path dialog, see `PartWorkspace::update_path`.
#[derive(Debug, Clone)]
pub enum PathMessage {
    /// Shows the numbers of the point and types into its X.
    Open(Uuid),
    /// Puts a new point after the open one and opens it.
    Add,
    Remove(Uuid),
    /// Measures the open point from there, leaving it where it is.
    From(PathBase),
    /// The Own bend radius checkbox of the open point.
    ToggleOwnRadius,
    ToggleClosed,
}

impl PartWorkspace {
    /// The path of the open 3D path dialog.
    fn path_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v Path3d> {
        match &Self::draft(cx)?.item.operation {
            ModelingOperation::Path(path) => Some(path),
            _ => None,
        }
    }

    /// The point of `path` whose numbers the dialog shows: the one opened last, else the last one.
    pub(crate) fn open_point<'p>(&self, path: &'p Path3d) -> Option<&'p PathPoint> {
        self.path_point
            .and_then(|id| path.point(id))
            .or_else(|| path.points.last())
    }

    /// Whether the dialog of `operation` shows a field for `number`, which a closed point's have not.
    pub(crate) fn has_field(&self, operation: &ModelingOperation, number: Number) -> bool {
        match (operation, number) {
            (ModelingOperation::Path(path), Number::PathPoint { point, .. }) => {
                self.open_point(path).is_some_and(|open| open.id == point)
            }
            _ => true,
        }
    }

    /// What a status line calls `number`, with the point it belongs to.
    pub(crate) fn number_name(operation: &ModelingOperation, number: Number) -> String {
        match (operation, number) {
            (ModelingOperation::Path(path), Number::PathPoint { point, .. }) => {
                path.index(point).map_or_else(
                    || number.label().into(),
                    |index| format!("Point {}, {}", index + 1, number.label()),
                )
            }
            _ => number.label().into(),
        }
    }

    const fn open_path_point(&mut self, point: Uuid) {
        self.path_point = Some(point);
        self.number_target = Some(Number::PathPoint {
            point,
            value: PointValue::X,
        });
    }

    /// Makes `edits` one undo step of the dialog, whose fields then show the draft's values.
    fn edit_path(&mut self, cx: &mut Cx<'_>, edits: Vec<ModelingTransaction>) {
        let writes = StepTool::edit(&mut self.dialog.batch, None, edits, false);
        Self::commit_writes(cx, writes);
        self.load_numbers();
    }

    /// Runs `message`, keeping what was typed into a field first.
    pub(crate) fn update_path(
        &mut self,
        cx: &mut Cx<'_>,
        message: PathMessage,
    ) -> iced::Task<Message> {
        let typing = self.number_edit.is_some() || self.focused_number.is_some();
        self.end_typing(cx);
        self.change_path(cx, message);
        if typing {
            unfocus().chain(Self::show_open_point())
        } else {
            Self::show_open_point()
        }
    }

    /// Scrolls the list of a floating dialog to the open point.
    pub(crate) fn show_open_point() -> iced::Task<Message> {
        icara::reveal::reveal(POINT_LIST, OPEN_POINT)
    }

    fn change_path(&mut self, cx: &mut Cx<'_>, message: PathMessage) {
        let read = cx.read();
        let Some(path) = Self::path_draft(&read) else {
            return;
        };
        let Some(open) = self.open_point(path).cloned() else {
            return;
        };
        let (tool, outer) = (Self::tool(&read), Self::outer_parameters(&read));
        match message {
            PathMessage::Open(point) => self.open_path_point(point),
            PathMessage::Add => {
                let new = Uuid::new_v4();
                let edits = tool.add_path_point(open.id, new, &|_| None, &outer);
                self.edit_path(cx, edits);
                self.open_path_point(new);
            }
            PathMessage::Remove(point) => {
                let edits = tool.remove_path_point(point, &outer);
                let neighbor = path.index(point).and_then(|index| {
                    let beside = if index == 0 { 1 } else { index - 1 };
                    path.points.get(beside)
                });
                let next = if point == open.id {
                    neighbor.map(|point| point.id)
                } else {
                    Some(open.id)
                };
                if edits.is_empty() {
                    return;
                }
                self.edit_path(cx, edits);
                if let Some(next) = next {
                    self.open_path_point(next);
                }
            }
            PathMessage::From(base) => {
                let edits = tool.measure_path_point(open.id, base, &|_| None, &outer);
                self.edit_path(cx, edits);
            }
            PathMessage::ToggleOwnRadius => {
                let edits = tool.own_path_radius(open.id, open.radius.is_none(), &outer);
                self.edit_path(cx, edits);
            }
            PathMessage::ToggleClosed => self.edit_draft(cx, |op| {
                if let ModelingOperation::Path(path) = op {
                    path.closed = !path.closed;
                }
            }),
        }
    }

    /// The rows of the 3D path dialog. A sheet shows only the open point, with a way to step
    /// through the others.
    pub(crate) fn path_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        path: &Path3d,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(4);
        let Some(open) = self.open_point(path) else {
            return fields.into();
        };
        let index = path.index(open.id).unwrap_or_default();
        let sheet = !matches!(cx.layout.dialog, workspace::DialogPlace::Float { .. });
        let add = icara::pill_button("+ Add point", Some(Message::Path(PathMessage::Add)));
        if sheet {
            fields = fields.push(Self::point_stepper(path, index));
            fields = fields.push(self.offset_fields(cx, operation, open));
            // A short sheet ends here, so point after point is typed without opening it.
            fields = fields.push(icara::short_end(add));
            fields = fields.push(self.bend_fields(cx, operation, path, open, index));
        } else {
            let resolved = Self::resolved_draft(cx);
            let now = match &resolved {
                Some(ModelingOperation::Path(now)) => now,
                _ => path,
            };
            let mut points = iced::widget::column![].spacing(4);
            for (i, point) in now.points.iter().enumerate() {
                let mut row = icara::selection_field(
                    format!("Point {}", i + 1),
                    Some(Self::point_summary(cx, point, i)),
                    "",
                )
                .active(i == index)
                .on_activate(Message::Path(PathMessage::Open(point.id)));
                if now.points.len() > FEWEST_POINTS {
                    row = row.on_clear(Message::Path(PathMessage::Remove(point.id)));
                }
                if i != index {
                    points = points.push(row);
                    continue;
                }
                let numbers = iced::widget::column![
                    self.offset_fields(cx, operation, open),
                    self.bend_fields(cx, operation, path, open, index),
                ]
                .spacing(4);
                let numbers = iced::widget::container(numbers).padding(iced::Padding {
                    left: 12.0,
                    bottom: 4.0,
                    ..iced::Padding::ZERO
                });
                let open = iced::widget::column![row, numbers].spacing(4);
                points = points.push(iced::widget::container(open).id(OPEN_POINT));
            }
            let below = self.path_wide_fields(cx, operation, path, fields.push(add));
            return Self::points_above(points.into(), below.into());
        }
        self.path_wide_fields(cx, operation, path, fields).into()
    }

    /// `points` over the inputs `below` them, which stay in view while a long list scrolls.
    fn points_above<'a>(
        points: iced::Element<'a, Message>,
        below: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::scrollable::{Direction, Scrollbar};
        let points = iced::widget::scrollable(points)
            .id(POINT_LIST)
            .direction(Direction::Vertical(Scrollbar::new().spacing(4)));
        icara::share_column::share_column(vec![points.into(), below], 0, 0.0, 0.0, 4.0).into()
    }

    /// `fields` with the inputs of the whole path under them.
    fn path_wide_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        path: &Path3d,
        fields: iced::widget::Column<'a, Message>,
    ) -> iced::widget::Column<'a, Message> {
        fields
            .push(self.step_number_field(cx, operation, Number::BendRadius))
            .push(icara::checkbox("Closed", path.closed, |_| {
                Message::Path(PathMessage::ToggleClosed)
            }))
    }

    /// The row of a sheet stepping through the points, with the cross that removes the open one.
    fn point_stepper<'a>(path: &Path3d, index: usize) -> iced::Element<'a, Message> {
        use iced::widget::{row, text};
        let to = |index: Option<usize>| {
            let point = path.points.get(index?)?;
            Some(Message::Path(PathMessage::Open(point.id)))
        };
        let remove = (path.points.len() > FEWEST_POINTS)
            .then(|| Message::Path(PathMessage::Remove(path.points[index].id)));
        row![
            text("Point")
                .size(icara::theme::TEXT_SMALL)
                .width(iced::Length::Fill),
            icara::icon_pill_button(icara::Icon::Back, to(index.checked_sub(1))),
            text(format!("{} of {}", index + 1, path.points.len())).size(icara::theme::TEXT_BODY),
            icara::icon_pill_button(icara::Icon::Forward, to(Some(index + 1))),
            icara::icon_pill_button(icara::Icon::Close, remove),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .into()
    }

    fn offset_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        open: &PathPoint,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(4);
        for value in PointValue::OFFSETS {
            let number = Number::PathPoint {
                point: open.id,
                value,
            };
            fields = fields.push(self.step_number_field(cx, operation, number));
        }
        fields.into()
    }

    /// Where the open point is measured from and its own bend radius, greyed where the path has
    /// neither.
    fn bend_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        path: &Path3d,
        open: &PathPoint,
        index: usize,
    ) -> iced::Element<'a, Message> {
        let from = |label, base| {
            icara::segment_button(
                label,
                index > 0 && open.from == base,
                (index > 0).then_some(Message::Path(PathMessage::From(base))),
            )
        };
        let bends = path.closed || (index > 0 && index + 1 < path.points.len());
        let own = open.radius.is_some();
        let toggle = (bends || own).then_some(|_| Message::Path(PathMessage::ToggleOwnRadius));
        let mut fields = iced::widget::column![
            caption(
                "From",
                iced::widget::row![
                    from("Previous", PathBase::Previous),
                    from("Origin", PathBase::Origin),
                ],
            ),
            icara::checkbox_maybe("Own bend radius", own, toggle),
        ]
        .spacing(4);
        if own {
            let number = Number::PathPoint {
                point: open.id,
                value: PointValue::Radius,
            };
            fields = fields.push(self.step_number_field(cx, operation, number));
        }
        fields.into()
    }

    /// Where a point lies as its row says it, like "Y 60, Z 10 mm".
    fn point_summary(cx: &ViewCx<'_>, point: &PathPoint, index: usize) -> String {
        let from_origin = index == 0 || point.from == PathBase::Origin;
        let unit = Number::BendRadius.unit();
        let offsets: Vec<String> = PointValue::OFFSETS
            .into_iter()
            .filter_map(|value| {
                let offset = value.get(point).filter(|offset| *offset != 0.0)?;
                Some(format!(
                    "{} {}",
                    value.label(),
                    Self::value_text(cx, unit, offset)
                ))
            })
            .collect();
        match (offsets.is_empty(), from_origin) {
            (true, true) => "At the origin".into(),
            (true, false) => "At the point before".into(),
            (false, _) => {
                let from = if index > 0 && from_origin {
                    " from origin"
                } else {
                    ""
                };
                let unit = Self::units(cx).suffix(unit);
                format!("{} {unit}{from}", offsets.join(", "))
            }
        }
    }

    /// The numbers of the drafted path's points on them in the view, a click on one opens it.
    pub(crate) fn path_dots<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let Some(ModelingOperation::Path(path)) = Self::resolved_draft(cx) else {
            return None;
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let open = self.open_point(&path).map(|point| point.id);
        let bounds = cx.viewport.bounds();
        let dots = (path
            .points
            .iter()
            .zip(path.positions(&|_| None))
            .enumerate())
        .filter_map(|(i, (point, at))| {
            let at = state.view.camera.world_to_screen(at, bounds)?;
            Some((at, path_dot(i + 1, point.id, Some(point.id) == open)))
        })
        .collect();
        Some(icara::pinned::pinned(dots))
    }

    /// The `n`-th point of the drafted path, counting from 1, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn debug_path_point(cx: &ViewCx<'_>, n: &str) -> Option<Uuid> {
        let index = n.parse::<usize>().ok()?.checked_sub(1)?;
        Some(Self::path_draft(cx)?.points.get(index)?.id)
    }

    /// The points of the drafted path and where their dots lie, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn dump_path(&self, cx: &ViewCx<'_>, lines: &mut Vec<String>) {
        let Some(ModelingOperation::Path(path)) = Self::resolved_draft(cx) else {
            return;
        };
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let open = self.open_point(&path).and_then(|open| path.index(open.id));
        lines.push(format!(
            "debug dump path: open={:?} radius={} closed={}",
            open.map(|index| index + 1),
            path.radius,
            path.closed
        ));
        let bounds = cx.viewport.bounds();
        for (i, (point, at)) in path
            .points
            .iter()
            .zip(path.positions(&|_| None))
            .enumerate()
        {
            lines.push(format!(
                "debug dump path point: {} at={at:?} from={:?} radius={:?} dot={:?}",
                i + 1,
                point.from,
                point.radius,
                state.view.camera.world_to_screen(at, bounds)
            ));
        }
    }
}

/// The dot of point `number`.
fn path_dot<'a>(number: usize, point: Uuid, open: bool) -> iced::Element<'a, Message> {
    use iced::widget::{button, container, text};
    let label = text(number.to_string())
        .size(icara::theme::TEXT_CAPTION)
        .center();
    button(container(label).center(iced::Length::Fill))
        .style(move |_theme, status| {
            if open {
                icara::theme::armed_style(DOT_RADIUS)
            } else {
                icara::theme::button_style(status, false, 1.2, DOT_RADIUS)
            }
        })
        .padding(0)
        .width(2.0 * DOT_RADIUS)
        .height(2.0 * DOT_RADIUS)
        .on_press(Message::Path(PathMessage::Open(point)))
        .into()
}
