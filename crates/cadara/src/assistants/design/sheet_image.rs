//! A committed drawing sheet in paper coordinates, with no window or selection.
use super::drawing_pdf::{Pages, MAX_CHARACTERS, MAX_SEGMENTS};
use super::{inspect, Answer, Error, ModelCache, ProjectView};
use desktop_mcp::policy::render::{valid_dimensions, RenderSheet};
use drawing_workspace::{
    lines::Picture,
    sheet_view::{whole_sheet, Sheet, Shown},
};
use model_io::{font, page::Page};
use serde_json::json;
use std::sync::Arc;
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};

/// Render the requested sheet of one drawing. Paper coordinates start at the
/// lower left, with the center of the sheet at the center of the image.
///
/// # Errors
/// Rejects invalid dimensions, missing sheets, incomplete geometry, unconfirmed
/// dimensions and sheets that exceed the raster or reply budget.
pub fn render(view: &Arc<ProjectView>, cache: &ModelCache, request: &RenderSheet) -> Answer {
    let RenderSheet {
        document,
        sheet,
        width_px: width,
        height_px: height,
    } = *request;
    if !valid_dimensions(width, height) {
        return Err(Error::Invalid);
    }
    let page = Pages::open(view, cache, document)?.selected(sheet)?;
    let [w, h] = page.size;
    // whole_sheet reserves one pixel on each side for the edge of the paper.
    let zoom = (f64::from(width - 2) / w).min(f64::from(height - 2) / h);
    let frame = picture(&page, zoom)?;
    let paper = Sheet {
        size: page.size,
        frame: Shown(Some(Arc::new(frame))),
        ..Sheet::default()
    };
    let mut rgba = whole_sheet(paper, width, height);
    let ink = labels(&page, [width, height], zoom)?;
    for (pixel, &coverage) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(ink.data()) {
        // Black ink on the opaque paper. Leave the transparent margin alone.
        if coverage != 0 && pixel[3] == 255 {
            for color in &mut pixel[..3] {
                let left = u16::from(*color) * u16::from(255 - coverage);
                *color = u8::try_from((left + 127) / 255).unwrap_or_default();
            }
        }
    }
    let result = json!({
        "image_png":inspect::png(&rgba, width, height)?,
        "sheet":sheet, "paper_mm":page.size,
        "width_px":width, "height_px":height,
        "center_mm":[w / 2.0, h / 2.0], "mm_per_px":zoom.recip(),
    });
    if !desktop_mcp::transport::fits_reply(&result) {
        return Err(desktop_mcp::transport::reply_too_large());
    }
    Ok(result)
}

/// Bound curve subdivision before flattening and the stroke rectangles the
/// software renderer visits afterwards, including overlapping strokes.
fn picture(page: &Page, zoom: f64) -> Result<Picture, Error> {
    if !zoom.is_finite() || zoom <= 0.0 {
        return Err(Error::TooLarge);
    }
    let picture = Picture::around_bounded(page, MAX_SEGMENTS).ok_or(Error::TooLarge)?;
    let mut pixels = 96_000_000.0;
    for stroke in &picture.strokes {
        let [a, b] = stroke.ends;
        // The soft edge adds a pixel on each side. At a diagonal the
        // padded rectangle reaches farther, then rounds out to whole pixels.
        let width = (stroke.pen.width(page.size) * zoom).max(1.0);
        let edge = (width + 2.0).mul_add(std::f64::consts::SQRT_2, 2.0);
        let [dx, dy] = [0, 1].map(|i| f64::from((b[i] - a[i]).abs()).mul_add(zoom, edge));
        pixels = dx.mul_add(-dy, pixels);
        if !pixels.is_finite() || pixels < 0.0 {
            return Err(Error::TooLarge);
        }
    }
    Ok(picture)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "pixel coordinates for the rasterizer"
)]
const fn single(x: f64) -> f32 {
    x as f32
}

fn polygon(path: &mut PathBuilder, points: &[[f64; 2]]) {
    if let Some(([x, y], rest)) = points.split_first() {
        path.move_to(single(*x), single(*y));
        for &[x, y] in rest {
            path.line_to(single(x), single(y));
        }
        path.close();
    }
}

/// The workspace normally draws arrows and type in a separate canvas. Fill
/// the same outlines here with the drawing font and the printed placement.
fn labels(page: &Page, [width, height]: [u32; 2], zoom: f64) -> Result<Mask, Error> {
    let mut mask = Mask::new(width, height).ok_or(Error::TooLarge)?;
    let [w, h] = page.size;
    let paper = Transform::from_row(
        single(zoom),
        0.0,
        0.0,
        -single(zoom),
        single((-w).mul_add(zoom, f64::from(width)) / 2.0),
        single(h.mul_add(zoom, f64::from(height)) / 2.0),
    );
    for (_, arrow) in &page.arrows {
        let mut path = PathBuilder::new();
        polygon(&mut path, arrow);
        let path = path.finish().ok_or(Error::Failed)?;
        mask.fill_path(&path, FillRule::Winding, true, paper);
    }
    let mut letters = MAX_CHARACTERS;
    for text in &page.texts {
        letters = letters
            .checked_sub(text.words().chars().count())
            .ok_or(Error::TooLarge)?;
        let mut path = PathBuilder::new();
        for outline in font::outlines(text.words(), text.height) {
            polygon(&mut path, &outline.points(0.01));
        }
        if let Some(path) = path.finish() {
            let [x, y] = text.at.map(single);
            let (sin, cos) = single(text.turn).sin_cos();
            let local = Transform::from_row(cos, sin, -sin, cos, x, y);
            mask.fill_path(&path, FillRule::Winding, true, paper.pre_concat(local));
        }
    }
    Ok(mask)
}
