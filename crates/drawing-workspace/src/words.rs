//! The texts of the sheet on screen, over its lines.

use crate::sheet_view::SheetState;
use iced::widget::canvas;
use iced::{mouse, Color, Element, Length, Point, Rectangle, Renderer, Theme};
use model_io::font;
use std::sync::Arc;

/// Pixels of a letter above which it is drawn as a shape, since the glyphs the renderer keeps have
/// to fit a texture.
const LARGEST_GLYPH: f32 = 120.0;

pub fn words<'a, Message: 'a>(state: &Arc<SheetState>) -> Element<'a, Message> {
    canvas(Words(Arc::clone(state)))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

struct Words(Arc<SheetState>);

impl<Message> canvas::Program<Message> for Words {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let zoom = self.0.looking().zoom;
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let [above, below] = font::reach().map(|reach| reach as f32);
        let sheet = &self.0.sheet;
        let labels = sheet.views.iter().filter_map(|view| {
            let label = view.label.clone()?;
            Some(label.moved(self.0.place_of(view)))
        });
        for text in sheet.texts.iter().cloned().chain(labels) {
            #[expect(clippy::cast_possible_truncation, reason = "pixels")]
            let size = (font::size(text.height) * zoom) as f32;
            let start = self.0.on_screen(text.at);
            let shown = canvas::Text {
                content: text.words().to_owned(),
                position: Point::new(start.x, above.mul_add(-size, start.y)),
                color: Color::BLACK,
                size: size.into(),
                line_height: iced::Pixels((above + below) * size).into(),
                font: iced::Font {
                    family: icara::theme::SANS,
                    ..iced::Font::DEFAULT
                },
                // Letters stand as far apart as in the files, where nothing kerns them.
                shaping: iced::widget::text::Shaping::Basic,
                ..canvas::Text::default()
            };
            if size > LARGEST_GLYPH {
                shown.draw_with(|letter, ink| frame.fill(&letter, ink));
            } else {
                frame.fill_text(shown);
            }
        }
        vec![frame.into_geometry()]
    }
}
