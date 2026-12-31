//! What stands on a sheet of a drawing: its border, its title block, the lines of its views and its
//! notes (`docs/specs/drawings.md`).

use crate::dimension::{Mark, HEIGHT};
use crate::font;
use crate::page::{plain, Arrow, Line, Page, Pen, Text};
use drawing_module::{
    Area, Cut, Dimension, Drawing, Finite, LengthUnit, Note, Paper, ProjectionAngle, Scale, Sheet,
    TITLE_BLOCK,
};
use uuid::Uuid;
use view_lines::{Curve2, LineKind, ViewLine};

/// How far, in millimeters of the model, a chord may lie from the curve it stands for in the box
/// around a view.
const BOX_CHORD: f64 = 0.002;
/// Millimeters between a line of the title block and the text beside it.
const INSET: f64 = 1.5;
/// Heights of capitals in millimeters, after ISO 3098: the name of a field, its text and the title.
const CAPTION: f64 = 1.8;
const VALUE: f64 = 2.5;
const TITLES: [f64; 2] = [5.0, 3.5];
/// Millimeters between a view and the label below it.
const SCALE_GAP: f64 = 2.5;
/// Millimeters between two hatch lines.
const HATCHING: f64 = 2.5;
/// Millimeters between the lines of a title in two.
const LEADING: f64 = 5.5;
/// Circles whose middles and radii are closer than this, in millimeters, are the same.
const SAME_CIRCLE: f64 = 1e-3;
/// Axes in line on paper but for this many millimeters are drawn as one.
const SAME_AXIS: f64 = 0.01;
/// Millimeters a center mark and an axis reach past what they are of.
const PAST: f64 = 2.0;
/// Millimeters between the lines of a note.
const NOTE_LEADING: f64 = 6.0;
/// The smallest text that prints well.
const SMALLEST: f64 = 1.8;

/// The name of `paper` as standards write it, `None` for a size of its own.
#[must_use]
pub const fn paper_name(paper: Paper) -> Option<&'static str> {
    Some(match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
        Paper::AnsiA => "ANSI A",
        Paper::AnsiB => "ANSI B",
        Paper::AnsiC => "ANSI C",
        Paper::AnsiD => "ANSI D",
        Paper::AnsiE => "ANSI E",
        Paper::Custom { .. } => return None,
    })
}

/// How a view draws `line`, `None` when it leaves it out. It draws hidden lines when `hidden`.
#[must_use]
pub const fn pen(line: &ViewLine, hidden: bool) -> Option<Pen> {
    match (line.hidden, line.kind) {
        // [`axes`] draws an axis past what it is around, and dashed smooth edges and trails would
        // only clutter the view. Hatching ends where its cut does.
        (_, LineKind::Axis) | (true, LineKind::Smooth | LineKind::Trail | LineKind::Hatch) => None,
        (false, LineKind::Smooth) => Some(Pen::Smooth),
        (false, LineKind::Trail) => Some(Pen::Trail),
        (false, LineKind::Hatch) => Some(Pen::Hatch),
        (false, _) => Some(Pen::Visible),
        (true, _) if hidden => Some(Pen::Hidden),
        (true, _) => None,
    }
}

/// The box around the visible ones of `lines`, whose middle is that of their view. It leaves out
/// hidden lines and axes, so showing them moves nothing.
///
/// # Panics
/// If the segment count exceeds the address space.
#[must_use]
pub fn seen(lines: &[ViewLine]) -> Area {
    let mut remaining = usize::MAX;
    seen_bounded(lines, &mut remaining).expect("the segment count fits the address space")
}

/// Like [`seen`], charging each view to a shared segment budget before layout.
///
/// Count the chords used to measure a curve and at least one segment for
/// every line, even one the box leaves out. Return `None` without changing
/// the budget if the view will not fit.
pub fn seen_bounded(lines: &[ViewLine], remaining: &mut usize) -> Option<Area> {
    let mut left = *remaining;
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for line in lines {
        let left_out = matches!(
            line.kind,
            LineKind::Smooth | LineKind::Axis | LineKind::Hatch
        );
        if line.hidden || left_out {
            let count = match &line.curve {
                Curve2::Polyline(points) => points.len().saturating_sub(1).max(1),
                _ => 1,
            };
            left = left.checked_sub(count)?;
            continue;
        }
        let points = line
            .curve
            .points_bounded(BOX_CHORD, left.saturating_add(1))?;
        left = left.checked_sub(points.len().saturating_sub(1).max(1))?;
        for point in points {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis]);
                high[axis] = high[axis].max(point[axis]);
            }
        }
    }
    if low[0] > high[0] {
        (low, high) = ([0.0; 2], [0.0; 2]);
    }
    *remaining = left;
    Some(Area { low, high })
}

/// A sheet with nothing on it yet.
#[must_use]
pub fn blank(sheet: &Sheet) -> Page {
    Page {
        size: sheet.size(),
        ..Page::default()
    }
}

/// The view of `lines` drawn with its middle `at` and `factor` millimeters of paper for one of the
/// model, each with the line it draws, with its hidden lines when `hidden`.
pub fn view(
    lines: &[ViewLine],
    factor: f64,
    at: [f64; 2],
    hidden: bool,
) -> impl Iterator<Item = (&ViewLine, Line)> {
    let middle = seen(lines).middle();
    let place = move |point: [f64; 2]| {
        [0, 1].map(|axis| (point[axis] - middle[axis]).mul_add(factor, at[axis]))
    };
    lines.iter().filter_map(move |line| {
        let pen = pen(line, hidden)?;
        let curve = match &line.curve {
            Curve2::Line(ends) => Curve2::Line(ends.map(place)),
            Curve2::Polyline(points) => {
                Curve2::Polyline(points.iter().copied().map(place).collect())
            }
            &Curve2::Arc {
                center,
                radius,
                start,
                sweep,
            } => Curve2::Arc {
                center: place(center),
                radius: radius * factor,
                start,
                sweep,
            },
            &Curve2::Ellipse {
                center,
                major,
                ratio,
                start,
                sweep,
            } => Curve2::Ellipse {
                center: place(center),
                major: major.map(|along| along * factor),
                ratio,
                start,
                sweep,
            },
        };
        Some((line, Line { pen, curve }))
    })
}

/// The middles and radii of the whole circles that `lines` draw face on, the largest first. Those
/// behind material count when they are to be `hidden`, drawn dashed.
#[must_use]
pub fn circles(lines: &[ViewLine], hidden: bool) -> Vec<([f64; 2], f64)> {
    /// A circle, how much of it there is and whether any of that is drawn.
    type Seen = ([f64; 2], f64, f64, bool);
    let mut circles: Vec<Seen> = Vec::new();
    for line in lines.iter().filter(|line| line.kind != LineKind::Smooth) {
        let Curve2::Arc {
            center,
            radius,
            sweep,
            ..
        } = line.curve
        else {
            continue;
        };
        let drawn = pen(line, hidden).is_some();
        let same = |known: &&mut Seen| {
            let apart = (known.0[0] - center[0]).hypot(known.0[1] - center[1]);
            apart < SAME_CIRCLE && (known.1 - radius).abs() < SAME_CIRCLE
        };
        match circles.iter_mut().find(same) {
            Some(known) => {
                known.2 += sweep.abs();
                known.3 |= drawn;
            }
            None => circles.push((center, radius, sweep.abs(), drawn)),
        }
    }
    circles.retain(|(_, _, sweep, drawn)| *drawn && *sweep > std::f64::consts::TAU - 1e-3);
    circles.sort_by(|a, b| b.1.total_cmp(&a.1));
    (circles.into_iter())
        .map(|(center, radius, ..)| (center, radius))
        .collect()
}

/// Marks in the middles of the [`circles`] of `lines`, placed like [`view`] does. Of circles
/// around one middle the largest gets the mark.
#[must_use]
pub fn centers(lines: &[ViewLine], factor: f64, at: [f64; 2], hidden: bool) -> Vec<Line> {
    let mut marked: Vec<[f64; 2]> = Vec::new();
    let middle = seen(lines).middle();
    let mut marks = Vec::new();
    for (center, radius) in circles(lines, hidden) {
        let near =
            |other: &[f64; 2]| (other[0] - center[0]).hypot(other[1] - center[1]) < SAME_CIRCLE;
        if marked.iter().any(near) {
            continue;
        }
        marked.push(center);
        let place = [0, 1].map(|axis| (center[axis] - middle[axis]).mul_add(factor, at[axis]));
        marks.extend(center_mark(place, radius * factor));
    }
    marks
}

/// The axes among `lines` of the holes and round bodies seen from the side.
///
/// They are placed like [`view`] does, a little longer than what is around them, also those behind
/// material. Axes in line that reach each other are one, such as those of a bolt and its hole.
#[must_use]
pub fn axes(lines: &[ViewLine], factor: f64, at: [f64; 2]) -> Vec<Line> {
    /// The way a line runs, how far it passes the origin and its stretches along that way.
    type Along = ([f64; 2], f64, Vec<[f64; 2]>);
    let middle = seen(lines).middle();
    let mut ways: Vec<Along> = Vec::new();
    for line in lines.iter().filter(|line| line.kind == LineKind::Axis) {
        let Curve2::Line(ends) = line.curve else {
            continue;
        };
        let [from, to] =
            ends.map(|end| [0, 1].map(|axis| (end[axis] - middle[axis]).mul_add(factor, at[axis])));
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = along[0].hypot(along[1]);
        if length < SAME_CIRCLE {
            continue;
        }
        // Up, and to the right for a level one, so two in line run the same way.
        let back = along[1] < -SAME_CIRCLE * length
            || (along[1] <= SAME_CIRCLE * length && along[0] < 0.0);
        let way = along.map(|side| if back { -side } else { side } / length);
        let reach = |end: [f64; 2]| end[0].mul_add(way[0], end[1] * way[1]);
        let off = from[0].mul_add(way[1], -from[1] * way[0]);
        let (low, high) = (reach(from).min(reach(to)), reach(from).max(reach(to)));
        let stretch = [low - PAST, high + PAST];
        let same = |known: &&mut Along| {
            (known.0[0] - way[0]).hypot(known.0[1] - way[1]) < SAME_CIRCLE
                && (known.1 - off).abs() < SAME_AXIS
        };
        match ways.iter_mut().find(same) {
            Some((.., stretches)) => stretches.push(stretch),
            None => ways.push((way, off, vec![stretch])),
        }
    }
    let mut axes = Vec::new();
    for (way, off, mut stretches) in ways {
        stretches.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut joined: Vec<[f64; 2]> = Vec::new();
        for stretch in stretches {
            match joined.last_mut().filter(|last| stretch[0] <= last[1]) {
                Some(last) => last[1] = last[1].max(stretch[1]),
                None => joined.push(stretch),
            }
        }
        axes.extend(joined.into_iter().map(|ends| Line {
            pen: Pen::Axis,
            curve: Curve2::Line(ends.map(|end| {
                [
                    end.mul_add(way[0], off * way[1]),
                    end.mul_add(way[1], -off * way[0]),
                ]
            })),
        }));
    }
    axes
}

/// A cross in the middle of a circle of `radius` with a line past the circle on every side, or one
/// large cross where there is no room for that.
fn center_mark(at: [f64; 2], radius: f64) -> impl Iterator<Item = Line> {
    const CROSS: f64 = 1.5;
    const SPACE: f64 = 1.0;
    let end = radius + PAST;
    let pieces = if radius > 2.0f64.mul_add(SPACE, CROSS) {
        vec![
            [-CROSS, CROSS],
            [CROSS + SPACE, end],
            [-CROSS - SPACE, -end],
        ]
    } else {
        vec![[-end, end]]
    };
    [0, 1].into_iter().flat_map(move |axis| {
        let line = move |ends: [f64; 2]| {
            let ends = ends.map(|along| {
                let mut place = at;
                place[axis] += along;
                place
            });
            Line {
                pen: Pen::Center,
                curve: Curve2::Line(ends),
            }
        };
        pieces.clone().into_iter().map(line)
    })
}

/// The lines of `note` as they stand on the sheet when it starts `at` a place.
#[must_use]
pub fn note(note: &Note, at: [f64; 2]) -> Vec<Text> {
    (note.text.lines())
        .scan(at[1], |y, words| {
            let text = Text::new([at[0], *y], HEIGHT, words);
            *y -= NOTE_LEADING;
            Some(text)
        })
        .filter(|text| !text.words().is_empty())
        .collect()
}

/// What stands below a view of `size` whose middle is the origin.
///
/// It is the `letter` of a section, as in "A-A", and the scale `own` as ISO 5455 has it where the
/// title block of the `sheet` names another one. `None` with neither.
#[must_use]
pub fn label_below(letter: Option<&str>, own: Scale, sheet: Scale, size: [f64; 2]) -> Option<Text> {
    let across =
        |paper: Scale, model: Scale| u64::from(paper.paper.get()) * u64::from(model.model.get());
    let scale = (across(own, sheet) != across(sheet, own)).then(|| scale_name(own));
    let name = letter.map(|letter| format!("{letter}-{letter}"));
    let height = if name.is_some() { HEIGHT } else { VALUE };
    let words = match (name, scale) {
        (Some(name), Some(scale)) => format!("{name} ({scale})"),
        (name, scale) => name.or(scale)?,
    };
    let at = [
        font::width(&words, height) / -2.0,
        -size[1] / 2.0 - SCALE_GAP - height,
    ];
    Some(Text::new(at, height, &words))
}

/// Millimeters of the model between two hatch lines of a section at `scale`.
#[must_use]
pub fn hatch_spacing(scale: Scale) -> f64 {
    HATCHING / scale.factor()
}

/// What shows on a view where a section cuts it: a line across, an arrow at each end that points
/// the way the section looks, and its letter beside each. From the middle of the view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CutMark {
    pub lines: Vec<Line>,
    pub arrows: Vec<Arrow>,
    pub letters: Vec<Text>,
}

impl CutMark {
    /// That of the section with this `letter` on the view it cuts, which has `size` on paper and
    /// shows `middle` of the model in its middle, `factor` millimeters of paper for one of the
    /// model. `None` for a line without length.
    #[must_use]
    pub fn of(
        letter: &str,
        cut: &Cut,
        middle: [f64; 2],
        factor: f64,
        size: [f64; 2],
    ) -> Option<Self> {
        /// Past the view, and of that the thick end.
        const OVER: f64 = 8.0;
        const THICK: f64 = 6.0;
        /// The length of an arrow with its head, the length of the head and half of its width.
        const SHAFT: f64 = 7.0;
        const HEAD: [f64; 2] = [3.5, 0.9];
        /// From the end of the line to the middle of the letter, and its height.
        const BESIDE: f64 = 4.0;
        const LETTER: f64 = 5.0;
        let [along, look] = cut.ways()?;
        let drawn = cut
            .line
            .map(|end| [0, 1].map(|axis| (end[axis].get() - middle[axis]) * factor));
        let from = drawn[0];
        let on = |far: f64, ahead: f64| {
            [0, 1].map(|axis| {
                let at = along[axis].mul_add(far, from[axis]);
                look[axis].mul_add(ahead, at)
            })
        };
        let [low, high] =
            crossed(from, along, size).unwrap_or_else(|| [0.0, cut.length() * factor]);
        let mut mark = Self::default();
        let mut line = |pen, ends| {
            let curve = Curve2::Line(ends);
            mark.lines.push(Line { pen, curve });
        };
        line(Pen::Cut, [on(low - OVER, 0.0), on(high + OVER, 0.0)]);
        for (end, out) in [(low, -1.0_f64), (high, 1.0)] {
            let end = out.mul_add(OVER, end);
            let [length, half] = HEAD;
            line(
                Pen::CutEnd,
                [on(end, 0.0), on(out.mul_add(-THICK, end), 0.0)],
            );
            line(Pen::CutEnd, [on(end, 0.0), on(end, SHAFT - length)]);
            mark.arrows.push([
                on(end, SHAFT),
                on(end + half, SHAFT - length),
                on(end - half, SHAFT - length),
            ]);
            let [x, y] = on(out.mul_add(BESIDE, end), SHAFT / 2.0);
            let at = [x - font::width(letter, LETTER) / 2.0, y - LETTER / 2.0];
            mark.letters.push(Text::new(at, LETTER, letter));
        }
        Some(mark)
    }

    /// Those of the sections of the view `of` on `sheet`, as in [`Self::of`], each with the id of
    /// its section.
    pub fn on(
        sheet: &Sheet,
        of: Uuid,
        middle: [f64; 2],
        factor: f64,
        size: [f64; 2],
    ) -> impl Iterator<Item = (Uuid, Self)> + '_ {
        let sections = (sheet.views().iter()).filter(move |view| view.parent() == Some(of));
        sections.filter_map(move |view| {
            let (letter, cut) = view.section()?;
            Some((view.id, Self::of(letter, cut, middle, factor, size)?))
        })
    }

    /// It moved by `by`.
    #[must_use]
    pub fn moved(mut self, by: [f64; 2]) -> Self {
        let moved = |at: [f64; 2]| [0, 1].map(|axis| at[axis] + by[axis]);
        for line in &mut self.lines {
            if let Curve2::Line(ends) = &mut line.curve {
                *ends = ends.map(moved);
            }
        }
        for arrow in &mut self.arrows {
            *arrow = arrow.map(moved);
        }
        self.letters = self
            .letters
            .into_iter()
            .map(|text| text.moved(by))
            .collect();
        self
    }

    /// The areas its two ends take, with their arrows and letters.
    #[must_use]
    pub fn ends(&self) -> Vec<Area> {
        let ends = self.arrows.iter().zip(&self.letters);
        let area = |(arrow, letter): (&Arrow, &Text)| {
            Area::of(arrow.iter().copied().chain(letter.corners()))
        };
        ends.filter_map(area).collect()
    }
}

/// From where to where the line through `from` along `way` runs within a box of `size` around the
/// origin. `None` when it passes the box.
fn crossed(from: [f64; 2], way: [f64; 2], size: [f64; 2]) -> Option<[f64; 2]> {
    let mut within = [f64::NEG_INFINITY, f64::INFINITY];
    for axis in 0..2 {
        let half = size[axis] / 2.0;
        if way[axis].abs() < 1e-9 {
            if from[axis].abs() > half {
                return None;
            }
            continue;
        }
        let ends = [-half, half].map(|side| (side - from[axis]) / way[axis]);
        within = [
            within[0].max(ends[0].min(ends[1])),
            within[1].min(ends[0].max(ends[1])),
        ];
    }
    (within[0] < within[1]).then_some(within)
}

/// What the notes, the dimensions, the lines of sections and the labels below the views of `sheet`
/// take of it.
///
/// New views and numbers keep clear of them. The views take `areas`, and `mark` draws a dimension
/// from the middle of its view. `middle` gives what of its model lies in the middle of a view.
#[must_use]
pub fn marks(
    drawing: &Drawing,
    sheet: &Sheet,
    areas: &[(Uuid, Area)],
    middle: impl Fn(Uuid) -> Option<[f64; 2]>,
    mut mark: impl FnMut(&Dimension) -> Option<Mark>,
) -> Vec<Area> {
    let notes = sheet.notes().iter().filter_map(|on| {
        let lines = note(on, on.at.map(Finite::get));
        Area::of(lines.iter().flat_map(Text::corners))
    });
    let mut marks: Vec<_> = notes.collect();
    for (id, area) in areas {
        let letter = (drawing.view(*id)).and_then(|(_, view)| view.section().map(|(name, _)| name));
        let scale = drawing.scale_of(*id);
        let label = scale
            .and_then(|scale| label_below(letter, scale, sheet.scale, area.size()))
            .map(|label| label.moved(area.middle()));
        if let Some((middle, scale)) = middle(*id).zip(scale) {
            for (_, cut) in CutMark::on(sheet, *id, middle, scale.factor(), area.size()) {
                marks.extend(cut.moved(area.middle()).ends());
            }
        }
        marks.extend(label.and_then(|label| Area::of(label.corners())));
        let own = sheet.dimensions().iter().filter(|on| on.view == *id);
        marks.extend(own.filter_map(|on| Area::of(mark(on)?.moved(area.middle()).points())));
    }
    marks
}

/// What the border and the title block of a sheet are drawn from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Without what lies on it.
    sheet: Sheet,
    angle: ProjectionAngle,
    unit: LengthUnit,
    /// Which sheet it is, of how many.
    number: [usize; 2],
    document: String,
}

impl Frame {
    /// That of `sheet` of `drawing`. An empty title is `document`, the name of the document.
    #[must_use]
    pub fn of(drawing: &Drawing, sheet: &Sheet, document: &str) -> Self {
        let mut bare = Sheet::new("", sheet.paper, sheet.scale);
        bare.id = sheet.id;
        bare.landscape = sheet.landscape;
        bare.title = sheet.title.clone();
        let sheets = drawing.sheets();
        let index = sheets.iter().position(|other| other.id == sheet.id);
        Self {
            sheet: bare,
            angle: drawing.angle(),
            unit: drawing.length(),
            number: [index.unwrap_or(0) + 1, sheets.len().max(1)],
            document: document.to_owned(),
        }
    }

    /// The sheet with nothing but these.
    #[must_use]
    pub fn page(&self) -> Page {
        let sheet = &self.sheet;
        let area = sheet.title_block();
        let mut block = Block {
            page: blank(sheet),
            corner: area.low,
            scale: area.size()[0] / TITLE_BLOCK[0],
        };
        let border = sheet.border();
        block.page.lines.extend(outline(border, Pen::Border));
        block.page.lines.extend(outline(area, Pen::Border));
        block.fill(self);
        if let Some(name) = paper_name(sheet.paper) {
            // Outside of the border, as ISO 5457 has it.
            let margin = border.low[1];
            let at = [
                border.high[0] - font::width(name, VALUE),
                (margin - VALUE) / 2.0,
            ];
            block.page.texts.push(Text::new(at, VALUE, name));
        }
        block.page
    }
}

/// The scale as the title block writes it.
#[must_use]
pub fn scale_name(scale: Scale) -> String {
    format!("{}:{}", scale.paper, scale.model)
}

/// The four sides of `area`.
fn outline(area: Area, pen: Pen) -> [Line; 1] {
    let ([left, bottom], [right, top]) = (area.low, area.high);
    let corners = [
        [left, bottom],
        [right, bottom],
        [right, top],
        [left, top],
        [left, bottom],
    ];
    [Line {
        pen,
        curve: Curve2::Polyline(corners.to_vec()),
    }]
}

/// The title block being drawn, in millimeters from its lower left corner as if it had its full
/// width.
struct Block {
    page: Page,
    corner: [f64; 2],
    scale: f64,
}

impl Block {
    fn at(&self, place: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|axis| place[axis].mul_add(self.scale, self.corner[axis]))
    }

    fn line(&mut self, from: [f64; 2], to: [f64; 2]) {
        let curve = Curve2::Line([self.at(from), self.at(to)]);
        self.page.lines.push(Line {
            pen: Pen::Block,
            curve,
        });
    }

    fn text(&mut self, at: [f64; 2], height: f64, words: &str) {
        if !words.is_empty() {
            let text = Text::new(self.at(at), height * self.scale, words);
            self.page.texts.push(text);
        }
    }

    /// The field `name` whose lower left corner lies `at`, `width` wide, holding `words`.
    fn field(&mut self, name: &str, [x, y]: [f64; 2], width: f64, words: &str) {
        self.caption(name, [x, y]);
        let (words, height) = fitting(&plain(words), 2.0_f64.mul_add(-INSET, width), &[VALUE]);
        self.text([x + INSET, y + 2.2], height, &words);
    }

    /// The name of the field, one row high, whose lower left corner lies there.
    fn caption(&mut self, name: &str, [x, y]: [f64; 2]) {
        self.text([x + INSET, y + ROW - 1.2 - CAPTION], CAPTION, name);
    }

    fn fill(&mut self, made_of: &Frame) {
        let Frame {
            sheet,
            angle,
            unit,
            number: [number, count],
            document,
        } = made_of;
        let title = &sheet.title;
        let [width, height] = TITLE_BLOCK;
        for x in [TITLE, SYMBOL, RIGHT] {
            self.line([x, 0.0], [x, height]);
        }
        for (from, to) in [(0.0, TITLE), (SYMBOL, width)] {
            self.line([from, ROW], [to, ROW]);
        }
        self.line([HALF, ROW], [HALF, height]);
        self.line([LAST, 0.0], [LAST, ROW]);

        self.field("Author", [0.0, ROW], HALF, &title.author);
        self.field("Date", [HALF, ROW], TITLE - HALF, &title.date);
        self.field("Material", [0.0, 0.0], TITLE, &title.material);
        self.field("Number", [RIGHT, ROW], width - RIGHT, &title.number);
        self.field(
            "Scale",
            [RIGHT, 0.0],
            LAST - RIGHT,
            &scale_name(sheet.scale),
        );
        self.field(
            "Sheet",
            [LAST, 0.0],
            width - LAST,
            &format!("{number}/{count}"),
        );
        let unit = match unit {
            LengthUnit::Millimeters => "mm",
            LengthUnit::Inches => "inch",
        };
        self.field("Lengths in", [SYMBOL, 0.0], RIGHT - SYMBOL, unit);
        self.symbol(*angle);

        self.caption("Title", [TITLE, ROW]);
        let given = plain(&title.title);
        let words = if given.is_empty() {
            plain(document)
        } else {
            given
        };
        self.title(&words);
    }

    /// The title in one line, else in two.
    fn title(&mut self, words: &str) {
        let room = 2.0_f64.mul_add(-INSET, SYMBOL - TITLE);
        let x = TITLE + INSET;
        let whole = TITLES.into_iter().find(|height| fits(words, room, *height));
        if let Some(height) = whole {
            self.text(
                [x, (ROW + CAPTION + 1.2 - height) / 2.0 + 1.2],
                height,
                words,
            );
            return;
        }
        let [_, height] = TITLES;
        // The first line takes as many words as fit.
        let end = longest(words, room, height);
        let split = (words.match_indices(' ').map(|(at, _)| at))
            .take_while(|at| *at <= end)
            .last();
        let (first, rest) = split.map_or((words, ""), |at| (&words[..at], &words[at + 1..]));
        for (line, y) in [(first, 3.0 + LEADING), (rest, 3.0)] {
            let (line, height) = fitting(line, room, &[height]);
            self.text([x, y], height, &line);
        }
    }

    /// The sign of ISO 5456-2 for `angle`: a cone from the side, and from its small end on the side
    /// where that view lies.
    fn symbol(&mut self, angle: ProjectionAngle) {
        const LARGE: f64 = 3.0;
        const LONG: f64 = 6.0;
        const PAST: f64 = 0.8;
        let middle = [SYMBOL.midpoint(RIGHT), ROW * 1.5];
        let (cone, circles) = match angle {
            ProjectionAngle::First => (-4.0, 4.0),
            ProjectionAngle::Third => (4.0, -4.0),
        };
        let at = |x: f64, y: f64| [middle[0] + x, middle[1] + y];
        let small = LARGE / 2.0;
        let (left, right) = (cone - LONG / 2.0, cone + LONG / 2.0);
        let corners = [
            at(left, -small),
            at(right, -LARGE),
            at(right, LARGE),
            at(left, small),
            at(left, -small),
        ];
        for ends in corners.windows(2) {
            self.line(ends[0], ends[1]);
        }
        for radius in [small, LARGE] {
            let curve = Curve2::Arc {
                center: self.at(at(circles, 0.0)),
                radius: radius * self.scale,
                start: 0.0,
                sweep: std::f64::consts::TAU,
            };
            self.page.lines.push(Line {
                pen: Pen::Block,
                curve,
            });
        }
        let reach = LARGE + PAST;
        self.line(at(left - PAST, 0.0), at(right + PAST, 0.0));
        self.line(at(circles - reach, 0.0), at(circles + reach, 0.0));
        self.line(at(circles, -reach), at(circles, reach));
    }
}

/// Where the columns of the title block start: a half of the first one, then the title, the
/// projection symbol, the number and the number of the sheet.
const HALF: f64 = 30.0;
const TITLE: f64 = 60.0;
const SYMBOL: f64 = 126.0;
const RIGHT: f64 = 144.0;
const LAST: f64 = 162.0;
/// The height of a row.
const ROW: f64 = TITLE_BLOCK[1] / 2.0;

/// `words` with the height at which they take at most `width`: the first of `heights` that does,
/// else a smaller one, else as many of them as fit.
pub(crate) fn fitting(words: &str, width: f64, heights: &[f64]) -> (String, f64) {
    if let Some(height) = heights.iter().find(|height| fits(words, width, **height)) {
        return (words.to_owned(), *height);
    }
    let least = SMALLEST.min(heights.last().copied().unwrap_or(SMALLEST));
    if fits(words, width, least) {
        return (words.to_owned(), width / font::width(words, 1.0));
    }
    let room = width - font::width("…", least);
    if room < 0.0 {
        return (String::new(), least);
    }
    let kept = &words[..longest(words, room, least)];
    (format!("{}…", kept.trim_end()), least)
}

fn fits(words: &str, width: f64, height: f64) -> bool {
    longest(words, width, height) == words.len()
}

/// How many bytes of `words`, from their start, take at most `width`. It reads no further, so a
/// long text costs no more than a short one.
fn longest(words: &str, width: f64, height: f64) -> usize {
    let mut taken = 0.0;
    let beyond = words.char_indices().find(|(_, letter)| {
        taken += font::width(letter.encode_utf8(&mut [0; 4]), height);
        taken > width
    });
    beyond.map_or(words.len(), |(at, _)| at)
}
