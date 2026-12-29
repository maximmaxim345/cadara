//! Snapshot rows identify the sheet containing each editable object. A row
//! about an unavailable view carries no cached number from a previous model.
use super::{
    dimensions::Projection, Drawing, DrawingModule, Editor, Error, Finite, LengthUnit, ModelCache,
    ProjectView, ProjectionAngle, Sheet,
};
use crate::layout::place::{over, Over};
use design_commands::{text, PAGE_SIZE};
use drawing_module::{Area, Dimension, Note, Scale, Shows, View};
use model_io::dimension::{self, Kind, Measured, Trust, Unmeasured, Writing};
use project::DocumentId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

enum Row<'a> {
    Sheet,
    View(&'a View),
    Note(&'a Note),
    Dimension(&'a Dimension),
}

fn rows(sheet: &Sheet) -> impl Iterator<Item = Row<'_>> {
    std::iter::once(Row::Sheet)
        .chain(sheet.views().iter().map(Row::View))
        .chain(sheet.dimensions().iter().map(Row::Dimension))
        .chain(sheet.notes().iter().map(Row::Note))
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

const fn area(area: Area) -> [[f64; 2]; 2] {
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

fn bounds(row: &mut Value, sheet: &Sheet, area_mm: Area) {
    row["bounds_mm"] = json!(area(area_mm));
    row["collision"] = json!(over(sheet, &area_mm).map(|why| match why {
        Over::Border => "border",
        Over::TitleBlock => "title_block",
    }));
}

pub(super) fn note_area(note: &Note) -> Option<Area> {
    let lines = model_io::sheet::note(note, note.at.map(Finite::get));
    Area::of(lines.iter().flat_map(model_io::page::Text::corners))
}

fn note_row(sheet: &Sheet, note: &Note) -> Value {
    let words = text(&note.text);
    let missing = model_io::font::missing(&words.replace('\n', " "));
    let mut row = json!({"type":"note","note":note.id,"at_mm":note.at.map(Finite::get),"text":words,
        "truncated":note.text.chars().nth(words.chars().count()).is_some(),
        "missing_glyphs":missing.into_iter().take(32).collect::<String>()});
    if let Some(area) = note_area(note) {
        bounds(&mut row, sheet, area);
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
    let at = [0, 1].map(|i| center[i] + measured.anchor[i] + offset[i].get());
    row["at_mm"] = json!(at);
}

fn dimension_row(
    drawing: &Drawing,
    sheet: &Sheet,
    d: &Dimension,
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
    let Some((projection, center)) = placed else {
        return row;
    };
    let writing = Writing {
        unit: drawing.length(),
        decimals: d.decimals,
    };
    let measured = projection
        .looking
        .measure(&projection.model, &d.measures, writing);
    let (trust, export) = match measured.trust {
        Trust::Sure => ("sure", "included"),
        Trust::Repaired => ("repaired", "warning"),
        Trust::Lost(why) => {
            row["reason"] = json!(match why {
                Unmeasured::Gone => "gone",
                Unmeasured::Turned => "turned",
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
    row
}

fn view_row(
    editor: &Editor<'_>,
    sheet: &Sheet,
    view: &View,
    placed: Option<(&Projection, [f64; 2])>,
) -> Value {
    let drawing = editor.drawing;
    let mut row = json!({"type":"view","view":view.id,"hidden":view.hidden,"tangent":view.smooth,
        "centers":view.centers,"scale":view.scale.map_or_else(||json!("inherit"),|s|json!(ratio(s))),
        "effective_scale":drawing.scale_of(view.id).map(ratio),"status":"unavailable"});
    if let Some((source, seen)) = drawing.seen(view.id) {
        row["source_document"] = json!(editor
            .view
            .documents()
            .find(|doc| doc.primary() == source)
            .map(|doc| doc.id));
        row["effective_direction"] =
            json!(seen.direction().map(|d| format!("{d:?}").to_lowercase()));
        row["effective_explosion"] = json!(drawing.explosion(view.id));
    }
    match view.shows {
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
    row
}

/// Project once per view on this page, including its chain of parents.
fn placed<'a>(
    editor: &Editor<'_>,
    sheet: &Sheet,
    id: Uuid,
    known: &'a mut BTreeMap<Uuid, Option<Projection>>,
) -> Option<(&'a Projection, [f64; 2])> {
    let mut parent = Some(id);
    while let Some(key) = parent {
        let (_, v) = editor.drawing.view(key)?;
        known
            .entry(key)
            .or_insert_with(|| editor.project(v).ok())
            .as_ref()?;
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
        .ok_or(Error::Invalid)?
        .persistent;
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    let mut known = BTreeMap::new();
    let mut items = Vec::new();
    let mut next = None;
    let page = drawing
        .sheets()
        .iter()
        .flat_map(|sheet| rows(sheet).map(move |row| (sheet, row)))
        .skip(offset)
        .take(PAGE_SIZE + 1);
    for (sheet, row) in page {
        if items.len() == PAGE_SIZE {
            next = Some(offset + PAGE_SIZE);
            break;
        }
        let mut row = match row {
            Row::Sheet => sheet_row(drawing, sheet, &doc.name()),
            Row::Note(note) => note_row(sheet, note),
            Row::Dimension(d) => dimension_row(
                drawing,
                sheet,
                d,
                placed(&editor, sheet, d.view, &mut known),
            ),
            Row::View(v) => view_row(&editor, sheet, v, placed(&editor, sheet, v.id, &mut known)),
        };
        row["sheet"] = json!(sheet.id);
        items.push(row);
    }
    Ok(json!({"items":items,"next_offset":next}))
}
