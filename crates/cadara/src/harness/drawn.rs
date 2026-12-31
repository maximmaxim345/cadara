//! The texts and icons a page draws with the contrast they have where they lie.

use super::ShellHarness;
use iced::advanced::graphics::text::cosmic_text::{Buffer, BufferLine};
use iced::advanced::graphics::text::Text;
use iced::advanced::widget::{Id, Operation};
use iced::advanced::Renderer as _;
use iced::{Background, Color, Point, Rectangle, Vector};
use std::any::Any;

/// A text or an icon as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    /// The text, or the name of the icon.
    pub what: String,
    pub icon: bool,
    /// Its color over what lies behind it.
    pub ink: Color,
    /// What lies behind it.
    pub behind: Color,
    pub bounds: Rectangle,
    /// It names a control that takes no press, or is a sign on one, like a check mark.
    pub greyed: bool,
}

impl Drawn {
    /// The contrast of WCAG 2.2, 1 to 21.
    #[must_use]
    pub fn contrast(&self) -> f32 {
        self.ink.relative_contrast(self.behind)
    }
}

/// A rectangle filled with one color.
struct Fill {
    bounds: Rectangle,
    color: Color,
}

/// `color` drawn over `behind`.
fn over(color: Color, behind: Color) -> Color {
    let mix = |top: f32, below: f32| color.a.mul_add(top - below, below);
    Color::from_rgb(
        mix(color.r, behind.r),
        mix(color.g, behind.g),
        mix(color.b, behind.b),
    )
}

/// What of the window lies at `at`, the fills from back to front.
fn stacked<'a>(fills: impl IntoIterator<Item = &'a Fill>, at: Point, from: Color) -> Color {
    fills
        .into_iter()
        .filter(|fill| fill.bounds.contains(at))
        .fold(from, |behind, fill| over(fill.color, behind))
}

fn lines(buffer: &Buffer) -> String {
    let lines: Vec<&str> = buffer.lines.iter().map(BufferLine::text).collect();
    lines.join("\n")
}

/// The letters `text` shows.
fn letters(text: &Text) -> Option<(String, Color)> {
    match text {
        Text::Paragraph {
            paragraph, color, ..
        } => Some((lines(paragraph.upgrade()?.buffer()), *color)),
        Text::Editor { editor, color, .. } => Some((lines(editor.upgrade()?.buffer()), *color)),
        Text::Cached { content, color, .. } => Some((content.clone(), *color)),
        Text::Raw { .. } => None,
    }
}

/// The icons of the window in the color they drew last, those in a scrolled list where they show.
#[derive(Default)]
struct Icons {
    found: Vec<(icara::Icon, Color, Rectangle)>,
    /// How far each list around the widget at hand is scrolled, and what of it shows.
    scrolls: Vec<(Vector, Rectangle)>,
    next: Option<(Vector, Rectangle)>,
}

impl Operation for Icons {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let scroll = self.next.take();
        let pushed = scroll.is_some();
        self.scrolls.extend(scroll);
        operate(self);
        if pushed {
            self.scrolls.pop();
        }
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.next = Some((translation, bounds));
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        let Some((icon, color)) = state.downcast_ref::<(icara::Icon, Color)>() else {
            return;
        };
        let mut shown = Some(bounds);
        for (translation, list) in self.scrolls.iter().rev() {
            shown = shown.and_then(|shown| (shown - *translation).intersection(list));
        }
        self.found.extend(shown.map(|shown| (*icon, *color, shown)));
    }
}

impl ShellHarness {
    /// Every text and icon the window draws where the mouse rests, with what lies behind each: the
    /// panels, rows and buttons under it over the empty canvas. One that something opaque covers
    /// is left out, and so is what a canvas draws, like the letters on the view cube.
    ///
    /// # Panics
    /// Panics when the harness doesn't draw with tiny-skia.
    pub fn ui_drawn(&mut self) -> Vec<Drawn> {
        self.ui_frame();
        let mut walk = icara::focus::Walk::default();
        self.ui_operate(&mut walk);
        let greyed: Vec<(String, Rectangle)> = walk.greyed();
        let cursor = iced::mouse::Cursor::Available(self.ui.cursor);
        let window = self.app.window;
        let mut ui = std::mem::take(&mut self.ui);
        // The fills of each layer, and the texts with the layer they lie in.
        let (layers, mut drawn) = ui.on(self.app.view(), window, |ui, renderer| {
            // A button knows whether it takes a press only since the last frame of this very tree.
            let frame = iced::window::Event::RedrawRequested(iced::time::Instant::now());
            let _ = ui.update(
                &[iced::Event::Window(frame)],
                cursor,
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Vec::new(),
            );
            renderer.reset(Rectangle::with_size(window));
            let style = iced::advanced::renderer::Style {
                text_color: icara::theme::INK,
            };
            ui.draw(renderer, &icara::theme(), &style, cursor);
            let iced::Renderer::Secondary(renderer) = &mut *renderer else {
                panic!("the harness draws with tiny-skia");
            };
            let mut layers = Vec::new();
            let mut drawn = Vec::new();
            for (index, layer) in renderer.layers().iter().enumerate() {
                let fills = layer.quads.iter().filter_map(|(quad, background)| {
                    let Background::Color(color) = background else {
                        return None;
                    };
                    let bounds = quad.bounds.intersection(&layer.bounds)?;
                    Some(Fill {
                        bounds,
                        color: *color,
                    })
                });
                layers.push(fills.collect::<Vec<Fill>>());
                for item in &layer.text {
                    let clip = item.clip_bounds().intersection(&layer.bounds);
                    for text in item.as_slice() {
                        let bounds = text.visible_bounds().map(|at| at * item.transformation());
                        let shown = bounds
                            .zip(clip)
                            .and_then(|(at, clip)| at.intersection(&clip));
                        let (Some(bounds), Some((what, ink))) = (shown, letters(text)) else {
                            continue;
                        };
                        drawn.push((index, what, false, ink, bounds));
                    }
                }
            }
            (layers, drawn)
        });
        let mut icons = Icons::default();
        ui.on(self.app.view(), window, |ui, renderer| {
            ui.operate(renderer, &mut icons);
        });
        self.ui = ui;
        // An icon says nothing of its layer, so it counts as on top of what it lies on.
        let top = layers.len().saturating_sub(1);
        drawn.extend(
            (icons.found.into_iter())
                .map(|(icon, ink, bounds)| (top, format!("{icon:?}"), true, ink, bounds)),
        );
        drawn
            .into_iter()
            .filter(|(_, what, _, ink, bounds)| {
                !what.trim().is_empty() && ink.a > 0.0 && bounds.width > 1.0 && bounds.height > 1.0
            })
            .filter_map(|(layer, what, icon, ink, bounds)| {
                let at = bounds.center();
                let (below, above) = layers.split_at(layer + 1);
                let covered = (above.iter().flatten())
                    .any(|fill| fill.color.a >= 1.0 && fill.bounds.contains(at));
                if covered {
                    return None;
                }
                let behind = stacked(below.iter().flatten(), at, icara::theme::CANVAS);
                let ink = over(ink, behind);
                let veiled = |color| stacked(above.iter().flatten(), at, color);
                let greyed = greyed.iter().any(|(name, control)| {
                    let sign = icon || !what.contains(char::is_alphanumeric);
                    control.contains(at) && (sign || name.contains(what.trim()))
                });
                Some(Drawn {
                    what,
                    icon,
                    ink: veiled(ink),
                    behind: veiled(behind),
                    bounds,
                    greyed,
                })
            })
            .collect()
    }
}
