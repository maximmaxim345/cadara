//! The View dialog: what a view shows and from where, previewed on the sheet until Accept writes it.

use crate::boundary::DialogMessage;
use crate::lines::Trouble;
use crate::panels::note;
use crate::place::{clear_place, Taken};
use crate::sheet_view::UNKNOWN;
use crate::{start, Cx, DrawingWorkspace, Message, ViewCx};
use drawing_module::{
    Direction, DrawingModule, DrawingTransaction, Finite, Shows, View, ViewChange,
};
use iced::widget::{column, container, row, scrollable};
use iced::{Element, Length};
use model_cache::Soon;
use project::{ChangeBuilder, DataId};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::history::KEEPS_CHANGES;

pub const DIRECTIONS: [(&str, Direction); 7] = [
    ("Front", Direction::Front),
    ("Back", Direction::Back),
    ("Top", Direction::Top),
    ("Bottom", Direction::Bottom),
    ("Left", Direction::Left),
    ("Right", Direction::Right),
    ("Iso", Direction::Iso),
];

#[must_use]
pub fn direction_name(direction: Direction) -> &'static str {
    DIRECTIONS
        .iter()
        .find(|(_, known)| *known == direction)
        .map_or("View", |(name, _)| name)
}

/// The inputs of the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub source: Option<DataId>,
    pub direction: Direction,
    /// Where the view lies, `None` for a place clear of the other views.
    pub at: Option<[Finite; 2]>,
}

#[derive(Debug)]
pub struct ViewDialog {
    pub id: Uuid,
    /// The view is not on the sheet yet.
    pub new: bool,
    pub choice: Choice,
    opened: Choice,
    undo: Vec<Choice>,
    redo: Vec<Choice>,
    /// The list of what the view can show is open.
    listing: bool,
}

impl ViewDialog {
    const fn new(id: Uuid, new: bool, choice: Choice) -> Self {
        Self {
            id,
            new,
            choice,
            opened: choice,
            undo: Vec::new(),
            redo: Vec::new(),
            listing: false,
        }
    }

    pub fn set(&mut self, choice: Choice) {
        if choice != self.choice {
            self.undo.push(self.choice);
            self.redo.clear();
            self.choice = choice;
        }
    }

    pub const fn can_step(&self, redo: bool) -> bool {
        !(if redo { &self.redo } else { &self.undo }).is_empty()
    }

    /// Steps through the choices made, `true` when there was one to step to.
    pub fn step(&mut self, redo: bool) -> bool {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(choice) = from.pop() else {
            return false;
        };
        to.push(std::mem::replace(&mut self.choice, choice));
        true
    }

    pub fn title(&self) -> String {
        if self.new {
            "Base view".into()
        } else {
            format!("{} view", direction_name(self.opened.direction))
        }
    }
}

impl DrawingWorkspace {
    /// Opens the dialog for a new view, of what the views on the sheet show.
    pub(crate) fn add_view(&mut self, cx: &mut Cx<'_>) {
        if self.dialog.is_some() {
            return;
        }
        let read = cx.read();
        let shown = Self::drawing(read.view, self.data).sources();
        let documents = Self::drawable(&read);
        let source = match (shown.as_slice(), documents.as_slice()) {
            ([.., last], _) => Some(*last),
            ([], [(_, only, _)]) => Some(*only),
            _ => None,
        };
        let mut dialog = ViewDialog::new(
            Uuid::new_v4(),
            true,
            Choice {
                source,
                direction: Direction::Front,
                at: None,
            },
        );
        dialog.listing = source.is_none();
        self.dialog = Some(dialog);
        cx.request(workspace::Request::ShowView);
    }

    /// Opens the dialog of the view `id`.
    pub(crate) fn edit_view(&mut self, cx: &mut Cx<'_>, id: Uuid) {
        if self.dialog.is_some() {
            return;
        }
        let Some((_, view)) = Self::drawing(cx.view, self.data).view(id) else {
            return;
        };
        if let Shows::Model {
            source,
            direction,
            at,
        } = view.shows
        {
            let choice = Choice {
                source: Some(source),
                direction,
                at: Some(at),
            };
            self.dialog = Some(ViewDialog::new(id, false, choice));
            cx.request(workspace::Request::ShowView);
        }
    }

    pub(crate) fn update_dialog(&mut self, cx: &mut Cx<'_>, message: DialogMessage) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let choice = dialog.choice;
        match message {
            DialogMessage::List => dialog.listing = !dialog.listing,
            DialogMessage::Show(source) => {
                dialog.listing = false;
                dialog.set(Choice {
                    source: Some(source),
                    ..choice
                });
            }
            DialogMessage::From(direction) => dialog.set(Choice {
                direction,
                ..choice
            }),
            DialogMessage::Cancel => self.dialog = None,
            DialogMessage::Accept => self.accept(cx),
        }
    }

    /// Esc in the dialog, which keeps one with changes open.
    pub(crate) fn escape_dialog(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(dialog) = &mut self.dialog else {
            return false;
        };
        if dialog.listing && dialog.choice.source.is_some() {
            dialog.listing = false;
        } else if dialog.choice == dialog.opened {
            self.dialog = None;
        } else {
            cx.request(workspace::Request::Notice(KEEPS_CHANGES.into()));
        }
        true
    }

    /// Why Accept is off.
    fn blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let dialog = self.dialog.as_ref()?;
        let Some(source) = dialog.choice.source else {
            return Some("Pick what the view shows.");
        };
        if cx.view.module_of(source).is_none() {
            return Some("What this view showed was deleted. Pick something else.");
        }
        // The scale of the first sheet comes from what its view shows.
        (self.sheet(cx).is_none() && self.first(cx, dialog.choice).is_none())
            .then_some("It has no shape to draw yet, or is still being built.")
    }

    /// The sheet and view a drawing without sheets starts with.
    fn first(&self, cx: &ViewCx<'_>, choice: Choice) -> Option<(drawing_module::Sheet, View)> {
        let source = choice.source?;
        let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, source) else {
            return None;
        };
        start::first_sheet(source, choice.direction, self.lines.sizes.of(&model)).ok()
    }

    /// The sheet and view the dialog previews before the drawing has a sheet.
    pub(crate) fn previewed_sheet(&self, cx: &ViewCx<'_>) -> Option<(drawing_module::Sheet, View)> {
        let dialog = self.dialog.as_ref().filter(|_| self.sheet(cx).is_none())?;
        let (mut sheet, mut view) = self.first(cx, dialog.choice)?;
        sheet.id = Uuid::nil();
        view.id = dialog.id;
        if let (Some(place), Shows::Model { at, .. }) = (dialog.choice.at, &mut view.shows) {
            *at = place;
        }
        Some((sheet, view))
    }

    /// Where a new view `id` showing `choice` lies on `sheet` until it is dragged.
    pub(crate) fn default_place(
        &self,
        cx: &ViewCx<'_>,
        sheet: &drawing_module::Sheet,
        id: Uuid,
        choice: Choice,
    ) -> [Finite; 2] {
        let Some(source) = choice.source else {
            return start::middle(sheet);
        };
        let size = if self.lines.landed((source, choice.direction)) {
            self.lines.size_of(id)
        } else if let Soon::Built(Ok(model)) = self.cache.built_now(cx.view, source) {
            self.lines.sizes.of(&model).map(|sides| {
                let [width, height, _] = start::extent(sides, choice.direction);
                [width, height].map(|side| side * sheet.scale.factor())
            })
        } else {
            None
        };
        let taken: Vec<_> = (sheet.views().iter())
            .filter_map(|view| match view.shows {
                Shows::Model { at, .. } => Some(Taken {
                    at: at.map(Finite::get),
                    size: self.lines.size_of(view.id).unwrap_or(UNKNOWN),
                }),
                Shows::Side { .. } => None,
            })
            .collect();
        clear_place(sheet.size(), &taken, size.unwrap_or(UNKNOWN))
            .map(|at| Finite::try_from(at).unwrap_or_default())
    }

    fn accept(&mut self, cx: &mut Cx<'_>) {
        if self.blocker(&cx.read()).is_some() {
            return;
        }
        let Some((dialog, source)) =
            (self.dialog.take()).and_then(|d| d.choice.source.map(|source| (d, source)))
        else {
            return;
        };
        let read = cx.read();
        let drawing = read
            .view
            .open_data_by_id::<DrawingModule>(self.data)
            .expect("the tab closes with its data");
        let mut cb = ChangeBuilder::from(&**read.view);
        let mut apply = |change| drawing.apply_persistent(change, &mut cb);
        let Choice { direction, at, .. } = dialog.choice;
        if !dialog.new {
            let mut edit = |change| {
                apply(DrawingTransaction::EditView {
                    id: dialog.id,
                    change,
                });
            };
            if dialog.opened.source != Some(source) {
                edit(ViewChange::SetSource(source));
            }
            if dialog.opened.direction != direction {
                edit(ViewChange::SetDirection(direction));
            }
            if let Some(at) = at.filter(|_| dialog.opened.at != at) {
                edit(ViewChange::SetPlace(at));
            }
            if dialog.choice != dialog.opened {
                cx.commit(cb);
            }
            return;
        }
        let sheet = match self.sheet(&read) {
            Some(sheet) => (
                sheet.id,
                self.default_place(&read, sheet, dialog.id, dialog.choice),
            ),
            None => match self.first(&read, dialog.choice) {
                Some((sheet, _)) => {
                    let place = (sheet.id, start::middle(&sheet));
                    apply(DrawingTransaction::AddSheet(sheet));
                    place
                }
                None => return,
            },
        };
        let view = View {
            id: dialog.id,
            ..View::new(Shows::Model {
                source,
                direction,
                at: at.unwrap_or(sheet.1),
            })
        };
        apply(DrawingTransaction::AddView {
            sheet: sheet.0,
            view,
        });
        cx.commit(cb);
        Self::select(cx, Some(dialog.id));
    }

    /// The parts and assemblies of the project by name, which a view can show.
    pub(crate) fn drawable(cx: &ViewCx<'_>) -> Vec<(String, DataId, icara::Icon)> {
        let own = project::ModuleId::from_module::<DrawingModule>();
        let mut documents: Vec<_> = (cx.view.documents())
            .filter_map(|document| {
                let kind = cx.shared.kinds.of(document.kind()?)?;
                (kind.module() != own).then(|| {
                    (
                        document.name().into_owned(),
                        document.primary(),
                        kind.icon(),
                    )
                })
            })
            .collect();
        documents.sort_by(|a, b| workspace_kit::ui::library::name_order(&a.0, &b.0));
        documents
    }

    pub(crate) fn view_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let dialog = self.dialog.as_ref()?;
        let choice = dialog.choice;
        let name = choice
            .source
            .map(|source| workspace_kit::documents::source_name(cx.view, source));
        let shows = icara::selection_field("Shows", name.clone(), "Pick a part or an assembly")
            .on_activate(Message::Dialog(DialogMessage::List));
        let list = dialog.listing.then(|| {
            let documents = Self::drawable(cx);
            let rows: Vec<Element<'a, Message>> = if documents.is_empty() {
                vec![note("This project has no part or assembly yet.")]
            } else {
                (documents.into_iter())
                    .map(|(name, data, icon)| {
                        icara::tree_row(icara::RowIcon::Icon(icon), name)
                            .selected(choice.source == Some(data))
                            .on_press(Message::Dialog(DialogMessage::Show(data)))
                            .into()
                    })
                    .collect()
            };
            container(scrollable(column(rows)).height(Length::Shrink))
                .max_height(260)
                .style(icara::theme::panel_style)
                .padding(4)
                .into()
        });
        let directions = row(DIRECTIONS.map(|(name, direction)| {
            icara::segment_button(
                name,
                choice.direction == direction,
                Some(Message::Dialog(DialogMessage::From(direction))),
            )
            .into()
        }))
        .wrap();
        let status = self
            .status(dialog.id)
            .zip(name)
            .map(|(trouble, name)| icara::StatusLine::error(trouble.text(&name, cx.view)));
        let body = column![
            icara::drop_below(shows, list),
            icara::caption("Direction", directions)
        ]
        .spacing(8);
        let blocker = self.blocker(cx);
        // The status already says that what it showed is gone.
        let said = self.status(dialog.id) == Some(Trouble::Gone);
        let hint = blocker.filter(|_| !said).map(note);
        // Above the footer, so the inputs stay in place when a line comes or goes.
        let below = (status.is_some() || hint.is_some())
            .then(|| column![icara::status_block(status)].push(hint));
        let content = icara::Dialog::new(dialog.title(), body)
            .hint(below)
            .actions(
                ("Cancel", Some(Message::Dialog(DialogMessage::Cancel))),
                (
                    "Accept",
                    blocker
                        .is_none()
                        .then_some(Message::Dialog(DialogMessage::Accept)),
                ),
            )
            .hold(&dialog.id);
        Some(workspace::Dialog::measured(content, &dialog.id, |size| {
            Message::DialogResized(size.height)
        }))
    }
}
