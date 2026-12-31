//! The numbered pins over the view, and which of them the model hides.

use super::{threads, Card, CommentMessage, Comments, SharesComments};
use annotations::PinState;
use glam::Vec3;
use icara::theme;
use iced::time::{Duration, Instant};
use iced::widget::{container, stack, text};
use iced::Length::Fill;
use modeling_workspace::viewport::camera::Camera;
use modeling_workspace::viewport::pins::Sight as Seen;
use modeling_workspace::viewport::state::{DrawnMesh, ModelingViewportState};
use std::collections::HashMap;
use uuid::Uuid;
use workspace::ViewContext;

/// How long the camera rests before the pins behind the model are looked for.
const REST: Duration = Duration::from_millis(120);
/// How strong a pin draws behind the model or while clicks go through it.
const FAINT: f32 = 0.35;

/// Which pins the model hides from where the camera rests.
#[derive(Debug, Default)]
pub struct Sight {
    sights: HashMap<Uuid, Seen>,
    /// What `sights` was worked out for.
    looked: Option<Shown>,
    /// What the view showed last, and since when.
    rests: Option<(Shown, Instant)>,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    camera: Camera,
    mesh: Option<DrawnMesh>,
    sections: Vec<modeling_module::section_view::SectionView>,
    bounds: iced::Rectangle,
    points: Vec<(Uuid, Vec3)>,
}

impl Sight {
    /// Whether the model is in front of the pin of `thread`.
    pub(super) fn behind(&self, thread: Uuid) -> bool {
        self.sights.get(&thread) == Some(&Seen::Behind)
    }

    /// Whether the model or a section hides the pin of `thread`.
    pub(super) fn hides(&self, thread: Uuid) -> bool {
        self.sights
            .get(&thread)
            .is_some_and(|sight| *sight != Seen::Clear)
    }
}

/// Side of a pin.
fn side() -> f32 {
    if icara::density::touch() {
        30.0
    } else {
        22.0
    }
}

/// Threads whose pins lie too close together to tell apart, at the first one's place.
struct Bubble {
    at: iced::Point,
    threads: Vec<(usize, Uuid)>,
    unsure: bool,
    hidden: bool,
}

impl Comments {
    /// The points of the open threads' pins the view shows.
    fn shown<S>(&self, cx: &ViewContext<'_, S>) -> Vec<(Uuid, Vec3)> {
        threads(cx)
            .filter(|(_, thread)| {
                !thread.is_resolved() || self.card == Some(Card::Thread(thread.id))
            })
            .filter_map(|(_, thread)| Some((thread.id, self.place(thread)?)))
            .collect()
    }

    /// Looks for the pins the model hides once the camera rests.
    pub fn sync_sight<S>(&mut self, cx: &ViewContext<'_, S>) {
        let points = self.shown(cx);
        if points.is_empty() {
            self.sight = Sight::default();
            return;
        }
        let Some(state) = cx.viewport.state.plugin_state::<ModelingViewportState>() else {
            return;
        };
        let now = Shown {
            camera: state.view.camera.clone(),
            mesh: state.view.mesh.clone(),
            sections: state.inbox.sections.clone(),
            bounds: cx.viewport.bounds(),
            points,
        };
        if self.sight.looked.as_ref() == Some(&now) {
            return;
        }
        let since = match &self.sight.rests {
            Some((last, since)) if *last == now => *since,
            _ => {
                self.sight.rests = Some((now, Instant::now()));
                return;
            }
        };
        if since.elapsed() < REST {
            return;
        }
        self.sight.sights.clear();
        if let Some(mesh) = now.mesh.as_ref().and_then(DrawnMesh::get) {
            let at: Vec<Vec3> = now.points.iter().map(|(_, at)| *at).collect();
            let sights = modeling_workspace::viewport::pins::sights(
                &mesh,
                &now.camera,
                now.bounds,
                state.clip(&mesh),
                &at,
            );
            let threads = now.points.iter().map(|(thread, _)| *thread);
            self.sight.sights = threads.zip(sights).collect();
        }
        self.sight.looked = Some(now);
    }

    /// Whether the view has to come back for the pins the model hides once the camera rests.
    #[must_use]
    pub fn unsettled(&self) -> bool {
        self.sight
            .rests
            .as_ref()
            .is_some_and(|(now, _)| self.sight.looked.as_ref() != Some(now))
    }

    /// The pins over the view. While `through` a pick or a drag is due in the view, so they draw
    /// faint and take no press.
    #[must_use]
    pub fn pins_layer<'a, S: SharesComments>(
        &'a self,
        cx: &ViewContext<'a, S>,
        through: bool,
    ) -> iced::Element<'a, CommentMessage> {
        let mut layers = stack![].width(Fill).height(Fill);
        for bubble in self.bubbles(cx) {
            let open = bubble
                .threads
                .iter()
                .any(|(_, id)| self.card == Some(Card::Thread(*id)));
            let label = match bubble.threads.as_slice() {
                [(number, _)] => number.to_string(),
                several => format!("\u{d7}{}", several.len()),
            };
            let look = Look {
                fill: if bubble.unsure {
                    theme::WARNING_INK
                } else {
                    theme::ACCENT_FILL
                },
                faint: !open && (through || bubble.hidden),
                open,
            };
            let press = (!through).then(|| {
                CommentMessage::OpenNext(bubble.threads.iter().map(|(_, id)| *id).collect())
            });
            layers = layers.push(placed(bubble.at, look.mark(label, press)));
        }
        if let Some(at) = self.new_place(cx) {
            let look = Look {
                fill: theme::ACCENT_FILL,
                faint: false,
                open: true,
            };
            layers = layers.push(placed(at, look.mark("+".into(), None)));
        }
        layers.into()
    }

    /// Where the pin of the comment being written shows.
    fn new_place<S: SharesComments>(&self, cx: &ViewContext<'_, S>) -> Option<iced::Point> {
        let (unposted, pin) = self.unposted(cx)?;
        on_screen(cx, self.pin_place(unposted, pin)?)
    }

    /// Where the pin of the open card shows on the screen.
    pub(super) fn card_place<S: SharesComments>(
        &self,
        cx: &ViewContext<'_, S>,
    ) -> Option<iced::Point> {
        match self.card? {
            Card::New => self.new_place(cx),
            Card::Thread(id) => on_screen(cx, self.place(super::thread(cx, id)?.1)?),
        }
    }

    fn bubbles<S: SharesComments>(&self, cx: &ViewContext<'_, S>) -> Vec<Bubble> {
        let mut bubbles: Vec<Bubble> = Vec::new();
        let shared = cx.shared.comments();
        let me = cx.project.user();
        for (number, thread) in threads(cx) {
            let open = self.card == Some(Card::Thread(thread.id));
            let listed = !shared.pins_hidden && shared.lists(thread, me);
            if !open && (thread.is_resolved() || !listed) {
                continue;
            }
            let state = self.state(thread);
            let Some(at) = self.place(thread).and_then(|at| on_screen(cx, at)) else {
                continue;
            };
            let hidden = self.sight.hides(thread.id);
            let unsure = matches!(state, PinState::Unsure { .. });
            let near = bubbles
                .iter_mut()
                .find(|b| (b.at.x - at.x).abs() < side() && (b.at.y - at.y).abs() < side());
            if let Some(near) = near {
                near.threads.push((number, thread.id));
                near.unsure |= unsure;
                near.hidden &= hidden;
            } else {
                bubbles.push(Bubble {
                    at,
                    threads: vec![(number, thread.id)],
                    unsure,
                    hidden,
                });
            }
        }
        bubbles
    }
}

/// Where `at` shows in the window, `None` off the view.
pub(super) fn on_screen<S>(cx: &ViewContext<'_, S>, at: Vec3) -> Option<iced::Point> {
    let bounds = cx.viewport.bounds();
    let state = cx.viewport.state.plugin_state::<ModelingViewportState>()?;
    state
        .view
        .camera
        .world_to_screen(at.to_array().map(f64::from), bounds)
        .filter(|at| bounds.contains(*at))
}

/// `mark` with its lower left corner on `at`.
fn placed(
    at: iced::Point,
    mark: iced::Element<'_, CommentMessage>,
) -> iced::Element<'_, CommentMessage> {
    container(mark)
        .padding(iced::Padding {
            top: (at.y - side()).max(0.0),
            left: at.x,
            ..iced::Padding::ZERO
        })
        .into()
}

/// How a pin draws.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub fill: iced::Color,
    pub faint: bool,
    pub open: bool,
}

impl Look {
    fn border(self) -> iced::Border {
        let strength = if self.faint { FAINT } else { 1.0 };
        let (color, width) = if self.open {
            (theme::INK, 2.0)
        } else {
            (theme::INVERSE_INK, 1.0)
        };
        iced::Border {
            color: color.scale_alpha(strength),
            width,
            radius: iced::border::Radius::new(side() / 2.0).bottom_left(2.0),
        }
    }

    /// The pin showing `label`, taking presses with `press`.
    pub(super) fn mark<'a>(
        self,
        label: String,
        press: Option<CommentMessage>,
    ) -> iced::Element<'a, CommentMessage> {
        let strength = if self.faint { FAINT } else { 1.0 };
        let content = container(
            text(label)
                .size(theme::TEXT_SMALL)
                .color(theme::INVERSE_INK.scale_alpha(strength)),
        )
        .center(Fill);
        let fill = self.fill.scale_alpha(strength);
        let Some(press) = press else {
            return container(content)
                .width(side())
                .height(side())
                .style(move |_| container::Style {
                    background: Some(fill.into()),
                    border: self.border(),
                    ..container::Style::default()
                })
                .into();
        };
        icara::button(content)
            .width(side())
            .height(side())
            .padding(0)
            .style(move |_theme, _status| iced::widget::button::Style {
                background: Some(fill.into()),
                border: self.border(),
                ..iced::widget::button::Style::default()
            })
            .on_press(press)
            .into()
    }
}
