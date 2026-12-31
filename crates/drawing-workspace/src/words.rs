//! The texts of the sheet on screen and the arrows of its dimensions and sections, over its lines.

use crate::sheet_view::SheetState;
use iced::widget::canvas;
use iced::{mouse, Color, Element, Length, Point, Radians, Rectangle, Renderer, Theme, Vector};
use model_io::dimension::Trust;
use model_io::font;
use model_io::page::{Arrow, Text};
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

impl Words {
    fn point(&self, frame: &mut canvas::Frame, arrows: &[Arrow], ink: Color) {
        for arrow in arrows {
            let [tip, a, b] = arrow.map(|corner| self.0.on_screen(corner));
            let head = canvas::Path::new(|path| {
                path.move_to(tip);
                path.line_to(a);
                path.line_to(b);
                path.close();
            });
            frame.fill(&head, ink);
        }
    }

    fn write(&self, frame: &mut canvas::Frame, text: &Text, ink: Color) {
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let [above, below] = font::reach().map(|reach| reach as f32);
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let size = (font::size(text.height) * self.0.looking().zoom) as f32;
        let start = self.0.on_screen(text.at);
        let shown = canvas::Text {
            content: text.words().to_owned(),
            position: Point::new(start.x, above.mul_add(-size, start.y)),
            color: ink,
            size: size.into(),
            line_height: iced::Pixels((above + below) * size).into(),
            font: icara::fonts::SANS,
            // Letters stand as far apart as in the files, where nothing kerns them.
            shaping: iced::widget::text::Shaping::Basic,
            ..canvas::Text::default()
        };
        if text.turn != 0.0 {
            frame.with_save(|frame| {
                frame.translate(Vector::new(start.x, start.y));
                #[expect(clippy::cast_possible_truncation, reason = "an angle")]
                frame.rotate(Radians(-text.turn as f32));
                frame.translate(Vector::new(-start.x, -start.y));
                shown.draw_with(|letter, ink| frame.fill(&letter, ink));
            });
        } else if size > LARGEST_GLYPH {
            shown.draw_with(|letter, ink| frame.fill(&letter, ink));
        } else {
            frame.fill_text(shown);
        }
    }
}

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
        let sheet = &self.0.sheet;
        let labels = sheet.views.iter().filter_map(|view| {
            let label = view.label.clone()?;
            Some(label.moved(self.0.place_of(view)))
        });
        for text in sheet.texts.iter().cloned().chain(labels) {
            self.write(&mut frame, &text, Color::BLACK);
        }
        for (dimension, mark) in self.0.marks() {
            let ink = self.0.ink(dimension.id, dimension.measured.trust);
            self.point(&mut frame, &mark.arrows, ink);
            self.write(&mut frame, &mark.text, ink);
        }
        for (section, mark) in self.0.cuts() {
            let ink = self.0.ink(section, Trust::Sure);
            self.point(&mut frame, &mark.arrows, ink);
            for letter in &mark.letters {
                self.write(&mut frame, letter, ink);
            }
        }
        for (placed, middle) in self.0.balloons() {
            let ink = self.0.ink(placed.id, Trust::Sure);
            let (_, arrow, number) = placed.balloon.drawn(middle);
            self.point(&mut frame, arrow.as_slice(), ink);
            self.write(&mut frame, &number, ink);
        }
        for (list, by) in self.0.lists() {
            for text in &list.table.texts {
                self.write(&mut frame, &text.clone().moved(by), Color::BLACK);
            }
        }
        for (note, lines) in self.0.notes() {
            let ink = self.0.ink(note.id, Trust::Sure);
            for line in lines {
                self.write(&mut frame, &line, ink);
            }
        }
        vec![frame.into_geometry()]
    }
}
