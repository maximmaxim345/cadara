//! Header search of the Projects tab: projects, folders, documents and starter designs
//! across every collection, or the first three within the page's collection or project.

use crate::home::{HomeMessage, HomeView, HEADER_PADDING};
use crate::starters::STARTERS;
use crate::{App, Message};
use workspace_kit::ui::library::project_name;
use workspace_kit::ui::library::{self, ProjectCard};

/// Id of the header search field.
pub const SEARCH_ID: &str = "home-search";
/// Width of the header search field where the window has room for it, and of its results.
const SEARCH_WIDTH: f32 = 340.0;
/// The narrowest the header search field gets for the names beside it, room for its scope chip
/// and a word.
const LEAST_SEARCH: f32 = 200.0;
/// Results shown per group.
const PER_GROUP: usize = 5;

/// State of the header search.
#[derive(Debug, Default)]
pub struct HeaderSearch {
    pub text: String,
    /// Search everything even on a collection or project page.
    pub unscoped: bool,
    /// Highlighted result, counted across groups.
    pub highlight: usize,
}

/// Interactions with the header search.
#[derive(Debug, Clone)]
pub enum SearchMessage {
    Input(String),
    RemoveScope,
    Move(isize),
    Submit,
    Focus,
    Open(Box<HomeMessage>),
}

/// One search result.
struct Hit {
    /// The project holding it.
    path: std::path::PathBuf,
    /// Only the description or a tag matches, so it lists after the names that do.
    described: bool,
    name: String,
    location: String,
    document: Option<project::DocumentId>,
    /// The inline part shown, previewed instead of its document.
    part: Option<project::DataId>,
    /// The starter design shown, with its shipped picture.
    starter: Option<usize>,
    open: HomeMessage,
}

impl App {
    /// Name of what the search is limited to on this page.
    fn search_scope(&self) -> Option<String> {
        if self.home.search.unscoped {
            return None;
        }
        match &self.home_view {
            HomeView::Overview => None,
            HomeView::Collection(name) => Some(name.clone()),
            HomeView::Project { path, .. } => Some(project_name(path)),
        }
    }

    /// Projects searched: every card, with live contents of open ones.
    fn searched_projects(&self) -> Vec<ProjectCard> {
        let scoped = self.search_scope().is_some();
        self.home_listing
            .projects
            .iter()
            .filter(|p| match &self.home_view {
                _ if !scoped => true,
                HomeView::Collection(name) => p.collection == *name,
                HomeView::Project { path, .. } => p.path == *path,
                HomeView::Overview => true,
            })
            .map(|p| {
                let mut card = p.clone();
                if let Some((project, view)) = self.project_of(&p.path) {
                    (card.documents, card.folders) = library::summarize(project, view);
                    let info = project_info::info(view, project_info::info_id(project));
                    card.tags = info.shown_tags();
                    card.description = info.description;
                }
                card
            })
            .collect()
    }

    /// Matching projects, folders, documents and starter designs, at most five of each.
    fn search_hits(&self) -> [(&'static str, Vec<Hit>); 4] {
        let needle = self.home.search.text.to_lowercase();
        let (mut projects, mut folders, mut documents) = (Vec::new(), Vec::new(), Vec::new());
        for card in self.searched_projects() {
            let within = |folder: &project::FolderPath| {
                std::iter::once(card.collection.clone())
                    .chain(std::iter::once(card.name.clone()))
                    .chain(library::folder_names(folder))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            let named = card.name.to_lowercase().contains(&needle);
            if named
                || (card.tags.iter().chain([&card.description]))
                    .any(|text| text.to_lowercase().contains(&needle))
            {
                projects.push(Hit {
                    path: card.path.clone(),
                    described: !named,
                    name: card.name.clone(),
                    location: card.collection.clone(),
                    document: card.last_edited().map(|d| d.id),
                    part: None,
                    starter: None,
                    open: HomeMessage::OpenProject(card.path.clone()),
                });
            }
            for folder in &card.folders {
                if folder.get_name().to_lowercase().contains(&needle) {
                    folders.push(Hit {
                        path: card.path.clone(),
                        described: false,
                        name: folder.get_name().into_owned(),
                        location: within(&folder.parent()),
                        document: None,
                        part: None,
                        starter: None,
                        open: HomeMessage::Navigate(HomeView::Project {
                            path: card.path.clone(),
                            folder: Some(folder.clone()),
                        }),
                    });
                }
            }
            for document in &card.documents {
                if document.name.to_lowercase().contains(&needle) {
                    documents.push(Hit {
                        path: card.path.clone(),
                        described: false,
                        name: document.name.clone(),
                        location: within(&document.folder),
                        document: Some(document.id),
                        part: None,
                        starter: None,
                        open: HomeMessage::OpenDocument(card.path.clone(), document.id),
                    });
                }
                for part in &document.parts {
                    let name = format!("{} in {}", part.name, document.name);
                    if name.to_lowercase().contains(&needle) {
                        documents.push(Hit {
                            path: card.path.clone(),
                            described: false,
                            name,
                            location: within(&document.folder),
                            document: Some(document.id),
                            part: Some(part.data),
                            starter: None,
                            open: HomeMessage::OpenData(card.path.clone(), document.id, part.data),
                        });
                    }
                }
            }
        }
        for hits in [&mut projects, &mut folders, &mut documents] {
            hits.sort_by(|a, b| {
                (a.described.cmp(&b.described))
                    .then_with(|| workspace_kit::ui::library::name_order(&a.name, &b.name))
            });
            hits.truncate(PER_GROUP);
        }
        [
            ("Projects", projects),
            ("Folders", folders),
            ("Documents", documents),
            ("Starter designs", self.starter_hits(&needle)),
        ]
    }

    /// The starter designs that match `needle`, none in a scoped search, as they are in no
    /// collection or project.
    fn starter_hits(&self, needle: &str) -> Vec<Hit> {
        if self.search_scope().is_some() {
            return Vec::new();
        }
        STARTERS
            .iter()
            .enumerate()
            .filter(|(_, starter)| starter.matches(needle))
            .map(|(index, starter)| Hit {
                path: std::path::PathBuf::new(),
                described: false,
                name: starter.name.into(),
                location: starter.sizes.into(),
                document: None,
                part: None,
                starter: Some(index),
                open: HomeMessage::UseStarter(index),
            })
            .collect()
    }

    fn load_hit_thumbnails(&mut self) {
        let hits: Vec<Hit> = self
            .search_hits()
            .into_iter()
            .flat_map(|(_, hits)| hits)
            .collect();
        for hit in hits {
            match (hit.part, hit.document) {
                (Some(part), _) => self.load_data_thumbnail(&hit.path, part),
                (None, Some(document)) => self.load_thumbnail(&hit.path, document),
                (None, None) => {}
            }
        }
    }

    pub(crate) fn update_search(&mut self, message: SearchMessage) -> iced::Task<Message> {
        let search = &mut self.home.search;
        match message {
            SearchMessage::Input(text) => {
                search.text = text;
                search.highlight = 0;
                self.load_hit_thumbnails();
            }
            SearchMessage::RemoveScope => {
                search.unscoped = true;
                self.load_hit_thumbnails();
            }
            SearchMessage::Move(step) => {
                let count: usize = self.search_hits().iter().map(|(_, h)| h.len()).sum();
                let search = &mut self.home.search;
                if count > 0 {
                    search.highlight = search.highlight.saturating_add_signed(step).min(count - 1);
                }
            }
            SearchMessage::Submit => {
                let highlight = search.highlight;
                let hit = self
                    .search_hits()
                    .into_iter()
                    .flat_map(|(_, hits)| hits)
                    .nth(highlight);
                if let Some(hit) = hit {
                    return self.update_search(SearchMessage::Open(Box::new(hit.open)));
                }
            }
            SearchMessage::Focus => {
                self.submit_typed_text();
                return icara::system_keyboard::focus(SEARCH_ID);
            }
            SearchMessage::Open(open) => {
                self.home.search = HeaderSearch::default();
                return self.update_home(*open);
            }
        }
        iced::Task::none()
    }

    /// Esc clears the text, which closes the dropdown. `false` when there
    /// was nothing to clear.
    pub(crate) fn escape_search(&mut self) -> bool {
        if self.home.search.text.is_empty() {
            return std::mem::take(&mut self.home.search_open);
        }
        self.close_search_results();
        true
    }

    /// Tab and F6 leave the search like Esc.
    pub(crate) fn leave_search(&mut self) {
        if self.active_tab == crate::home::ActiveTab::Projects {
            self.close_search_results();
        }
    }

    /// Clears the text, which closes the dropdown.
    fn close_search_results(&mut self) {
        self.home.search.text.clear();
        self.home.search.highlight = 0;
    }

    /// The header search field with its scope chip, filling its place.
    pub(crate) fn search_field(&self) -> icara::SearchField<'_, Message> {
        let search = |m: SearchMessage| Message::Home(HomeMessage::Search(m));
        icara::search_field("Search", &self.home.search.text)
            .id(SEARCH_ID)
            .on_input(move |t| search(SearchMessage::Input(t)))
            .on_submit(search(SearchMessage::Submit))
            .scope(
                self.search_scope()
                    .map(|name| (format!("in {name}"), search(SearchMessage::RemoveScope))),
            )
    }

    /// Width of the search field in the header, narrower where the names of the path beside it
    /// need the room. It counts the names, not their letters, so the header stays as it is
    /// between pages as deep as each other.
    pub(crate) fn search_width(&self) -> f32 {
        let names = self.breadcrumb().len() - 1;
        let beside = crate::home::header_controls() + icara::breadcrumb_room(names);
        (self.page().window.width - beside).clamp(LEAST_SEARCH, SEARCH_WIDTH)
    }

    /// The results dropdown under the header search, while typing.
    pub(crate) fn search_dropdown(&self) -> Option<iced::Element<'_, Message>> {
        let search = &self.home.search;
        if search.text.is_empty() {
            return None;
        }
        let mut index = 0;
        let groups = self
            .search_hits()
            .into_iter()
            .map(|(title, hits)| {
                let results = hits
                    .into_iter()
                    .map(|hit| {
                        let highlighted = index == search.highlight;
                        index += 1;
                        icara::SearchResult {
                            kept: false,
                            preview: match (hit.starter, hit.part, hit.document) {
                                (Some(index), ..) => crate::starters::picture(index, 40.0, 26.0),
                                (None, Some(part), _) => icara::thumbnail(
                                    self.thumbnails.handle(&hit.path, part).as_ref(),
                                    icara::Icon::Part,
                                    40.0,
                                    26.0,
                                ),
                                (None, None, Some(d)) => {
                                    self.document_preview(&hit.path, d, 40.0, 26.0)
                                }
                                (None, None, None) => {
                                    icara::thumbnail(None, icara::Icon::Part, 40.0, 26.0)
                                }
                            },
                            name: hit.name,
                            location: hit.location,
                            key: None,
                            highlighted,
                            on_press: Some(Message::Home(HomeMessage::Search(
                                SearchMessage::Open(Box::new(hit.open)),
                            ))),
                        }
                    })
                    .collect();
                (title, results)
            })
            .collect();
        let dropdown = icara::results_dropdown(groups, "Nothing found");
        let page = self.page();
        if page.class == crate::layout::SizeClass::Phone {
            let margin = workspace_kit::view_frame::FLOAT_MARGIN;
            return Some(
                iced::widget::container(icara::shield(dropdown))
                    .width(iced::Length::Fill)
                    .align_bottom(iced::Length::Fill)
                    .padding(iced::Padding {
                        bottom: 2.0f32.mul_add(icara::floating::FLOATING_HEIGHT + 8.0, margin),
                        left: margin,
                        right: margin,
                        top: margin,
                    })
                    .into(),
            );
        }
        Some(
            iced::widget::container(icara::shield(
                iced::widget::container(dropdown).width(SEARCH_WIDTH),
            ))
            .width(iced::Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding {
                top: crate::home::header_bottom(page),
                right: HEADER_PADDING.width,
                left: 0.0,
                bottom: 0.0,
            })
            .into(),
        )
    }
}
