//! The 3D path dialog: its points, one of them open with its numbers, and their numbers in the view.

use crate::draft::DraftBatch;
use crate::numbers::Number;
use crate::selection::PickField;
use crate::value_box::unfocus;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use modeling_module::operation::path::{BuiltPath, Path3d, PathBase, PathPoint, PointValue};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::placement::Placement;
use modeling_module::session_data::StepDraft;
use modeling_module::step_error::WalkError;
use modeling_module::tool::path::FEWEST_POINTS;
use modeling_module::tool::StepTool;
use modeling_workspace::viewport::manipulator::{Handle, Manipulator, Moved, DOT_PX};
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

/// The scrolling list of points in the floating dialog.
const POINT_LIST: iced::widget::Id = iced::widget::Id::new("path-points");
/// The row of the open point with its numbers.
const OPEN_POINT: iced::widget::Id = iced::widget::Id::new("path-open-point");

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
    /// Opens the point and starts or stops picking the point of the model it is measured from.
    PickBase(Uuid),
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

    /// Where the points picked into the open path lie, `None` for one that is gone.
    pub(crate) fn picked_at(cx: &ViewCx<'_>) -> impl Fn(&PointRef) -> Option<[f64; 3]> {
        let model = Self::shown_model(cx);
        let step = Self::draft(cx).map(|draft| draft.item.id);
        move |point| {
            let model = model.as_ref()?;
            // A later step may have cut off what the path was built on.
            let built = model.paths.iter().find(|(id, _)| Some(*id) == step);
            let held = |(_, path): &(Uuid, BuiltPath)| {
                let found = path.picked.iter().find(|(base, _)| base.is_same(point));
                found.map(|(_, at)| *at)
            };
            built
                .and_then(held)
                .or_else(|| model.point_at(point).map(Into::into))
        }
    }

    /// Whether the open point of the path takes the next point picked.
    fn picks_base(&self) -> bool {
        self.active_field == Some(PickField::PathBase)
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
        let picking = self.picks_base();
        if picking {
            self.deactivate_field(cx);
        }
        let read = cx.read();
        let Some(path) = Self::path_draft(&read) else {
            return;
        };
        let Some(open) = self.open_point(path).cloned() else {
            return;
        };
        let (tool, outer) = (Self::tool(&read), Self::outer_parameters(&read));
        let picked = Self::picked_at(&read);
        match message {
            PathMessage::Open(point) => self.open_path_point(point),
            PathMessage::PickBase(point) => {
                if point != open.id {
                    self.open_path_point(point);
                }
                if !picking || point != open.id {
                    self.activate_field(cx, PickField::PathBase);
                }
            }
            PathMessage::Add => {
                let new = Uuid::new_v4();
                let edits = tool.add_path_point(open.id, new, &picked, &outer);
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
                let edits = tool.measure_path_point(open.id, base, &picked, &outer);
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

    /// Measures the open point from the point just picked, which ends picking.
    pub(crate) fn take_path_base(&mut self, cx: &mut Cx<'_>) {
        let picked = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                std::mem::take(&mut s.view.picked_points)
            });
        let read = cx.read();
        let base = picked
            .into_iter()
            .flatten()
            .filter_map(|pick| pick.reference())
            .rfind(|point| Self::path_reads(&read, point));
        let Some(open) = Self::path_draft(&read).and_then(|path| self.open_point(path)) else {
            return;
        };
        let Some(base) = base else {
            self.read_picks = None;
            return;
        };
        let base = Self::model_in_view(&read).with_neighbors(&base);
        let picked = Self::picked_at(&read);
        let outer = Self::outer_parameters(&read);
        let edits =
            Self::tool(&read).measure_path_point(open.id, PathBase::Point(base), &picked, &outer);
        self.edit_path(cx, edits);
        self.deactivate_field(cx);
    }

    /// Whether `point` comes from a step before the open path.
    fn path_reads(cx: &ViewCx<'_>, point: &PointRef) -> bool {
        Self::draft(cx).is_some_and(|draft| {
            let step = point.step();
            step != draft.item.id && !draft.steps_from(&Self::steps(cx)).contains(&step)
        })
    }

    /// The point of `path` whose picked one is gone, which `error` reports.
    pub(crate) fn failed_path_point(
        cx: &ViewCx<'_>,
        error: &WalkError,
        path: &Path3d,
    ) -> Option<Uuid> {
        let picked = Self::picked_at(cx);
        let index = match error {
            WalkError::PathPoint { point, .. } => point.checked_sub(1),
            _ => path.points.iter().position(|point| {
                point
                    .from
                    .picked()
                    .is_some_and(|base| picked(base).is_none())
            }),
        };
        Some(path.points.get(index?)?.id)
    }

    /// The arrows on the open point of the drafted `path`, `None` while it takes a pick.
    pub(crate) fn path_manipulator(
        &self,
        cx: &ViewCx<'_>,
        step: Uuid,
        path: &Path3d,
    ) -> Option<Manipulator> {
        if self.picks_base() {
            return None;
        }
        let open = self.open_point(path)?;
        let at = path.positions(&Self::picked_at(cx))[path.index(open.id)?];
        Some(Manipulator {
            step,
            placement: Placement {
                translation: open.offset,
                rotation_deg: [0.0; 3],
            },
            pivot: std::array::from_fn(|i| at[i] - open.offset[i]),
            plane: None,
            touch_sized: true,
            point: true,
        })
    }

    /// Moves the open point where its arrow or dot was dragged, one draft undo step per drag.
    pub(crate) fn drag_path_point(&mut self, cx: &mut Cx<'_>, moved: &Moved) {
        if moved.first {
            self.end_typing(cx);
        }
        self.begin_manipulator_drag(&cx.read(), moved);
        let read = cx.read();
        let Some(open) = Self::path_draft(&read)
            .and_then(|path| self.open_point(path))
            .map(|open| open.id)
        else {
            return;
        };
        let (tool, outer) = (Self::tool(&read), Self::outer_parameters(&read));
        if moved.first || self.path_drag.as_ref().is_none_or(|held| held.id() != open) {
            self.path_drag = tool.hold_path_point(open, &outer);
        }
        let Some(held) = &self.path_drag else {
            return;
        };
        let onto = (moved.onto.as_ref())
            .filter(|point| Self::path_reads(&read, point))
            .map(|point| Self::model_in_view(&read).with_neighbors(point));
        let refused = moved.onto.is_some() && onto.is_none();
        let edits = tool.drag_path_point(held, moved.placement.translation, onto, &outer);
        if refused {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view.point_hover = None);
        }
        if let Handle::Arrow(i) = moved.handle {
            self.number_target = Some(Number::PathPoint {
                point: open,
                value: PointValue::OFFSETS[i],
            });
        }
        let writes = StepTool::edit(
            &mut self.dialog.batch,
            Some(DraftBatch::Placement),
            edits,
            false,
        );
        Self::commit_writes(cx, writes);
        self.load_numbers();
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
        let picking = self.picks_base();
        let to_point = picking || open.from.picked().is_some();
        // The first point has none before it, so the origin is all it is measured from.
        let from = |label, base: PathBase, held: bool| {
            icara::segment_button(
                label,
                held && !to_point,
                Some(Message::Path(PathMessage::From(base))),
            )
        };
        let mut bases = iced::widget::row![];
        if index > 0 {
            bases = bases.push(from(
                "Previous",
                PathBase::Previous,
                open.from == PathBase::Previous,
            ));
        }
        bases = bases
            .push(from(
                "Origin",
                PathBase::Origin,
                index == 0 || open.from == PathBase::Origin,
            ))
            .push(icara::segment_button(
                "Point",
                to_point,
                Some(Message::Path(PathMessage::PickBase(open.id))),
            ));
        let bends = path.closed || (index > 0 && index + 1 < path.points.len());
        let own = open.radius.is_some();
        let toggle = (bends || own).then_some(|_| Message::Path(PathMessage::ToggleOwnRadius));
        let mut fields = iced::widget::column![caption("From", bases)].spacing(4);
        if to_point {
            fields = fields.push(Self::base_field(cx, open, index, picking));
        }
        fields = fields.push(icara::checkbox_maybe("Own bend radius", own, toggle));
        if own {
            let number = Number::PathPoint {
                point: open.id,
                value: PointValue::Radius,
            };
            fields = fields.push(self.step_number_field(cx, operation, number));
        }
        fields.into()
    }

    /// The field holding the point of the model the open point is measured from.
    fn base_field<'a>(
        cx: &ViewCx<'_>,
        open: &PathPoint,
        index: usize,
        picking: bool,
    ) -> iced::Element<'a, Message> {
        let base = open.from.picked();
        let lost = base.is_some_and(|base| Self::picked_at(cx)(base).is_none());
        let without = if index == 0 {
            PathBase::Origin
        } else {
            PathBase::Previous
        };
        icara::selection_field(
            "Point",
            base.map(|base| Self::point_label(cx, base)),
            "Pick a point",
        )
        .error((lost && !picking).then_some("This point is no longer in the model."))
        .active(picking)
        .on_activate(Message::Path(PathMessage::PickBase(open.id)))
        .on_clear(Message::Path(PathMessage::From(without)))
        .into()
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
        let base = point.from.picked().map(|base| Self::point_label(cx, base));
        match (offsets.is_empty(), base) {
            (true, Some(base)) => base,
            (true, None) if from_origin => "At the origin".into(),
            (true, None) => "At the point before".into(),
            (false, base) => {
                let from = match base {
                    Some(base) => format!(" from {base}"),
                    None if index > 0 && from_origin => " from origin".into(),
                    None => String::new(),
                };
                let unit = Self::units(cx).suffix(unit);
                format!("{} {unit}{from}", offsets.join(", "))
            }
        }
    }

    /// The numbers of the drafted path's points on them in the view, a click on one opens it.
    /// The open point's and every one while a point is picked leave the press to the view.
    pub(crate) fn path_dots<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        let Some(ModelingOperation::Path(path)) = Self::resolved_draft(cx) else {
            return None;
        };
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
        let open = self.open_point(&path).map(|point| point.id);
        let bounds = cx.viewport.bounds();
        let picking = self.picks_base();
        let at = path.positions(&Self::picked_at(cx));
        let dots = (path.points.iter().zip(at).enumerate())
            .filter_map(|(i, (point, at))| {
                let at = state.view.camera.world_to_screen(at, bounds)?;
                let open = Some(point.id) == open;
                let press = (!open && !picking).then_some(point.id);
                Some((at, path_dot(i + 1, press, open)))
            })
            .collect();
        Some(icara::pinned::pinned(dots))
    }

    /// Picks the base of the open point, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn debug_pick_base(&self, cx: &ViewCx<'_>) -> Option<Message> {
        let open = self.open_point(Self::path_draft(cx)?)?;
        Some(Message::Path(PathMessage::PickBase(open.id)))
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
        let at = path.positions(&Self::picked_at(cx));
        for (i, (point, at)) in path.points.iter().zip(at).enumerate() {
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

/// The dot of point `number`, which a press opens unless it is left to the view.
fn path_dot<'a>(number: usize, press: Option<Uuid>, open: bool) -> iced::Element<'a, Message> {
    use iced::widget::{button, container, text};
    let label = text(number.to_string())
        .size(icara::theme::TEXT_CAPTION)
        .center();
    let style = move |status| {
        if open {
            icara::theme::armed_style(DOT_PX)
        } else {
            icara::theme::button_style(status, false, 1.2, DOT_PX)
        }
    };
    let label = container(label).center(iced::Length::Fill);
    if let Some(point) = press {
        button(label)
            .style(move |_theme, status| style(status))
            .padding(0)
            .width(2.0 * DOT_PX)
            .height(2.0 * DOT_PX)
            .on_press(Message::Path(PathMessage::Open(point)))
            .into()
    } else {
        let style = style(button::Status::Active);
        container(label)
            .style(move |_theme| container::Style {
                text_color: Some(style.text_color),
                background: style.background,
                border: style.border,
                ..container::Style::default()
            })
            .width(2.0 * DOT_PX)
            .height(2.0 * DOT_PX)
            .into()
    }
}
