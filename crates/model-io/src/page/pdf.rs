//! PDF files of pages, whose lines are curves of the exact width and whose text can be searched.

use super::{Page, Pen};
use crate::dxf::NotFinite;
use crate::font;
use flate2::{write::ZlibEncoder, Compression};
use pdf_writer::types::{
    CidFontType, FontFlags, LineCapStyle, LineJoinStyle, SystemInfo, UnicodeCmap,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_4, TAU};
use std::io::Write;
use subsetter::GlyphRemapper;
use view_lines::Curve2;

/// Points of a millimeter.
const POINTS: f64 = 72.0 / 25.4;
const FONT: Name<'static> = Name(b"F");
const IDENTITY: SystemInfo<'static> = SystemInfo {
    registry: Str(b"Adobe"),
    ordering: Str(b"Identity"),
    supplement: 0,
};

/// The letters used, by the number the file knows each by.
#[derive(Default)]
struct Letters {
    numbers: GlyphRemapper,
    used: BTreeMap<u16, char>,
}

/// The PDF file of `pages`, named `title`.
///
/// # Errors
/// Returns [`NotFinite`] when a number of a line is not finite.
pub fn write(pages: &[Page], title: &str) -> Result<Vec<u8>, NotFinite> {
    let mut next = Ref::new(1);
    let (catalog, tree, font_id) = (next.bump(), next.bump(), next.bump());
    let mut pdf = Pdf::new();
    let mut letters = Letters::default();
    let ids: Vec<(Ref, Ref)> = pages.iter().map(|_| (next.bump(), next.bump())).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(ids.iter().map(|(page, _)| *page))
        .count(i32::try_from(pages.len()).unwrap_or(i32::MAX));
    pdf.document_info(next.bump())
        .title(TextStr(title))
        .creator(TextStr(texts::untranslated("Hinagata")));
    for (page, (id, content)) in pages.iter().zip(ids) {
        let [width, height] = page.size.map(|side| single(side * POINTS));
        let mut entry = pdf.page(id);
        entry
            .parent(tree)
            .media_box(Rect::new(0.0, 0.0, width, height))
            .contents(content);
        entry.resources().fonts().pair(FONT, font_id);
        entry.finish();
        let drawn = packed(&drawn(page, &mut letters)?);
        pdf.stream(content, &drawn).filter(Filter::FlateDecode);
    }
    write_font(&mut pdf, font_id, &mut next, &letters);
    Ok(pdf.finish())
}

#[expect(clippy::cast_possible_truncation, reason = "a sheet is small")]
const fn single(number: f64) -> f32 {
    number as f32
}

fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    packed
        .write_all(bytes)
        .and_then(|()| packed.finish())
        .expect("a vector takes every write")
}

/// The operators drawing `page`, in millimeters.
fn drawn(page: &Page, letters: &mut Letters) -> Result<Vec<u8>, NotFinite> {
    let mut content = Content::new();
    let points = single(POINTS);
    content.transform([points, 0.0, 0.0, points, 0.0, 0.0]);
    content.set_line_join(LineJoinStyle::RoundJoin);
    for pen in Pen::ALL {
        let mut lines = page.lines.iter().filter(|line| line.pen == pen).peekable();
        if lines.peek().is_none() {
            continue;
        }
        content.set_line_width(single(pen.width(page.size)));
        if let Some(dashes) = pen.dashes() {
            // Round ends would fill the spaces.
            content.set_line_cap(LineCapStyle::ButtCap);
            content.set_dash_pattern(dashes.iter().copied().map(single), 0.0);
        } else {
            content.set_line_cap(LineCapStyle::RoundCap);
            content.set_dash_pattern([], 0.0);
        }
        for line in lines {
            trace(&mut content, &line.curve)?;
            content.stroke();
        }
    }
    for (_, arrow) in &page.arrows {
        straight(&mut content, arrow)?;
        content.fill_nonzero();
    }
    for text in &page.texts {
        if !((text.height + text.turn).is_finite() && text.at.iter().all(|at| at.is_finite())) {
            return Err(NotFinite);
        }
        let mut shown = Vec::new();
        for letter in text.words.chars() {
            let glyph = font::glyph(letter).0;
            // The box every missing letter shows as can't be read back as one of them.
            let read = if glyph == 0 { '\u{FFFD}' } else { letter };
            let number = letters.numbers.remap(glyph);
            letters.used.entry(number).or_insert(read);
            shown.extend(number.to_be_bytes());
        }
        let [x, y] = text.at.map(single);
        content.begin_text();
        content.set_font(FONT, single(font::size(text.height)));
        if text.turn == 0.0 {
            content.next_line(x, y);
        } else {
            let (sin, cos) = text.turn.sin_cos();
            let (sin, cos) = (single(sin), single(cos));
            content.set_text_matrix([cos, sin, -sin, cos, x, y]);
        }
        content.show(Str(&shown));
        content.end_text();
    }
    Ok(content.finish().to_vec())
}

fn trace(content: &mut Content, curve: &Curve2) -> Result<(), NotFinite> {
    let round = |center, major, ratio, [start, sweep]: [f64; 2]| Round {
        center,
        major,
        ratio,
        start,
        sweep,
    };
    match *curve {
        Curve2::Line(ends) => straight(content, &ends),
        Curve2::Polyline(ref points) => straight(content, points),
        Curve2::Arc {
            center,
            radius,
            start,
            sweep,
        } => round(center, [radius, 0.0], 1.0, [start, sweep]).trace(content),
        Curve2::Ellipse {
            center,
            major,
            ratio,
            start,
            sweep,
        } => round(center, major, ratio, [start, sweep]).trace(content),
    }
}

/// `at`, once its numbers are known to be ones a file can hold.
fn finite(at: [f64; 2]) -> Result<[f32; 2], NotFinite> {
    let at = at.map(single);
    let finite = at.iter().all(|number| number.is_finite());
    finite.then_some(at).ok_or(NotFinite)
}

fn straight(content: &mut Content, points: &[[f64; 2]]) -> Result<(), NotFinite> {
    let closed = points.len() > 2 && points.first() == points.last();
    for (index, point) in points[..points.len() - usize::from(closed)]
        .iter()
        .enumerate()
    {
        let [x, y] = finite(*point)?;
        if index == 0 {
            content.move_to(x, y);
        } else {
            content.line_to(x, y);
        }
    }
    if closed {
        content.close_path();
    }
    Ok(())
}

/// A part of an ellipse, as [`Curve2::Ellipse`] says it.
struct Round {
    center: [f64; 2],
    major: [f64; 2],
    ratio: f64,
    start: f64,
    sweep: f64,
}

impl Round {
    /// Its point at `turn` and which way it goes there.
    fn at(&self, turn: f64) -> ([f64; 2], [f64; 2]) {
        let [x, y] = self.major;
        let (sin, cos) = turn.sin_cos();
        let along = |major: f64, minor: f64| {
            [
                major.mul_add(x, -minor * self.ratio * y),
                major.mul_add(y, minor * self.ratio * x),
            ]
        };
        let off = along(cos, sin);
        (
            [self.center[0] + off[0], self.center[1] + off[1]],
            along(-sin, cos),
        )
    }

    /// Traces it as cubic curves of an eighth of a turn, which leave it by millionths of its radius.
    fn trace(&self, content: &mut Content) -> Result<(), NotFinite> {
        if !self.sweep.is_finite() {
            return Err(NotFinite);
        }
        #[expect(clippy::cast_sign_loss, reason = "a count")]
        let count = (self.sweep.abs() / FRAC_PI_4 - 1e-9).ceil().clamp(1.0, 8.0) as u32;
        let step = self.sweep / f64::from(count);
        let reach = 4.0 / 3.0 * (step / 4.0).tan();
        let (mut from, mut way) = self.at(self.start);
        let [x, y] = finite(from)?;
        content.move_to(x, y);
        for index in 1..=count {
            let (to, next) = self.at(step.mul_add(f64::from(index), self.start));
            let first = finite([0, 1].map(|axis| reach.mul_add(way[axis], from[axis])))?;
            let second = finite([0, 1].map(|axis| (-reach).mul_add(next[axis], to[axis])))?;
            let [x, y] = finite(to)?;
            content.cubic_to(first[0], first[1], second[0], second[1], x, y);
            (from, way) = (to, next);
        }
        if self.sweep.abs() >= TAU - 1e-9 {
            content.close_path();
        }
        Ok(())
    }
}

/// Writes the font with only the letters used, and what each stands for, so text can be searched.
fn write_font(pdf: &mut Pdf, id: Ref, next: &mut Ref, letters: &Letters) {
    let face = font::face();
    let file = subsetter::subset(font::FILE, 0, &letters.numbers)
        .expect("the font of the crate has outlines");
    // The name of a font cut down starts with six letters that tell the cuts apart.
    let cut = (letters.used.values()).fold(7_u32, |cut, letter| {
        cut.wrapping_mul(31).wrapping_add(u32::from(*letter))
    });
    let tag: String = (0..6)
        .map(|place| {
            char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(cut / 26_u32.pow(place) % 26) as usize])
        })
        .collect();
    let name = format!("{tag}+FiraSans-Regular");
    let name = Name(name.as_bytes());
    let (cid, descriptor, data, unicode) = (next.bump(), next.bump(), next.bump(), next.bump());

    pdf.type0_font(id)
        .base_font(name)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(unicode);

    let mut entry = pdf.cid_font(cid);
    entry
        .subtype(CidFontType::Type2)
        .base_font(name)
        .system_info(IDENTITY)
        .font_descriptor(descriptor)
        .default_width(0.0)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    let thousandth = |glyph: u16| single(font::advance(ttf_parser::GlyphId(glyph)) * 1000.0);
    entry
        .widths()
        .consecutive(0, letters.numbers.remapped_gids().map(thousandth));
    entry.finish();

    let em = 1000.0 / f32::from(face.units_per_em());
    let limits = face.global_bounding_box();
    let limits =
        [limits.x_min, limits.y_min, limits.x_max, limits.y_max].map(|limit| f32::from(limit) * em);
    let capital = face.capital_height().unwrap_or_else(|| face.ascender());
    pdf.font_descriptor(descriptor)
        .name(name)
        .flags(FontFlags::NON_SYMBOLIC)
        .bbox(Rect::new(limits[0], limits[1], limits[2], limits[3]))
        .italic_angle(0.0)
        .ascent(f32::from(face.ascender()) * em)
        .descent(f32::from(face.descender()) * em)
        .cap_height(f32::from(capital) * em)
        .stem_v(80.0)
        .font_file2(data);

    let length = i32::try_from(file.len()).unwrap_or(i32::MAX);
    let packed_file = packed(&file);
    let mut stream = pdf.stream(data, &packed_file);
    stream.filter(Filter::FlateDecode);
    stream.pair(Name(b"Length1"), length);
    stream.finish();

    let mut cmap = UnicodeCmap::new(Name(b"Custom"), IDENTITY);
    for (number, letter) in &letters.used {
        cmap.pair(*number, *letter);
    }
    let cmap = cmap.finish();
    pdf.stream(unicode, cmap.as_slice());
}
