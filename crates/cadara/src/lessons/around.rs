//! What the page shows around the card of a lesson or goal, by the sizes it last had on screen.

use super::card::GAP;
use crate::layout::Page;
use iced::{Point, Rectangle, Size};
use workspace::DialogPlace;

/// Height of a tool's prompt of one line, until the one on screen is measured.
const USUAL_PROMPT: f32 = 32.0;

/// The last measured sizes of the hints that share the page with the card, and where the card lay.
#[derive(Debug, Clone, Copy)]
pub struct Around {
    prompt: f32,
    notice: Size,
    banner: Size,
    start: Size,
    pub card: Option<Rectangle>,
}

impl Default for Around {
    fn default() -> Self {
        Self {
            prompt: USUAL_PROMPT,
            notice: Size::ZERO,
            banner: Size::ZERO,
            start: Size::ZERO,
            card: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum AroundMessage {
    /// The prompt under a tool's chip got this size.
    Prompt(Size),
    /// The notice at the bottom of the page got this size.
    Notice(Size),
    /// The banner of a failed file operation got this size.
    Banner(Size),
    /// The words and buttons in the middle of an empty document got this size.
    Start(Size),
}

impl Around {
    pub const fn update(&mut self, message: AroundMessage) {
        match message {
            AroundMessage::Prompt(size) => self.prompt = size.height,
            AroundMessage::Notice(size) => self.notice = size,
            AroundMessage::Banner(size) => self.banner = size,
            AroundMessage::Start(size) => self.start = size,
        }
    }
}

/// Which hints the page shows now.
#[derive(Debug, Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Hints {
    pub prompt: bool,
    pub notice: bool,
    pub banner: bool,
    pub start: bool,
}

/// The room the page leaves the card.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub dialog: Option<DialogPlace>,
    /// Height of the prompt under the dialog's chip with its gap, 0 without one.
    pub prompt: f32,
    /// Bottom of the page's free part, above a sheet and the suggestion bar.
    bottom: f32,
    /// The hints lower on the page.
    hints: [Option<Rectangle>; 3],
}

impl Room {
    /// The room beside the `shown` hints, an open `dialog` whose bottom sheet is `sheet` px high,
    /// and `above_bar`, the px of the window's bottom left to the suggestion bar.
    pub fn new(
        page: Page,
        dialog: Option<DialogPlace>,
        sheet: f32,
        above_bar: f32,
        shown: Hints,
        around: &Around,
    ) -> Self {
        let bottom = page.window.height - above_bar - sheet;
        let beside = match dialog {
            Some(DialogPlace::Side { width, .. }) => width,
            _ => 0.0,
        };
        let above = |size: Size, center: f32, bottom: f32| {
            let corner = Point::new(center - size.width / 2.0, bottom - size.height);
            Rectangle::new(corner, size)
        };
        let middle = page.window.width / 2.0;
        // A sheet along the bottom covers the banner.
        let banner = shown.banner && sheet <= 0.0;
        let start = around.start;
        Self {
            dialog,
            prompt: if shown.prompt {
                crate::document_page::CHIP_GAP + around.prompt
            } else {
                0.0
            },
            bottom,
            hints: [
                shown
                    .notice
                    .then(|| above(around.notice, middle + beside / 2.0, bottom)),
                banner.then(|| above(around.banner, middle, bottom)),
                shown.start.then(|| {
                    above(
                        start,
                        middle,
                        f32::midpoint(page.window.height, start.height),
                    )
                }),
            ],
        }
    }

    /// Where a card `width` wide at `at` ends, above whatever lies under it on the page, and
    /// whether that is a hint.
    pub fn end_below(&self, at: Point, width: f32) -> (f32, bool) {
        let meets = |hint: &Rectangle| {
            hint.x < at.x + width + GAP && at.x < hint.x + hint.width + GAP && hint.y > at.y
        };
        let hints = self.hints.iter().flatten().filter(|hint| meets(hint));
        let end = hints.map(|hint| hint.y).fold(self.bottom, f32::min);
        (end - GAP, end < self.bottom)
    }
}
