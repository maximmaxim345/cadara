#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The Drawing workspace: lays views of parts and assemblies out on sheets of paper
//! (`docs/specs/drawings.md`).
//!
//! A view follows what it shows. Its lines are worked out off the drawing thread
//! ([`model_cache::ModelCache::view_lines`]), and the sheet draws the ones it has until newer
//! ones land.

mod boundary;
#[cfg(debug_driver)]
mod debug;
mod dialog;
mod dimension_dialog;
mod dimension_text;
mod explosion;
mod export;
mod failure;
mod layout;
pub mod lines;
mod list_dialog;
mod lists;
mod measured;
mod note_dialog;
mod panels;
mod parts;
pub mod place;
mod section;
mod sheet_dialog;
pub mod sheet_view;
mod sizes;
mod start;
mod thumbnail;
mod title_dialog;
mod tool_help;
mod view_dialog;
mod words;

texts::area!(pub(crate) says, "drawing");

pub use boundary::{DialogMessage, Message};
pub use design_tools::layout::SheetLines;
pub use dialog::List;
pub use dimension_dialog::DimensionMessage;
pub use drawing_module::tool::Refusal;
pub use export::{page_of, ExportMessage, Written};
pub use list_dialog::ListMessage;
pub use sheet_dialog::SheetMessage;
pub use start::start;
pub use view_dialog::ViewMessage;

use drawing_module::{Drawing, DrawingModule};
use project::DataId;
use std::sync::Arc;
use uuid::Uuid;

/// The Drawing workspace's context while it handles a message.
pub type Cx<'a> = workspace::Context<'a, Shared>;
/// The Drawing workspace's context while it is drawn.
pub type ViewCx<'a> = workspace::ViewContext<'a, Shared>;

/// The Drawing workspace of one tab.
pub struct DrawingWorkspace {
    data: DataId,
    cache: Arc<model_cache::ModelCache>,
    lines: lines::Lines,
    dimensions: measured::Dimensions,
    lists: lists::Lists,
    /// The border and the title block of the sheet on screen.
    frame: layout::Framed,
    /// What is wrong with the views of the sheet on screen, `None` for those that are fine.
    troubles: layout::Troubles,
    /// The sheet on screen, the first one while it is `None` or gone.
    sheet: Option<Uuid>,
    /// The other sheets while a PDF file of all of them is about to be written.
    others: Vec<layout::Laid>,
    dialog: Option<dialog::Dialog>,
    export: Option<export::ExportDialog>,
    dialog_height: f32,
    /// Where the view of the open dialog was last placed.
    view_place: Option<boundary::ViewPlace>,
    /// The open menu of a view's row and where it opens.
    menu: Option<(Uuid, iced::Point)>,
}

/// What the tabs of all drawings share.
#[derive(Debug, Default)]
pub struct Shared {
    pub kinds: workspace_kit::kinds::Kinds,
    pub sheets_collapsed: bool,
}

impl DrawingWorkspace {
    #[must_use]
    pub fn new(data: DataId, cache: Arc<model_cache::ModelCache>) -> Self {
        Self {
            data,
            lists: lists::Lists::new(Arc::clone(&cache)),
            cache,
            lines: lines::Lines::default(),
            dimensions: measured::Dimensions::default(),
            frame: layout::Framed::default(),
            troubles: Vec::new(),
            sheet: None,
            others: Vec::new(),
            dialog: None,
            export: None,
            dialog_height: 0.0,
            view_place: None,
            menu: None,
        }
    }

    pub(crate) fn drawing(view: &project::ProjectView, data: DataId) -> &Drawing {
        view.open_data_by_id::<DrawingModule>(data)
            .expect("the tab closes with its data")
            .persistent
    }

    pub(crate) fn sheet<'a>(&self, cx: &ViewCx<'a>) -> Option<&'a drawing_module::Sheet> {
        self.sheet_of(Self::drawing(cx.view, self.data))
    }

    pub(crate) fn document_name(&self, cx: &ViewCx<'_>) -> String {
        workspace_kit::documents::source_name(cx.view, self.data)
    }

    /// The sheet of `drawing` that is on screen, first of all the one the open dialog adds.
    fn sheet_of<'a>(&self, drawing: &'a Drawing) -> Option<&'a drawing_module::Sheet> {
        let new = self.dialog.as_ref().and_then(dialog::Dialog::new_sheet);
        (new.into_iter().chain(self.sheet))
            .find_map(|id| drawing.sheet(id))
            .or_else(|| drawing.sheets().first())
    }
}
