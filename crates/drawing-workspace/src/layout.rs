//! A sheet of a drawing laid out with the lines there are, the same on screen and in a thumbnail.

use crate::lines::{Lines, Subject, Trouble};
use crate::sheet_view::{PlacedView, Rail, Sheet, Shown, UNKNOWN};
use drawing_module::{Drawing, Shows, View};
use uuid::Uuid;

/// What is wrong with each view of a sheet, `None` for those that are fine.
pub type Troubles = Vec<(Uuid, Option<Trouble>)>;

/// What the lines of `view` of `drawing` are of.
pub fn subject(drawing: &Drawing, view: &View) -> Option<Subject> {
    let (source, seen) = drawing.seen(view.id)?;
    Some(Subject {
        source,
        seen,
        smooth: view.smooth,
    })
}

/// What the views of `sheet` of `drawing` need lines of.
pub fn wanted(drawing: &Drawing, sheet: &drawing_module::Sheet) -> Vec<(Uuid, Subject)> {
    (sheet.views().iter())
        .filter_map(|view| Some((view.id, subject(drawing, view)?)))
        .collect()
}

impl Lines {
    /// Width and height on paper of `view` of `drawing`, [`UNKNOWN`] until its model is built.
    pub(crate) fn size_on_paper(&self, drawing: &Drawing, view: &View) -> [f64; 2] {
        (subject(drawing, view).zip(drawing.scale_of(view.id)))
            .and_then(|(subject, scale)| self.size_of(subject, scale))
            .unwrap_or(UNKNOWN)
    }

    /// `sheet` of `drawing` with the newest lines there are, dropping the pictures it no longer
    /// shows.
    pub(crate) fn lay_out(
        &mut self,
        drawing: &Drawing,
        sheet: &drawing_module::Sheet,
    ) -> (Sheet, Troubles) {
        let places = drawing.places(sheet.id, |view| self.size_on_paper(drawing, view));
        let mut views: Vec<PlacedView> = Vec::new();
        let mut troubles = Troubles::new();
        for (view, (_, at)) in sheet.views().iter().zip(places) {
            let scale = drawing.scale_of(view.id).unwrap_or(sheet.scale);
            let Some(subject) = subject(drawing, view) else {
                continue;
            };
            let size = self.size_on_paper(drawing, view);
            let rail = match view.shows {
                Shows::Model { .. } => None,
                Shows::Side { of, side, .. } => {
                    views.iter().find(|view| view.id == of).map(|parent| {
                        let (axis, way) = side.toward(drawing.angle());
                        let beside = f64::midpoint(parent.size[axis], size[axis]);
                        Rail {
                            of,
                            axis,
                            way,
                            least: way.mul_add(beside, parent.at[axis]),
                        }
                    })
                }
            };
            let drawn = self.drawn(view.id, subject, scale, view.hidden);
            troubles.push((view.id, drawn.trouble));
            views.push(PlacedView {
                id: view.id,
                at,
                size,
                rail,
                picture: Shown(drawn.picture),
                failed: drawn.trouble.is_some(),
            });
        }
        self.keep_shown();
        let sheet = Sheet {
            id: Some(sheet.id),
            size: sheet.size(),
            views,
        };
        (sheet, troubles)
    }
}
