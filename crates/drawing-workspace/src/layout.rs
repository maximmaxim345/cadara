//! A sheet of a drawing laid out with the lines there are, the same on screen and in a thumbnail.

use crate::lines::{Lines, Picture, Subject, Trouble};
use crate::lists::Lists;
use crate::measured::Dimensions;
use crate::place::misfit;
use crate::sheet_view::{PlacedDimension, PlacedNote, PlacedView, Sheet, Shown, UNKNOWN};
use crate::DrawingWorkspace;
use drawing_module::{Drawing, Finite, View};
use model_io::page::Page;
use model_io::sheet::{label_below, CutMark, Frame};
use project::ProjectView;
use std::sync::Arc;
use uuid::Uuid;

/// What is wrong with each view of a sheet, `None` for those that are fine.
pub type Troubles = Vec<(Uuid, Option<Trouble>)>;

/// What the views of `sheet` of `drawing` need lines of.
pub fn wanted(drawing: &Drawing, sheet: &drawing_module::Sheet) -> Vec<(Uuid, Subject)> {
    (sheet.views().iter())
        .filter_map(|view| Some((view.id, Subject::of(drawing, view)?)))
        .collect()
}

/// A sheet that isn't on screen as it would show.
#[derive(Debug)]
pub struct Laid {
    pub id: Uuid,
    pub sheet: Sheet,
    frame: Framed,
}

impl Laid {
    pub fn new(id: Uuid, mut sheet: Sheet, made_of: Frame, before: Option<Self>) -> Self {
        let mut frame = before.map_or_default(|before| before.frame);
        frame.put_around(&mut sheet, made_of);
        Self { id, sheet, frame }
    }
}

/// The border and the title block of a sheet, what they were made from and what draws them.
#[derive(Debug, Default)]
pub struct Framed(Option<(Frame, Page, Arc<Picture>)>);

impl Framed {
    /// Puts the border and the title block `made_of` says around `sheet`, drawn anew only once
    /// that changes.
    pub fn put_around(&mut self, sheet: &mut Sheet, made_of: Frame) {
        let frame = match self.0.take() {
            Some(kept) if kept.0 == made_of => kept,
            _ => {
                let page = made_of.page();
                let picture = Arc::new(Picture::around(&page));
                (made_of, page, picture)
            }
        };
        let (_, page, picture) = self.0.insert(frame);
        sheet.frame = Shown(Some(Arc::clone(picture)));
        sheet.texts.clone_from(&page.texts);
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }
}

impl Lines {
    /// Width and height on paper of `view` of `drawing`, [`UNKNOWN`] until its model is built.
    pub(crate) fn size_on_paper(&self, drawing: &Drawing, view: &View) -> [f64; 2] {
        (Subject::of(drawing, view).zip(drawing.scale_of(view.id)))
            .and_then(|(subject, scale)| self.size_of(&subject, scale))
            .unwrap_or(UNKNOWN)
    }

    /// `sheet` of `drawing` with the newest lines there are, and what its dimensions read and its
    /// parts lists number by them.
    /// The border and the title block come from [`Framed`].
    pub(crate) fn lay_out(
        &mut self,
        (dimensions, lists): (&mut Dimensions, &mut Lists),
        project: &Arc<ProjectView>,
        drawing: &Drawing,
        sheet: &drawing_module::Sheet,
    ) -> (Sheet, Troubles) {
        let places = drawing.places(sheet.id, |view| self.size_on_paper(drawing, view));
        let mut views: Vec<PlacedView> = Vec::new();
        let mut troubles = Troubles::new();
        for (view, (_, at)) in sheet.views().iter().zip(places) {
            let scale = drawing.scale_of(view.id).unwrap_or(sheet.scale);
            let Some(subject) = Subject::of(drawing, view) else {
                continue;
            };
            let size = self.size_on_paper(drawing, view);
            let rail = view.side_of().and_then(|of| {
                let parent = views.iter().find(|view| view.id == of)?;
                drawing.rail(view, size, parent.size)
            });
            let drawn = self.drawn(view, &subject, scale);
            let own = (sheet.dimensions().iter()).filter(|dimension| dimension.view == view.id);
            let read = own.filter_map(|dimension| {
                let read = dimensions.read(self, (&subject, scale), drawing.length(), dimension);
                Some(PlacedDimension {
                    id: dimension.id,
                    measured: read?,
                    at: dimension.at.map(Finite::get),
                })
            });
            let read = read.collect();
            let letter = view.section().map(|(letter, _)| letter);
            let cuts = self
                .middle_of(&subject)
                .map(|middle| CutMark::on(sheet, view.id, middle, scale.factor(), size).collect());
            troubles.push((view.id, drawn.trouble));
            views.push(PlacedView {
                id: view.id,
                at,
                size,
                rail,
                label: (drawn.picture.as_ref())
                    .and_then(|_| label_below(letter, scale, sheet.scale, size)),
                cuts: cuts.unwrap_or_default(),
                picture: Shown(drawn.picture),
                dimensions: read,
                balloons: Vec::new(),
                failed: drawn.trouble.is_some(),
                misfit: None,
                gone: view.parent().is_none()
                    && DrawingWorkspace::misses_explosion(project, drawing, view.id),
            });
        }
        let misfits: Vec<_> = (views.iter())
            .map(|view| misfit(sheet.size(), &views, view))
            .collect();
        for (view, misfit) in views.iter_mut().zip(misfits) {
            view.misfit = misfit;
        }
        let lists = lists.lay(project, drawing, sheet, self, &mut views);
        let notes = sheet.notes().iter().map(|note| PlacedNote {
            id: note.id,
            at: note.at.map(Finite::get),
            lines: model_io::sheet::note(note, [0.0; 2]),
        });
        let sheet = Sheet {
            id: Some(sheet.id),
            size: sheet.size(),
            title: Some(sheet.title_block()),
            views,
            notes: notes.collect(),
            lists,
            ..Sheet::default()
        };
        (sheet, troubles)
    }
}
