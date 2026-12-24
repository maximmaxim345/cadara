use iced::advanced::graphics::text::font_system;
use iced::advanced::text::{self, Paragraph as _};
use iced::{Pixels, Size};

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

fn shaped(content: &str, size: f32) -> f32 {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(size),
        line_height: text::LineHeight::default(),
        font: iced::Font {
            family: icara::theme::SANS,
            ..iced::Font::DEFAULT
        },
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

#[test]
#[allow(clippy::float_cmp)]
fn a_text_measured_again_is_as_wide_as_its_shaped_line() {
    let labels: Vec<String> = (0..3000).map(|n| format!("{}.{} mm", n / 7, n)).collect();
    for _ in 0..2 {
        for (n, label) in labels.iter().enumerate() {
            for size in [11.0, 13.0] {
                let width = icara::text_width(label, size);
                if n % 100 == 0 {
                    assert_eq!(width, shaped(label, size), "{label} at {size}");
                }
            }
        }
    }
}

#[test]
#[allow(clippy::float_cmp)]
fn a_text_measured_before_its_font_loads_is_measured_again() {
    let texts = ["\u{2300} 12 mm", "\u{2192}\u{21d5}\u{25b8}", "12 mm"];
    for text in texts {
        assert_eq!(icara::text_width(text, 13.0), shaped(text, 13.0), "{text}");
    }
    for font in icara::theme::SANS_FONTS
        .into_iter()
        .chain([icara::theme::SYMBOL_FONT])
    {
        font_system().write().unwrap().load_font(font.into());
    }
    for text in texts {
        assert_eq!(icara::text_width(text, 13.0), shaped(text, 13.0), "{text}");
    }
}
