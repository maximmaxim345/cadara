use iced::wgpu;

use super::strokes::{Segment, Stroke, StrokeBuffer};
use crate::viewport::{flat_lines::FlatLines, shared::Shared};

/// How many dashes and gaps of a bend line fit along the diagonal of the flat sheet.
const DASHES: f32 = 60.0;

/// The strokes of the shown flat pattern, made again once it changes.
#[derive(Debug, Default)]
pub struct FlatStrokes {
    lines: Option<Shared<FlatLines>>,
    pub strokes: Option<StrokeBuffer>,
}

impl FlatStrokes {
    pub fn update(&mut self, device: &wgpu::Device, lines: Option<&Shared<FlatLines>>) {
        let same = match (&self.lines, lines) {
            (Some(drawn), Some(lines)) => Shared::ptr_eq(drawn, lines),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.strokes = lines.and_then(|lines| build(device, lines));
        self.lines = lines.cloned();
    }
}

fn build(device: &wgpu::Device, lines: &FlatLines) -> Option<StrokeBuffer> {
    let dash = lines
        .bounds()
        .map_or(1.0, |(low, high)| low.distance(high) / DASHES);
    let solid = |stroke: Stroke, polylines: &[Vec<glam::Vec3>]| {
        let segments = polylines
            .iter()
            .flat_map(|line| Segment::polyline(line, stroke.width()))
            .collect();
        (stroke, segments)
    };
    let bends = lines
        .bends
        .iter()
        .flat_map(|line| Segment::dashed(line, Stroke::Free.width(), dash))
        .collect();
    StrokeBuffer::build(
        device,
        [
            solid(Stroke::Free, &lines.outline),
            (Stroke::Free, bends),
            solid(Stroke::Conflict, &lines.doubted),
            solid(Stroke::Hovered, &lines.lit),
        ],
    )
}
