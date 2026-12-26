//! The analysis tools and view controls every workspace showing a built model offers:
//! Section, Measure, Interference, and the `View` menu under the view cube.

mod interference;
mod measure;
mod section;

#[cfg(debug_driver)]
pub use interference::checking as interference_checking;
#[cfg(target_arch = "wasm32")]
pub use interference::{Answer, Away, AWAY};
pub use interference::{Hold, InterferenceMessage};
#[cfg(debug_driver)]
pub use measure::computing as measure_computing;
pub use measure::{Densities, MeasuredPart};
pub use section::{SectionEscape, SectionMessage, UserSections};

use modeling_module::expression::Units;
use modeling_module::section_view::{SectionChange, SectionView};
use modeling_workspace::viewport::appearance::{Appearance, Finish, RenderStatus};
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::gesture::ScrollInput;
use modeling_workspace::viewport::navigation::view_cube::VIEW_CUBE_MARGIN;
use modeling_workspace::viewport::state::ModelingViewportState;

/// The Section and Measure tools of one tab.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    section: Option<section::SectionPanel>,
    /// Section changes waiting to be saved for the user.
    section_changes: Vec<SectionChange>,
    /// The section whose row menu is open, and where.
    section_menu: Option<(uuid::Uuid, iced::Point)>,
    /// Saved or drafted sections whose datum or face the built model lacks.
    sections_lost: Vec<uuid::Uuid>,
    /// Shown sections past the ones that cut the view.
    sections_uncut: Vec<uuid::Uuid>,
    measure: Option<measure::MeasureTool>,
    interference: Option<interference::InterferenceTool>,
    /// What earlier Interference checks found, reused while the parts stay the same.
    interference_kept: assembly_module::interference::Kept,
    interference_limit: interference::Limit,
    /// The `View` menu is open.
    view_menu: bool,
    /// The entry of the `View` menu whose submenu is open.
    view_submenu: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum AnalysisMessage {
    Section(SectionMessage),
    /// Opens or closes the Measure panel.
    ToggleMeasure,
    /// Shows the parts of an exploded view together, handled by the Assembly workspace.
    PutTogether,
    /// Opens or closes the Interference panel.
    ToggleInterference,
    Interference(InterferenceMessage),
    FitView,
    /// Looks straight onto the active sketch's plane.
    LookAt,
    SetView(StandardView),
    ToggleProjection,
    /// Chooses and shows the orthographic projection, else the perspective one.
    SetOrthographic(bool),
    /// Chooses what pixel scrolls come from, for every tab.
    SetScrollInput(ScrollInput),
    /// Turns the touch density setting on or off, handled by the shell.
    ForceTouchDensity(bool),
    ToggleViewMenu,
    RayTraced(bool),
    Finish(Finish),
    Guides(bool),
    Studio(bool),
    /// The pointer moved over the `View` menu, onto the entry with this submenu.
    HoverViewMenu(Option<usize>),
    /// The next drag in the view draws a box from wherever it starts.
    BoxSelect,
}

impl Analysis {
    /// Handles `message`, `sections` being the saved sections shown in `units`.
    pub fn update(
        &mut self,
        viewport: &viewport::Viewport,
        sections: &[SectionView],
        units: Units,
        message: AnalysisMessage,
    ) {
        let state = |change: fn(&mut ModelingViewportState)| {
            viewport.state.with_plugin_state_mut(change);
        };
        if self.opens(&message) {
            state(|s| s.inbox.box_next = false);
        }
        self.view_menu = match &message {
            AnalysisMessage::ToggleViewMenu => !self.view_menu,
            AnalysisMessage::HoverViewMenu(_) => self.view_menu,
            _ => false,
        };
        self.view_submenu = match message {
            AnalysisMessage::HoverViewMenu(entry) => entry,
            _ => None,
        };
        match message {
            AnalysisMessage::ToggleViewMenu
            | AnalysisMessage::HoverViewMenu(_)
            | AnalysisMessage::PutTogether
            | AnalysisMessage::ForceTouchDensity(_) => {}
            AnalysisMessage::RayTraced(enable) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        let display = &mut s.view.appearance;
                        display.ray_traced =
                            enable && display.status() != RenderStatus::Unsupported;
                    });
            }
            AnalysisMessage::Finish(finish) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.appearance.finish = finish;
                    });
            }
            AnalysisMessage::Studio(show) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.appearance.studio = show;
                    });
            }
            AnalysisMessage::Guides(show) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.view.appearance.guides = show;
                    });
            }
            AnalysisMessage::SetOrthographic(orthographic) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.choose_projection(orthographic);
                    });
            }
            AnalysisMessage::SetScrollInput(input) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.outbox.scroll_input_chosen = Some(input);
                    });
            }
            AnalysisMessage::Section(message) => {
                self.update_section(viewport, sections, units, message);
            }
            AnalysisMessage::ToggleMeasure => self.toggle_measure(viewport),
            AnalysisMessage::ToggleInterference => self.toggle_interference(viewport),
            AnalysisMessage::Interference(message) => {
                self.update_interference(units, message);
            }
            AnalysisMessage::FitView => state(ModelingViewportState::fit_all),
            AnalysisMessage::LookAt => state(ModelingViewportState::look_at_sketch),
            AnalysisMessage::BoxSelect => state(|s| s.inbox.box_next = true),
            AnalysisMessage::ToggleProjection => state(ModelingViewportState::toggle_projection),
            AnalysisMessage::SetView(view) => {
                viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.orient(view.yaw_pitch(), view.is_face());
                    });
            }
        }
    }

    /// Whether `message` opens the Section or Measure panel.
    #[must_use]
    pub const fn opens(&self, message: &AnalysisMessage) -> bool {
        match message {
            AnalysisMessage::Section(SectionMessage::Toggle | SectionMessage::Edit(_)) => {
                !self.section_shown()
            }
            AnalysisMessage::Section(SectionMessage::OnPlane(_)) => !self.section_shown(),
            AnalysisMessage::ToggleMeasure => !self.measuring(),
            AnalysisMessage::ToggleInterference => !self.interfering(),
            _ => false,
        }
    }

    /// Whether Measure or the Section panel is open.
    #[must_use]
    pub const fn armed(&self) -> bool {
        self.measuring() || self.section_shown()
    }

    /// The Inspect group's tools, greyed with `blocker` as their tip while it is set.
    #[must_use]
    pub fn tools(&self, blocker: Option<&'static str>) -> Vec<icara::Tool<AnalysisMessage>> {
        let locked = blocker.is_some();
        vec![
            icara::Tool::new(
                icara::Icon::Section,
                "Section",
                self.section_shown(),
                (!locked).then_some(AnalysisMessage::Section(SectionMessage::Toggle)),
            )
            .key("V")
            .tip(blocker)
            .help(Some(crate::tool_help::SECTION))
            .search_names(&["cross section", "clipping"])
            .fit(icara::Fit::Partial),
            icara::Tool::new(
                icara::Icon::Measure,
                "Measure",
                self.measuring(),
                (!locked).then_some(AnalysisMessage::ToggleMeasure),
            )
            .key("U")
            .tip(blocker)
            .help(Some(crate::tool_help::MEASURE))
            .search_names(&["distance", "ruler"])
            .fit(icara::Fit::Partial),
        ]
    }

    /// The Interference tool of a document with `parts` parts, greyed with `blocker` as its tip
    /// while it is set and with `too_few` while there are fewer than two.
    #[must_use]
    pub fn interference_tool(
        &self,
        parts: usize,
        too_few: &'static str,
        blocker: Option<&'static str>,
    ) -> icara::Tool<AnalysisMessage> {
        let tip = blocker.or_else(|| (parts < 2).then_some(too_few));
        icara::Tool::new(
            icara::Icon::Interference,
            "Interference",
            self.interfering(),
            tip.is_none().then_some(AnalysisMessage::ToggleInterference),
        )
        .tip(tip)
        .help(Some(crate::tool_help::INTERFERENCE))
        .search_names(&["collision", "clash", "overlap", "gap", "clearance", "fit"])
        .fit(icara::Fit::Partial)
    }

    /// The `View` button centered under the view cube.
    #[must_use]
    pub fn view_controls<'a>(layout: &workspace::Layout) -> iced::Element<'a, AnalysisMessage> {
        let button = icara::menu_button("View", Some(AnalysisMessage::ToggleViewMenu));
        let group = iced::widget::container(icara::shield(icara::toolbar_group(button)))
            .center_x(layout.cube);
        iced::widget::container(group)
            .width(iced::Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding {
                top: view_menu_top(layout),
                right: VIEW_CUBE_MARGIN,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    }

    /// Closes the open `View` menu.
    pub const fn close_view_menu(&mut self) -> bool {
        self.view_submenu = None;
        std::mem::replace(&mut self.view_menu, false)
    }

    /// The open `View` menu under its button, offering Look at sketch in place of Home view
    /// while `sketching`, and keeping the projection then. The workspace's `entries` follow what
    /// changes the picture, the settings come last, and `wrap` turns the menu's own messages into the workspace's.
    #[must_use]
    pub fn view_menu<'a, M: Clone + 'a>(
        &self,
        viewport: &viewport::Viewport,
        layout: &workspace::Layout,
        sketching: bool,
        entries: Vec<icara::MenuItem<M>>,
        wrap: impl Fn(AnalysisMessage) -> M + 'a,
    ) -> Option<iced::Element<'a, M>> {
        use icara::{menu_item, menu_separator, Icon};
        if !self.view_menu {
            return None;
        }
        let (orthographic, scroll_input, appearance) = viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                (
                    s.view.camera.is_orthographic(),
                    s.view.recognizer.scroll_input(),
                    s.view.appearance.clone(),
                )
            })
            .unwrap_or_default();
        let mut items = vec![
            if sketching {
                menu_item("Look at sketch", Some(AnalysisMessage::LookAt)).icon(Icon::LookAt)
            } else {
                menu_item(
                    "Home view",
                    Some(AnalysisMessage::SetView(StandardView::Iso)),
                )
                .icon(Icon::Home)
            },
            menu_item("Fit", Some(AnalysisMessage::FitView))
                .icon(Icon::Fit)
                .shortcut("F"),
            menu_item("Look from", None).submenu(sides()),
            menu_separator(),
        ];
        if !sketching {
            items.push(
                menu_item(
                    "Orthographic",
                    Some(AnalysisMessage::SetOrthographic(!orthographic)),
                )
                .icon(Icon::Orthographic)
                .checked(orthographic)
                .shortcut("O"),
            );
        }
        appearance_items(&mut items, &appearance);
        let mut items: Vec<icara::MenuItem<M>> =
            items.into_iter().map(|item| item.map(&wrap)).collect();
        items.extend(entries);
        let rest = vec![
            menu_separator(),
            menu_item("Mouse and touch", None).submenu(input_items(scroll_input)),
        ];
        items.extend(rest.into_iter().map(|item| item.map(&wrap)));
        let window = viewport.bounds();
        let safe = layout.safe_area;
        let position = iced::Point::new(
            (window.width - safe.right - VIEW_CUBE_MARGIN - icara::menu::MENU_WIDTH).max(0.0),
            safe.top
                + view_menu_top(layout)
                + icara::density::height(VIEW_BUTTON_HEIGHT)
                + 8.0
                + 4.0,
        );
        let dismiss = wrap(AnalysisMessage::ToggleViewMenu);
        Some(icara::bounded_context_menu(
            position,
            window.size(),
            &items,
            self.view_submenu,
            move |entry| wrap(AnalysisMessage::HoverViewMenu(entry)),
            dismiss,
        ))
    }
}

/// The standard views, the sides the view cube hides too.
fn sides() -> Vec<icara::MenuItem<AnalysisMessage>> {
    [
        ("Top", StandardView::Top),
        ("Bottom", StandardView::Bottom),
        ("Front", StandardView::Front),
        ("Back", StandardView::Back),
        ("Left", StandardView::Left),
        ("Right", StandardView::Right),
    ]
    .map(|(name, view)| icara::menu_item(name, Some(AnalysisMessage::SetView(view))))
    .into()
}

/// The settings of what the user points and scrolls with.
fn input_items(scroll_input: ScrollInput) -> Vec<icara::MenuItem<AnalysisMessage>> {
    use icara::{menu_item, menu_separator};
    let scroll = |name: &str, input| {
        menu_item(name, Some(AnalysisMessage::SetScrollInput(input))).checked(scroll_input == input)
    };
    let touch_forced = icara::density::forced();
    vec![
        menu_item("Scroll input", None),
        scroll("Automatic", ScrollInput::Automatic),
        scroll("Mouse wheel", ScrollInput::MouseWheel),
        scroll("Touchpad", ScrollInput::Touchpad),
        menu_separator(),
        menu_item(
            "Touch-sized controls",
            Some(AnalysisMessage::ForceTouchDensity(!touch_forced)),
        )
        .checked(touch_forced),
    ]
}

fn appearance_items(items: &mut Vec<icara::MenuItem<AnalysisMessage>>, appearance: &Appearance) {
    use icara::menu_item;
    let traced = appearance.ray_traced;
    let supported = appearance.status() != RenderStatus::Unsupported;
    items.push(
        menu_item(
            "Ray traced",
            (supported || traced).then_some(AnalysisMessage::RayTraced(!traced)),
        )
        .checked(traced),
    );
    if !supported && cfg!(target_arch = "wasm32") {
        items.push(menu_item("Requires WebGPU", None));
    }
    if traced {
        let finish = |name: &str, value| {
            menu_item(name, Some(AnalysisMessage::Finish(value)))
                .checked(appearance.finish == value)
        };
        match appearance.status() {
            RenderStatus::TooLarge => items.push(menu_item("Too large to trace", None)),
            RenderStatus::Preparing => items.push(menu_item("Preparing…", None)),
            _ => {}
        }
        items.extend([
            menu_item(
                "Studio floor",
                Some(AnalysisMessage::Studio(!appearance.studio)),
            )
            .checked(appearance.studio),
            menu_item(
                "Edges and grid",
                Some(AnalysisMessage::Guides(!appearance.guides)),
            )
            .checked(appearance.guides),
            menu_item("Preview finish", None).submenu(vec![
                finish("Satin", Finish::Satin),
                finish("Aluminium", Finish::Aluminium),
                finish("Brass", Finish::Brass),
                finish("Blue plastic", Finish::Plastic),
            ]),
        ]);
    }
}

/// Top of the `View` button under the view cube.
fn view_menu_top(layout: &workspace::Layout) -> f32 {
    layout.top + layout.cube + 4.0
}
/// Height of the `View` button inside its outlined group, which adds 8 px.
pub const VIEW_BUTTON_HEIGHT: f32 = 26.0;

/// The analysis message of a key press no widget captured: V, U and O.
#[must_use]
pub fn shortcut(
    key: &iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Option<AnalysisMessage> {
    use iced::keyboard::Key;
    let plain =
        !icara::modifiers::primary_held(modifiers) && !modifiers.alt() && !modifiers.shift();
    match key.as_ref() {
        Key::Character("v") if plain => Some(AnalysisMessage::Section(SectionMessage::Toggle)),
        Key::Character("u") if plain => Some(AnalysisMessage::ToggleMeasure),
        Key::Character("o") if plain => Some(AnalysisMessage::ToggleProjection),
        _ => None,
    }
}

/// The analysis message a debug driver message names, shared by every workspace.
/// Sections are counted from 0 in the order of `sections`.
#[cfg(debug_driver)]
#[must_use]
pub fn debug_message(name: &str, arg: &str, sections: &[SectionView]) -> Option<AnalysisMessage> {
    use modeling_module::operation::sketch::Plane;
    Some(match name {
        "measure" => AnalysisMessage::ToggleMeasure,
        "fit" => AnalysisMessage::FitView,
        "projection" => AnalysisMessage::ToggleProjection,
        "lookat" => AnalysisMessage::LookAt,
        "boxselect" => AnalysisMessage::BoxSelect,
        "viewmenu" => AnalysisMessage::ToggleViewMenu,
        "renderer" => AnalysisMessage::RayTraced(match arg {
            "ray" => true,
            "modeling" => false,
            _ => return None,
        }),
        "previewfinish" => AnalysisMessage::Finish(match arg {
            "satin" => Finish::Satin,
            "aluminium" => Finish::Aluminium,
            "brass" => Finish::Brass,
            "plastic" => Finish::Plastic,
            _ => return None,
        }),
        "studio" => AnalysisMessage::Studio(match arg {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        "guides" => AnalysisMessage::Guides(match arg {
            "on" => true,
            "off" => false,
            _ => return None,
        }),
        "perspective" => AnalysisMessage::SetOrthographic(false),
        "orthographic" => AnalysisMessage::SetOrthographic(true),
        "scrollinput" => AnalysisMessage::SetScrollInput(match arg {
            "auto" => ScrollInput::Automatic,
            "wheel" => ScrollInput::MouseWheel,
            "touchpad" => ScrollInput::Touchpad,
            _ => return None,
        }),
        "view" => AnalysisMessage::SetView(match arg {
            "front" => StandardView::Front,
            "back" => StandardView::Back,
            "top" => StandardView::Top,
            "bottom" => StandardView::Bottom,
            "left" => StandardView::Left,
            "right" => StandardView::Right,
            "iso" => StandardView::Iso,
            _ => return None,
        }),
        "section" => {
            let nth = |n: &str| Some(sections.get(n.parse::<usize>().ok()?)?.id);
            let (action, n) = arg.split_once(':').unwrap_or((arg, ""));
            AnalysisMessage::Section(match action {
                "" => SectionMessage::Toggle,
                "pick" => SectionMessage::PickPlane,
                "ok" => SectionMessage::Close,
                "cancel" => SectionMessage::Cancel,
                "xy" => SectionMessage::OnPlane(Plane::XY),
                "yz" => SectionMessage::OnPlane(Plane::YZ),
                "xz" => SectionMessage::OnPlane(Plane::XZ),
                "edit" => SectionMessage::Edit(nth(n)?),
                "eye" => SectionMessage::ToggleShown(nth(n)?),
                "delete" => SectionMessage::Remove(nth(n)?),
                "menu" => SectionMessage::OpenMenu(nth(n)?, iced::Point::new(200.0, 400.0)),
                _ => return None,
            })
        }
        _ => return None,
    })
}
