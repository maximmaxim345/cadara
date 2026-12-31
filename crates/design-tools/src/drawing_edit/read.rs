//! Snapshot rows identify the sheet containing each editable object. A row
//! about an unavailable view carries no cached number from a previous model.
use super::{
    dimensions::Projection,
    input,
    layout::{
        SheetText, MAX_ANNOTATIONS, MAX_CHARACTERS, MAX_SEGMENTS, MAX_TEXT_CHECKS,
        PROJECTION_BUDGET,
    },
    parts::Listed,
    Drawing, DrawingModule, Editor, Error, Finite, LengthUnit, ModelCache, ProjectView,
    ProjectionAngle, Sheet,
};
use crate::layout::place::{over, Over};
use assembly_module::AssemblyModule;
use design_commands::{text, PAGE_SIZE};
use drawing_module::{
    Area, Dimension, DimensionText, Note, PartsTable, Scale, Seen, Shows, Tolerance, View,
};
use model_io::dimension::{self, Kind, Measured, Trust, Unmeasured};
use project::DocumentId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone, Copy)]
enum Row<'a> {
    Sheet,
    View(&'a View),
    Note(&'a Note),
    Dimension(&'a Dimension),
    List(&'a PartsTable),
}

fn rows(sheet: &Sheet) -> impl Iterator<Item = Row<'_>> {
    std::iter::once(Row::Sheet)
        .chain(sheet.views().iter().map(Row::View))
        .chain(sheet.dimensions().iter().map(Row::Dimension))
        .chain(sheet.notes().iter().map(Row::Note))
        .chain(sheet.parts_tables().iter().map(Row::List))
}

pub(super) const fn unit(length: LengthUnit) -> &'static str {
    match length {
        LengthUnit::Millimeters => "mm",
        LengthUnit::Inches => "inch",
    }
}

pub(super) const fn angle(value: ProjectionAngle) -> &'static str {
    match value {
        ProjectionAngle::First => "first",
        ProjectionAngle::Third => "third",
    }
}

const fn ratio(scale: Scale) -> [u32; 2] {
    [scale.paper.get(), scale.model.get()]
}

pub(super) const fn area(area: Area) -> [[f64; 2]; 2] {
    [area.low, area.high]
}

fn sheet_row(drawing: &Drawing, sheet: &Sheet, name: &str) -> Value {
    let title = &sheet.title;
    let shown = if title.title.is_empty() {
        name
    } else {
        &title.title
    };
    let angle = angle(drawing.angle());
    json!({"type":"sheet","name":text(&sheet.name),"paper":model_io::sheet::paper_name(sheet.paper),
        "paper_mm":sheet.size(),"scale":ratio(sheet.scale),"projection_angle":angle,
        "length_unit":unit(drawing.length()),"border_mm":area(sheet.border()),"room_mm":area(sheet.room()),
        "title_block_mm":area(sheet.title_block()),"title_block":{"title":text(&title.title),
        "display_title":text(shown),"number":text(&title.number),"author":text(&title.author),
        "date":text(&title.date),"material":text(&title.material)}})
}

pub(super) const fn collision(why: Over) -> &'static str {
    match why {
        Over::Border => "border",
        Over::TitleBlock => "title_block",
    }
}

fn bounds(row: &mut Value, sheet: &Sheet, area_mm: Area) {
    row["bounds_mm"] = json!(area(area_mm));
    row["collision"] = json!(over(sheet, &area_mm).map(collision));
}

/// Keep the view and its label separate. The empty space beside the label
/// can lie over the title block even when both fit.
pub(super) fn label_area(
    view: &View,
    scale: Option<Scale>,
    sheet: &Sheet,
    center: [f64; 2],
    size: [f64; 2],
) -> Option<Area> {
    let letter = view.section().map(|(letter, _)| letter);
    let label = model_io::sheet::label_below(letter, scale?, sheet.scale, size)?;
    Area::of(label.moved(center).corners())
}

pub(super) fn note_area(note: &Note) -> Option<Area> {
    let lines = model_io::sheet::note(note, note.at.map(Finite::get));
    Area::of(lines.iter().flat_map(model_io::page::Text::corners))
}

fn note_row(sheet: &Sheet, note: &Note, area: Option<Area>) -> Value {
    let words = text(&note.text);
    let missing = model_io::font::missing(&words.replace('\n', " "));
    let mut row = json!({"type":"note","note":note.id,"at_mm":note.at.map(Finite::get),"text":words,
        "truncated":note.text.chars().nth(words.chars().count()).is_some(),
        "missing_glyphs":missing.into_iter().take(32).collect::<String>()});
    if let Some(area) = area {
        bounds(&mut row, sheet, area);
    }
    row
}

/// How many rows of a parts list one row of the inspection holds.
const MAX_LISTED: usize = 64;

/// What a parts list shows, in the order of its numbers.
pub(super) fn list_fields(row: &mut Value, listed: &Listed) {
    let parts = listed.rows.iter().take(MAX_LISTED).map(|part| {
        json!({"number":part.number,"quantity":part.quantity,"name":text(&part.name),
            "material":text(&part.material)})
    });
    row["view"] = json!(listed.view);
    row["parts"] = json!(parts.collect::<Vec<_>>());
    row["part_count"] = json!(listed.rows.len());
    // Those the sheet has no room for.
    row["left_over"] = json!(listed.table.left_over);
    row["bounds_mm"] = json!(listed.table.area().map(area));
    let balloons = listed.balloons.iter().take(MAX_LISTED).map(|balloon| {
        let at = [0, 1].map(|axis| balloon.at[axis] + listed.at[axis]);
        json!({"number":balloon.number,"at_mm":at})
    });
    row["balloon_places"] = json!(balloons.collect::<Vec<_>>());
}

fn list_row(editor: &Editor<'_>, sheet: &Sheet, list: &PartsTable) -> Value {
    let mut row = json!({"type":"parts_list","parts_list":list.id,"view":list.view,
        "at_mm":list.at.map_or_else(||json!("auto"),|at|json!(at.map(Finite::get))),
        "balloons":list.balloons,"status":"unavailable"});
    match editor.listed(sheet, list) {
        Ok(listed) => {
            row["status"] = json!("listed");
            list_fields(&mut row, &listed);
        }
        Err(Error::Design(why)) => row["reason"] = json!(text(&why)),
        Err(_) => {}
    }
    row
}

/// Batch previews and subsequent inspections use the same units and
/// position, including the rounding of the offset stored on the sheet.
pub(super) fn measurement(
    row: &mut Value,
    kind: Kind,
    measured: &Measured,
    center: [f64; 2],
    offset: [Finite; 2],
) {
    let field = match kind {
        Kind::Angle => "value_deg",
        _ => "value_mm",
    };
    row[field] = json!(measured.value());
    row["label"] = json!(measured.words());
    if measured.number() != measured.words() {
        row["measured_label"] = json!(measured.number());
    }
    let at = [0, 1].map(|i| center[i] + measured.anchor[i] + offset[i].get());
    row["at_mm"] = json!(at);
}

/// As the commands take it.
fn tolerance_row(tolerance: &Tolerance, kind: Kind) -> Value {
    let angle = kind == Kind::Angle;
    match tolerance {
        Tolerance::Symmetric(off) if angle => json!({"symmetric_deg":off.get()}),
        Tolerance::Symmetric(off) => json!({"symmetric_mm":off.get()}),
        Tolerance::Limits { upper, lower } if angle => {
            json!({"upper_deg":upper.get(),"lower_deg":lower.get()})
        }
        Tolerance::Limits { upper, lower } => {
            json!({"upper_mm":upper.get(),"lower_mm":lower.get()})
        }
        Tolerance::Fit(code) => json!({"fit":code}),
    }
}

fn dimension_row(
    drawing: &Drawing,
    sheet: &Sheet,
    d: &Dimension,
    text: &mut SheetText,
    placed: Option<(&Projection, [f64; 2])>,
) -> Value {
    let kind = dimension::kind_of(&d.measures);
    let display = if kind == Kind::Angle {
        "deg"
    } else {
        unit(drawing.length())
    };
    let mut row = json!({"type":"dimension","dimension":d.id,"view":d.view,
        "kind":format!("{kind:?}").to_lowercase(),"display_unit":display,
        "decimals":d.decimals.map_or_else(||json!("auto"),|n|json!(n)),
        "offset_mm":d.at.map(Finite::get),"trust":"unavailable","export":"blocked"});
    if let Some(tolerance) = d.applied_tolerance() {
        row["tolerance"] = tolerance_row(tolerance, kind);
    }
    if let Some(own) = &d.text {
        row["text"] = match own {
            DimensionText::Around { before, after } => {
                json!({"before":design_commands::text(before),"after":design_commands::text(after)})
            }
            DimensionText::Instead(own) => json!({"instead":design_commands::text(own)}),
        };
    }
    let Some((projection, center)) = placed else {
        return row;
    };
    let Projection { looking, model, .. } = projection;
    let measured = looking.read(model, d, drawing.length());
    let (trust, export) = match measured.trust {
        Trust::Sure => ("sure", "included"),
        Trust::Repaired => ("repaired", "warning"),
        Trust::PartTurned => {
            row["reason"] = json!("part_turned");
            ("repaired", "warning")
        }
        Trust::Lost(why) => {
            row["reason"] = json!(match why {
                Unmeasured::Gone => "gone",
                Unmeasured::Turned => "turned",
                Unmeasured::LeftOut => "left_out",
                Unmeasured::CutAway => "cut_away",
                Unmeasured::Apart => "apart",
                Unmeasured::Shortened => "shortened",
            });
            ("lost", "omitted")
        }
    };
    row["trust"] = json!(trust);
    row["export"] = json!(export);
    measurement(&mut row, kind, &measured, center, d.at);
    let mark = measured.mark(d.at.map(Finite::get)).moved(center);
    if let Some(area) = Area::of(mark.points()) {
        bounds(&mut row, sheet, area);
    }
    row["label_bounds_mm"] = json!(Area::of(mark.text.corners()).map(area));
    if !matches!(measured.trust, Trust::Lost(_)) {
        text.label(d.view, d.id, &mark.text);
    }
    row
}

pub(super) fn effective_direction(seen: Seen) -> Value {
    json!(seen.direction().map(|d| format!("{d:?}").to_lowercase()))
}

fn view_row(
    editor: &Editor<'_>,
    sheet: &Sheet,
    view: &View,
    placed: Option<(&Projection, [f64; 2])>,
) -> Value {
    let drawing = editor.drawing;
    let scale = drawing.scale_of(view.id);
    let mut row = json!({"type":"view","view":view.id,"hidden":view.hidden,"tangent":view.smooth,
        "centers":view.centers,"center_lines":view.axes,"scale":view.scale.map_or_else(||json!("inherit"),|s|json!(ratio(s))),
        "effective_scale":scale.map(ratio),"status":"unavailable"});
    if let Some((source, seen)) = drawing.seen(view.id) {
        row["source_document"] = json!(editor
            .view
            .documents()
            .find(|doc| doc.primary() == source)
            .map(|doc| doc.id));
        row["effective_direction"] = effective_direction(seen);
        let explosion = drawing.explosion(view.id);
        row["effective_explosion"] = json!(explosion);
        let left_out = drawing.left_out(view.id);
        if !left_out.is_empty() {
            row["left_out"] = json!(left_out);
        }
        if let Some(saved) = explosion.and_then(|id| {
            editor
                .view
                .open_data_by_id::<AssemblyModule>(source)?
                .persistent
                .explosion(id)
        }) {
            row["explosion_name"] = json!(text(&saved.name));
            row["explosion_step_count"] = json!(saved.steps.len());
            row["explosion_trails"] = json!(saved.trails);
        }
    }
    match &view.shows {
        Shows::Model {
            direction,
            at,
            explosion,
            ..
        } => {
            row["direction"] = json!(format!("{direction:?}").to_lowercase());
            row["saved_at_mm"] = json!(at.map(Finite::get));
            row["explosion"] = json!(explosion);
        }
        Shows::Side { of, side, gap } => {
            row["parent"] = json!(of);
            row["side"] = json!(format!("{side:?}").to_lowercase());
            row["gap_mm"] = json!(gap.get());
        }
        Shows::Section {
            of,
            letter,
            cut,
            at,
        } => {
            row["parent"] = json!(of);
            row["letter"] = json!(text(letter));
            row["line_mm"] = json!(cut.line.map(|end| end.map(Finite::get)));
            row["flip"] = json!(cut.flipped);
            if !cut.whole.is_empty() {
                row["whole"] = json!(cut.whole);
            }
            row["saved_at_mm"] = json!(at.map(Finite::get));
        }
    }
    let Some((projection, center)) = placed else {
        return row;
    };
    let frame = projection.looking.frame;
    row["status"] = json!(if projection.model.errors.is_empty() {
        "projected"
    } else {
        "incomplete"
    });
    row["at_mm"] = json!(center);
    row["frame"] =
        json!({"right":frame.right(),"up":frame.up(),"toward_viewer":frame.toward_viewer()});
    bounds(&mut row, sheet, Area::around(center, projection.size));
    if let Some(label) = label_area(view, scale, sheet, center, projection.size) {
        let why = over(sheet, &label).map(collision);
        row["scale_label_bounds_mm"] = json!(area(label));
        row["scale_label_collision"] = json!(why);
        if row["collision"].is_null() {
            row["collision"] = json!(why);
        }
    }
    row
}

/// Project once per view on this page, including its chain of parents.
fn placed<'a>(
    editor: &Editor<'_>,
    sheet: &Sheet,
    id: Uuid,
    known: &'a mut BTreeMap<Uuid, Option<Projection>>,
    mut project: impl FnMut(&View) -> Option<Projection>,
) -> Option<(&'a Projection, [f64; 2])> {
    let mut parent = Some(id);
    while let Some(key) = parent {
        let (_, v) = editor.drawing.view(key)?;
        known.entry(key).or_insert_with(|| project(v)).as_ref()?;
        parent = v.side_of();
    }
    let centers = editor.drawing.places(sheet.id, |v| {
        known
            .get(&v.id)
            .and_then(Option::as_ref)
            .map_or_default(|p| p.size)
    });
    let center = centers.into_iter().find(|(key, _)| *key == id)?.1;
    Some((known.get(&id)?.as_ref()?, center))
}

#[derive(Default)]
struct PageText {
    text: SheetText,
    dimensions: BTreeMap<Uuid, usize>,
    notes: BTreeMap<Uuid, usize>,
}

impl PageText {
    // Reading a note can require labels from earlier pages. Limit extra
    // measurements separately from the work to project their views.
    const MAX_DIMENSIONS: usize = 128;

    // A note and its dimension can be on different pages of the same sheet.
    // Only look up missing counterparts, sharing the page's projection cache.
    fn complete(
        &mut self,
        editor: &Editor<'_>,
        sheet: &Sheet,
        known: &mut BTreeMap<Uuid, Option<Projection>>,
        characters: &mut usize,
    ) -> bool {
        if !self.dimensions.is_empty() {
            for note in sheet.notes().iter().take(MAX_ANNOTATIONS) {
                if self.notes.contains_key(&note.id) {
                    continue;
                }
                let count = note.text.chars().take(*characters + 1).count();
                if count > *characters {
                    return false;
                }
                *characters -= count;
                self.text.note(note);
            }
            if sheet.notes().len() > MAX_ANNOTATIONS {
                return false;
            }
        }
        if self.notes.is_empty() || sheet.dimensions().len() == self.dimensions.len() {
            return true;
        }
        if sheet.views().len() > design_commands::drawing_edit::MAX_VIEWS {
            return false;
        }
        let mut budget = PROJECTION_BUDGET;
        let mut segments = MAX_SEGMENTS;
        let mut complete = sheet.dimensions().len() <= Self::MAX_DIMENSIONS;
        for d in sheet.dimensions().iter().take(Self::MAX_DIMENSIONS) {
            if self.dimensions.contains_key(&d.id) {
                continue;
            }
            let Some((projection, center)) = placed(editor, sheet, d.view, known, |v| {
                editor.project_bounded(v, &mut budget, &mut segments).ok()
            }) else {
                complete = false;
                continue;
            };
            let Projection { looking, model, .. } = projection;
            let measured = looking.read(model, d, editor.drawing.length());
            if !matches!(measured.trust, Trust::Lost(_)) {
                let label = measured.mark(d.at.map(Finite::get)).text.moved(center);
                self.text.label(d.view, d.id, &label);
            }
        }
        complete
    }

    fn flag(&self, items: &mut [Value], remaining: &mut usize, complete: bool) {
        let checked = self.text.check(remaining, |label, note, _| {
            for (index, key, other) in [
                (
                    self.dimensions.get(&label.dimension),
                    "overlapping_note",
                    note,
                ),
                (
                    self.notes.get(&note),
                    "overlapping_dimension",
                    label.dimension,
                ),
            ] {
                if let Some(&index) = index {
                    let row = &mut items[index];
                    if row["collision"].is_null() {
                        row["collision"] = json!("text_overlap");
                    }
                    if row[key].is_null() {
                        row[key] = json!(other);
                    }
                }
            }
            true
        });
        if !checked || !complete {
            for &index in self.dimensions.values().chain(self.notes.values()) {
                items[index]["text_check_incomplete"] = json!(true);
            }
        }
    }
}

/// A page of the saved sheet objects and their projected positions.
///
/// # Errors
/// Returns an error when the document is missing or is not a Drawing.
pub fn read(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    offset: usize,
) -> Result<Value, Error> {
    let doc = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(Error::Stale)?;
    let drawing = view
        .open_data_by_id::<DrawingModule>(doc.primary())
        .ok_or_else(|| input(crate::commands::NO_DRAWING))?
        .persistent;
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    let mut known = BTreeMap::new();
    let mut items = Vec::new();
    let mut page: Vec<_> = drawing
        .sheets()
        .iter()
        .flat_map(|sheet| rows(sheet).map(move |row| (sheet, row)))
        .skip(offset)
        .take(PAGE_SIZE + 1)
        .collect();
    let next = (page.len() > PAGE_SIZE).then(|| offset + PAGE_SIZE);
    page.truncate(PAGE_SIZE);
    let mut remaining = MAX_TEXT_CHECKS;
    let mut characters = MAX_CHARACTERS;
    let project = |v: &View| editor.project(v).ok();
    for group in page.chunk_by(|a, b| a.0.id == b.0.id) {
        let sheet = group[0].0;
        let mut text = PageText::default();
        let mut complete = true;
        for &(_, row) in group {
            let mut item = match row {
                Row::Sheet => sheet_row(drawing, sheet, &doc.name()),
                Row::Note(note) => {
                    text.notes.insert(note.id, items.len());
                    let count = note.text.chars().take(characters + 1).count();
                    let area = if count > characters {
                        complete = false;
                        note_area(note)
                    } else {
                        characters -= count;
                        text.text.note(note)
                    };
                    note_row(sheet, note, area)
                }
                Row::Dimension(d) => {
                    text.dimensions.insert(d.id, items.len());
                    dimension_row(
                        drawing,
                        sheet,
                        d,
                        &mut text.text,
                        placed(&editor, sheet, d.view, &mut known, project),
                    )
                }
                Row::List(list) => list_row(&editor, sheet, list),
                Row::View(v) => view_row(
                    &editor,
                    sheet,
                    v,
                    placed(&editor, sheet, v.id, &mut known, project),
                ),
            };
            item["sheet"] = json!(sheet.id);
            items.push(item);
        }
        if !sheet.notes().is_empty() && !sheet.dimensions().is_empty() {
            complete &= text.complete(&editor, sheet, &mut known, &mut characters);
            text.flag(&mut items, &mut remaining, complete);
        }
    }
    Ok(json!({"items":items,"next_offset":next}))
}
