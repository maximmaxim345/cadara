//! The controls sliding the parts of an exploded view between together and apart, its Play, and
//! the lines showing the way each part took.

use crate::boundary::Message;
use crate::{AssemblyWorkspace, Cx, ViewCx};
use assembly_module::build::BuiltAssembly;
use assembly_module::explosion::{Exploded, Explosion, Extent};
use assembly_module::session::SessionChange;
use iced::time::Instant;
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::Point3;
use std::collections::BTreeMap;
use uuid::Uuid;
use workspace::Read;

/// Seconds Play takes for each step that moves parts, and at most for all of them.
const STEP_S: f64 = 1.0;
const LONGEST_S: f64 = 8.0;
/// Narrower controls take two lines, unless they lie between the floating buttons.
const TWO_LINES_BELOW: f32 = 400.0;
/// Narrower controls leave out the names of the slider's ends.
const ENDS_FROM: f32 = 540.0;
/// Height of a line of the controls for a mouse.
const LINE: f32 = 32.0;
/// Space around the controls and between their lines.
const PADDING: f32 = 5.0;
/// The widest the exploded view's name gets beside the slider.
const NAME_WIDTH: f32 = 110.0;

#[derive(Debug, Clone, Copy)]
pub enum SlideMessage {
    /// Shows the parts so far on their way apart, as [`Extent::Amount`] counts it.
    To(u16),
    /// Plays from together to apart, or back once apart, or stops the play.
    TogglePlay,
    Frame(Instant),
}

/// An exploded view playing from one amount to another.
#[derive(Debug, Clone, Copy)]
struct Play {
    explosion: Uuid,
    from: u16,
    to: u16,
    started: Instant,
    seconds: f64,
}

impl Play {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between two amounts"
    )]
    fn at(&self, now: Instant) -> u16 {
        let passed = now.saturating_duration_since(self.started).as_secs_f64();
        let part = (passed / self.seconds).clamp(0.0, 1.0);
        let (from, to) = (f64::from(self.from), f64::from(self.to));
        (to - from).mul_add(part, from).round() as u16
    }
}

/// What sliding exploded views keeps beside the session.
#[derive(Debug, Default)]
pub struct Slides {
    /// Where each exploded view was slid to last, which its eye shows again.
    amounts: BTreeMap<Uuid, u16>,
    play: Option<Play>,
}

impl Slides {
    pub const fn playing(&self) -> bool {
        self.play.is_some()
    }

    /// Stops the play where it is, whether one ran.
    pub const fn stop(&mut self) -> bool {
        self.play.take().is_some()
    }

    /// What the eye of the exploded view `id` shows: where it was slid to last, unless that
    /// was together.
    pub fn shown(&self, id: Uuid) -> Exploded {
        let last = self.amounts.get(&id).copied().filter(|amount| *amount > 0);
        Exploded {
            explosion: id,
            extent: last.map_or(Extent::APART, Extent::Amount),
        }
    }

    /// Has the eye of an exploded view show it as `exploded` does.
    pub fn show(&mut self, exploded: Exploded) {
        if let Some(amount) = exploded.extent.amount() {
            self.amounts.insert(exploded.explosion, amount);
        }
    }

    /// Shows the exploded view `id` fully apart when its eye opens next.
    pub fn forget(&mut self, id: Uuid) {
        self.amounts.remove(&id);
    }
}

/// The way the middle of each shown part of `built` took, corner by corner.
fn trails(built: &BuiltAssembly) -> Vec<Vec<glam::Vec3>> {
    let occurrences = built.model.occurrences.iter();
    occurrences
        .filter(|occurrence| occurrence.shown)
        .filter_map(|occurrence| {
            let trail = built.trails.get(&occurrence.id)?;
            let (min, max) = occurrence.source.enclosing_box()?;
            let middle = nalgebra::center(&Point3::from(min), &Point3::from(max));
            let from = built.placement(occurrence.id)? * middle;
            let points = trail.iter().map(|by| {
                let at = from + by;
                glam::DVec3::new(at.x, at.y, at.z).as_vec3()
            });
            Some(points.collect())
        })
        .collect()
}

impl AssemblyWorkspace {
    /// The exploded view the controls slide and how far it is apart, `None` while its dialog
    /// is open.
    fn slid<'v>(cx: &ViewCx<'v>) -> Option<(&'v Explosion, u16)> {
        let amount = Self::session(cx).exploded?.extent.amount()?;
        Some((Self::shown_explosion(cx)?, amount))
    }

    pub(crate) fn update_slide(&mut self, cx: &mut Cx<'_>, message: SlideMessage) {
        let read = cx.read();
        let Some((explosion, amount)) = Self::slid(&read) else {
            self.slides.stop();
            return;
        };
        let id = explosion.id;
        match message {
            SlideMessage::To(amount) => {
                self.slides.stop();
                self.menu = None;
                self.slide_to(cx, id, amount);
            }
            SlideMessage::TogglePlay if self.slides.stop() => {}
            SlideMessage::TogglePlay => {
                let Some(built) = self.built(&read) else {
                    return;
                };
                let steps = u32::try_from(explosion.moving_steps(&built.places()));
                let steps = f64::from(steps.unwrap_or(u32::MAX));
                let to = if amount < Extent::FULL {
                    Extent::FULL
                } else {
                    0
                };
                let way = f64::from(amount.abs_diff(to)) / f64::from(Extent::FULL);
                if steps > 0.0 {
                    self.menu = None;
                    self.slides.play = Some(Play {
                        explosion: id,
                        from: amount,
                        to,
                        started: Instant::now(),
                        seconds: (steps * STEP_S).min(LONGEST_S) * way,
                    });
                }
            }
            SlideMessage::Frame(now) => {
                let Some(play) = self.slides.play else {
                    return;
                };
                if play.explosion != id {
                    self.slides.stop();
                    return;
                }
                let at = play.at(now);
                self.slide_to(cx, id, at);
                if at == play.to {
                    self.slides.stop();
                }
            }
        }
    }

    fn slide_to(&mut self, cx: &mut Cx<'_>, id: Uuid, amount: u16) {
        self.slides.amounts.insert(id, amount);
        let exploded = Some(Exploded {
            explosion: id,
            extent: Extent::Amount(amount),
        });
        if Self::session(&cx.read()).exploded != exploded {
            Self::commit_session(cx, SessionChange::Explode(exploded));
        }
    }

    /// The instant `seconds` into the play, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn play_frame_at(&self, seconds: f64) -> Option<SlideMessage> {
        let into = std::time::Duration::try_from_secs_f64(seconds).ok()?;
        Some(SlideMessage::Frame(self.slides.play?.started + into))
    }

    /// Hands the view the lines from where each shown part stands to where the model shown has
    /// it.
    pub(crate) fn sync_trails(&self, cx: &Cx<'_>) {
        let Some(built) = self.built(&cx.read()) else {
            return;
        };
        let trails = trails(&built);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                if s.inbox.trails != trails {
                    s.inbox.trails = trails;
                }
            });
    }

    /// Whether the controls take two lines in the window of `layout`.
    fn two_lines(layout: &workspace::Layout) -> bool {
        layout.bar.width < TWO_LINES_BELOW && !layout.bar_between
    }

    fn controls_height(layout: &workspace::Layout) -> f32 {
        let line = icara::density::height(LINE);
        let lines = if Self::two_lines(layout) {
            2.0f32.mul_add(line, PADDING)
        } else {
            line
        };
        2.0f32.mul_add(PADDING, lines)
    }

    /// The window's layout with the controls among what covers the view.
    pub(crate) fn layout(&self, cx: &ViewCx<'_>) -> workspace::Layout {
        if self.bar_shown(cx) && Self::slid(cx).is_some() {
            cx.layout.with_controls(Self::controls_height(&cx.layout))
        } else {
            cx.layout
        }
    }

    /// The name of the exploded view shown, its Play, slider and `Put together`.
    pub(crate) fn slide_controls<'a>(
        &self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Controls<'a, Message>> {
        use iced::widget::{column, row, space, text};
        if !self.bar_shown(cx) {
            return None;
        }
        let (explosion, amount) = Self::slid(cx)?;
        let line = icara::density::height(LINE);
        let small = |label: &'static str| {
            text(label)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DIMMED_INK)
        };
        let playing = self.slides.playing();
        let (glyph, tip) = match (playing, amount < Extent::FULL) {
            (true, _) => (icara::Icon::Stop, "Stop"),
            (false, true) => (icara::Icon::Play, "Play the parts apart"),
            (false, false) => (icara::Icon::Play, "Play the parts together"),
        };
        let play = icara::tooltip(
            icara::icon_button(glyph, Some(Message::Slide(SlideMessage::TogglePlay))),
            tip,
        );
        let slider = icara::slider(0..=Extent::FULL, amount, |to| {
            Message::Slide(SlideMessage::To(to))
        });
        let ends = cx.layout.bar.width >= ENDS_FROM;
        let slide = row![play]
            .push(ends.then(|| small("Together")))
            .push(slider)
            .push(ends.then(|| small("Apart")))
            .spacing(8)
            .height(line)
            .align_y(iced::Alignment::Center);
        let name = |width| {
            let name = explosion.name.clone();
            icara::ellipsized(name, icara::theme::TEXT_SMALL, width)
        };
        let together = icara::pill_button("Put together", Some(Message::PutTogether));
        let content: iced::Element<'a, Message> = if Self::two_lines(&cx.layout) {
            let first = row![
                name(f32::INFINITY),
                space().width(iced::Length::Fill),
                together
            ];
            column![
                first
                    .spacing(8)
                    .height(line)
                    .align_y(iced::Alignment::Center),
                slide
            ]
            .spacing(PADDING)
            .into()
        } else {
            let named = !cx.layout.bar_between || cx.layout.bar.width >= TWO_LINES_BELOW;
            row![]
                .push(named.then(|| name(NAME_WIDTH)))
                .push(slide)
                .push(together)
                .spacing(8)
                .height(line)
                .align_y(iced::Alignment::Center)
                .into()
        };
        Some(workspace::Controls {
            content: iced::widget::container(content)
                .padding([PADDING, 2.0 * PADDING])
                .into(),
            height: Self::controls_height(&cx.layout),
        })
    }

    /// How far the exploded view shown is apart, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn slide_dump(&self, cx: &ViewCx<'_>) -> String {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let trails = state.map_or_default(|s| s.inbox.trails.clone());
        let corners: Vec<Vec<[f32; 3]>> = trails
            .iter()
            .map(|trail| trail.iter().map(glam::Vec3::to_array).collect())
            .collect();
        format!(
            "debug dump slide: amount={:?} playing={} trails={corners:?}",
            Self::slid(cx).map(|(_, amount)| amount),
            self.slides.playing(),
        )
    }
}
