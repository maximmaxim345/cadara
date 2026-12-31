//! Optional advice on the proposed drawing. The dependency check still tests
//! every association even when the remaining layout work will not fit.
use super::{dimensions::ProjectionSource, read, Error};
use crate::layout::place::{over, Over};
use drawing_module::{Area, Dimension, Drawing, Finite, Seen, Sheet, View};
use model_cache::{ModelCache, ProjectionBudget};
use model_io::dimension::{Looking, Mark, Measured, Trust};
use model_io::page::Text;
use project::{DataId, DocumentId, ProjectView};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use uuid::Uuid;

const MAX_WARNINGS: usize = 16;
pub(super) const MAX_TEXT_CHECKS: usize = 65_536;
pub(super) const MAX_CHARACTERS: usize = 16_384;
pub(super) const MAX_ANNOTATIONS: usize = 4096;
pub(super) const MAX_SEGMENTS: usize = 262_144;
pub(super) const PROJECTION_BUDGET: ProjectionBudget = ProjectionBudget {
    inputs: 1_000_000,
    looks: 16_000_000,
};

pub(super) struct Label {
    pub view: Uuid,
    pub dimension: Uuid,
    pub bounds: Area,
    corners: [[f64; 2]; 4],
    turn: f64,
}

impl Label {
    // Note lines are horizontal. For a slanted label, test both rectangles'
    // axes so an empty corner of its enclosing box cannot trigger a warning.
    fn overlaps(&self, line: Area) -> bool {
        if !self.bounds.overlaps(&line) {
            return false;
        }
        if self.turn == 0. {
            return true;
        }
        let (sin, cos) = self.turn.sin_cos();
        let local = |[x, y]: [f64; 2]| [x.mul_add(cos, y * sin), y.mul_add(cos, -x * sin)];
        let [x, y] = line.low;
        let [right, top] = line.high;
        let note = [line.low, line.high, [x, top], [right, y]];
        let label = Area::of(self.corners.map(local)).expect("a label has four corners");
        label.overlaps(&Area::of(note.map(local)).expect("a note line has four corners"))
    }
}

#[derive(Default)]
pub(super) struct SheetText {
    labels: Vec<Label>,
    notes: Vec<(Uuid, Vec<Area>)>,
}

impl SheetText {
    pub fn label(&mut self, view: Uuid, dimension: Uuid, text: &Text) {
        let corners = text.corners();
        self.labels.push(Label {
            view,
            dimension,
            bounds: Area::of(corners).expect("a label has four corners"),
            corners,
            turn: text.turn,
        });
    }

    pub fn note(&mut self, note: &drawing_module::Note) -> Option<Area> {
        let lines = model_io::sheet::note(note, note.at.map(Finite::get));
        let mut boxes = Vec::new();
        let bounds = Area::of(lines.iter().flat_map(|line| {
            let corners = line.corners();
            if !line.words().trim().is_empty() {
                boxes.extend(Area::of(corners));
            }
            corners
        }));
        if !boxes.is_empty() {
            self.notes.push((note.id, boxes));
        }
        bounds
    }

    /// Count individual line checks, including misses. Report a pair once
    /// even if a tall label covers more than one line of the same note.
    pub fn check(
        &self,
        remaining: &mut usize,
        mut visit: impl FnMut(&Label, Uuid, Area) -> bool,
    ) -> bool {
        for label in &self.labels {
            for (note, lines) in &self.notes {
                for &line in lines {
                    if *remaining == 0 {
                        return false;
                    }
                    *remaining -= 1;
                    if label.overlaps(line) {
                        if !visit(label, *note, line) {
                            return false;
                        }
                        break;
                    }
                }
            }
        }
        true
    }
}

// As in Mark::points, but never allocate more chords than the layout budget
// allows. An angle can have an arbitrarily distant label in an older drawing.
fn mark_area(mark: &Mark, segments: &mut usize) -> Option<Area> {
    let arrows = mark.arrows.iter().flatten().copied();
    let mut bounds = Area::of(arrows.chain(mark.text.corners()))?;
    for line in &mark.lines {
        let points = line.points_bounded(0.05, *segments + 1)?;
        *segments = segments.checked_sub(points.len().saturating_sub(1).max(1))?;
        bounds = Area::of([bounds.low, bounds.high].into_iter().chain(points))?;
    }
    Some(bounds)
}

pub struct LayoutWarnings<'a> {
    cache: &'a ModelCache,
    view: &'a Arc<ProjectView>,
    budget: ProjectionBudget,
    segments: usize,
    views: usize,
    annotations: usize,
    characters: usize,
    text_checks: usize,
    known: HashMap<ProjectionSource, Option<Area>>,
    rows: Vec<Value>,
    truncated: bool,
}

impl<'a> LayoutWarnings<'a> {
    pub(crate) fn new(cache: &'a ModelCache, view: &'a Arc<ProjectView>) -> Self {
        Self {
            cache,
            view,
            budget: PROJECTION_BUDGET,
            segments: MAX_SEGMENTS,
            views: design_commands::drawing_edit::MAX_VIEWS,
            annotations: MAX_ANNOTATIONS,
            characters: MAX_CHARACTERS,
            text_checks: MAX_TEXT_CHECKS,
            known: HashMap::new(),
            rows: Vec::new(),
            truncated: false,
        }
    }

    pub(crate) const fn sheet<'b>(
        &'b mut self,
        document: DocumentId,
        drawing: &'b Drawing,
        sheet: &'b Sheet,
    ) -> SheetLayout<'b, 'a> {
        SheetLayout {
            layout: self,
            document,
            drawing,
            sheet,
            projected: BTreeMap::new(),
            marks: Vec::new(),
        }
    }

    pub(crate) fn append(mut self, diagnostics: &mut Vec<Value>, limit: usize) {
        let room = limit.saturating_sub(diagnostics.len());
        if self.rows.len() > room || self.truncated {
            self.rows.truncate(room);
            if let Some(last) = self.rows.last_mut() {
                last["truncated"] = json!(true);
            }
        }
        diagnostics.extend(self.rows);
    }
}

struct Projected {
    size: [f64; 2],
    seen: Seen,
    middle: [f64; 2],
}

pub struct SheetLayout<'a, 'b> {
    layout: &'a mut LayoutWarnings<'b>,
    document: DocumentId,
    drawing: &'a Drawing,
    sheet: &'a Sheet,
    projected: BTreeMap<Uuid, Projected>,
    marks: Vec<(Uuid, Uuid, Area, Text)>,
}

impl SheetLayout<'_, '_> {
    pub(crate) fn project(
        &mut self,
        item: &View,
        source: DataId,
        explosion: Option<Uuid>,
        looking: &Looking,
    ) {
        let layout = &mut *self.layout;
        if item
            .side_of()
            .is_some_and(|id| !self.projected.contains_key(&id))
        {
            return;
        }
        if layout.views == 0
            || layout.segments == 0
            || layout.rows.len() == MAX_WARNINGS
            || self.sheet.views().len() > design_commands::drawing_edit::MAX_VIEWS
        {
            self.incomplete();
            return;
        }
        layout.views -= 1;
        let key = ProjectionSource {
            source,
            explosion,
            left_out: looking.left_out.clone(),
            seen: looking.seen,
            smooth: item.smooth,
        };
        let area = layout.known.entry(key.clone()).or_insert_with(|| {
            match key.project(
                layout.cache,
                layout.view,
                &mut layout.budget,
                &mut layout.segments,
            ) {
                Ok((_, area)) => Some(area),
                Err(Error::TooLarge) => {
                    layout.views = 0;
                    None
                }
                Err(_) => None,
            }
        });
        let Some(area) = area else {
            self.incomplete();
            return;
        };
        self.projected.insert(
            item.id,
            Projected {
                size: area.size().map(|n| n * looking.factor),
                seen: looking.seen,
                middle: area.middle().map(|n| n * looking.factor),
            },
        );
    }

    fn incomplete(&mut self) {
        if !self.layout.truncated && self.layout.rows.len() < MAX_WARNINGS {
            self.layout.rows.push(
                json!({"severity":"warning","kind":"drawing_layout_incomplete",
                "document":self.document,"sheet":self.sheet.id}),
            );
        }
        self.layout.truncated = true;
    }

    pub(crate) fn dimension(&mut self, dimension: &Dimension, measured: &Measured) {
        let Some(projection) = self.projected.get(&dimension.view) else {
            return;
        };
        if matches!(measured.trust, Trust::Lost(_)) {
            return;
        }
        if self.layout.annotations == 0 {
            self.incomplete();
            return;
        }
        self.layout.annotations -= 1;
        // The association check measures from the model origin. Translate its
        // mark to the projected middle without measuring the references again.
        let mark = measured
            .mark(dimension.at.map(Finite::get))
            .moved(projection.middle.map(|n| -n));
        if let Some(area) = mark_area(&mark, &mut self.layout.segments) {
            self.marks
                .push((dimension.view, dimension.id, area, mark.text));
        } else {
            self.layout.segments = 0;
            self.incomplete();
        }
    }

    fn warning(&mut self, bounds: Area) -> Option<&mut Value> {
        let collision = over(self.sheet, &bounds)?;
        if self.layout.rows.len() >= MAX_WARNINGS {
            self.layout.truncated = true;
            return None;
        }
        let mut row = json!({"severity":"warning","kind":"drawing_layout",
            "document":self.document,"sheet":self.sheet.id,"bounds_mm":read::area(bounds),
            "collision":read::collision(collision)});
        match collision {
            Over::Border => {
                let border = self.sheet.border();
                row["border_mm"] = json!(read::area(border));
                for (edge, distance) in [
                    ("left", border.low[0] - bounds.low[0]),
                    ("bottom", border.low[1] - bounds.low[1]),
                    ("right", bounds.high[0] - border.high[0]),
                    ("top", bounds.high[1] - border.high[1]),
                ] {
                    if distance > 0. {
                        row["past_border_mm"][edge] = json!(distance);
                    }
                }
            }
            Over::TitleBlock => row["title_block_mm"] = json!(read::area(self.sheet.title_block())),
        }
        self.layout.rows.push(row);
        self.layout.rows.last_mut()
    }

    pub(crate) fn finish(mut self) {
        let centers = if self.projected.is_empty() {
            Vec::new()
        } else {
            self.drawing.places(self.sheet.id, |v| {
                self.projected.get(&v.id).map_or_default(|p| p.size)
            })
        };
        for (id, center) in &centers {
            let Some(projection) = self.projected.get(id) else {
                continue;
            };
            let bounds = Area::around(*center, projection.size);
            let seen = projection.seen;
            let drawing = self.drawing;
            let label =
                read::scale_label_area(drawing.scale_of(*id), self.sheet, *center, projection.size);
            for (area, is_label) in [(Some(bounds), false), (label, true)] {
                let Some(row) = area.and_then(|area| self.warning(area)) else {
                    continue;
                };
                if is_label {
                    row["component"] = json!("scale_label");
                }
                row["view"] = json!(id);
                row["projection_angle"] = json!(read::angle(drawing.angle()));
                row["effective_direction"] = read::effective_direction(seen);
                row["at_mm"] = json!(center);
                if let Some(parent) = drawing.view(*id).and_then(|(_, v)| v.side_of()) {
                    row["parent"] = json!(parent);
                }
            }
        }
        let mut text = SheetText::default();
        for (view, dimension, area, label) in std::mem::take(&mut self.marks) {
            let Some((_, at)) = centers.iter().find(|(id, _)| *id == view) else {
                continue;
            };
            let bounds = Area {
                low: [0, 1].map(|i| area.low[i] + at[i]),
                high: [0, 1].map(|i| area.high[i] + at[i]),
            };
            text.label(view, dimension, &label.moved(*at));
            if let Some(row) = self.warning(bounds) {
                row["view"] = json!(view);
                row["dimension"] = json!(dimension);
            }
        }
        for note in self.sheet.notes() {
            if self.layout.truncated && self.layout.rows.len() == MAX_WARNINGS {
                break;
            }
            let count = note.text.chars().take(self.layout.characters + 1).count();
            if self.layout.annotations == 0 || count > self.layout.characters {
                self.incomplete();
                break;
            }
            self.layout.annotations -= 1;
            self.layout.characters -= count;
            if let Some(row) = text.note(note).and_then(|bounds| self.warning(bounds)) {
                row["note"] = json!(note.id);
            }
        }
        let rows = &mut self.layout.rows;
        if !text.check(&mut self.layout.text_checks, |label, note, line| {
            if rows.len() == MAX_WARNINGS {
                return false;
            }
            rows.push(
                json!({"severity":"warning","kind":"drawing_layout","collision":"text_overlap",
                "document":self.document,"sheet":self.sheet.id,"view":label.view,
                "dimension":label.dimension,"note":note,"label_bounds_mm":read::area(label.bounds),
                "note_bounds_mm":read::area(line)}),
            );
            true
        }) {
            self.incomplete();
        }
    }
}
