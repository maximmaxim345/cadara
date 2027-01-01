//! Header search of the Projects tab: projects, folders and documents
//! across every collection, or within the page's collection or project.

use crate::home::{words, HomeMessage, HomeView, HEADER_PADDING};
use crate::{App, Message};
use workspace_kit::document_order::Group;
use workspace_kit::ui::library::project_name;
use workspace_kit::ui::library::{self, Known, ProjectCard};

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
    /// Whether the text is not the whole name, and what lists show the document among.
    rank: Option<(bool, Group)>,
    name: String,
    location: String,
    document: Option<project::DocumentId>,
    /// The inline part shown, previewed instead of its document.
    part: Option<project::DataId>,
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
                    let (documents, folders) = library::summarize(project, view, &self.reg);
                    (card.documents, card.folders) = (Known::Read(documents), folders);
                    let info = project_info::info(view, project_info::info_id(project));
                    card.tags = Known::Read(info.shown_tags());
                    card.description = Known::Read(info.description);
                }
                card
            })
            .collect()
    }

    /// Matching projects, folders and documents, at most five of each.
    fn search_hits(&self) -> [(&'static str, Vec<Hit>); 3] {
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
                || (card.tags.shown().iter().chain([card.description.shown()]))
                    .any(|text| text.to_lowercase().contains(&needle))
            {
                projects.push(Hit {
                    path: card.path.clone(),
                    described: !named,
                    rank: None,
                    name: card.name.clone(),
                    location: card.collection.clone(),
                    document: self.card_document(&card).map(|d| d.id),
                    part: None,
                    open: HomeMessage::OpenProject(card.path.clone()),
                });
            }
            for folder in &card.folders {
                if folder.get_name().to_lowercase().contains(&needle) {
                    folders.push(Hit {
                        path: card.path.clone(),
                        described: false,
                        rank: None,
                        name: folder.get_name().into_owned(),
                        location: within(&folder.parent()),
                        document: None,
                        part: None,
                        open: HomeMessage::Navigate(HomeView::Project {
                            path: card.path.clone(),
                            folder: Some(folder.clone()),
                        }),
                    });
                }
            }
            for document in card.documents.shown() {
                let name = document.name.to_lowercase();
                if name.contains(&needle) {
                    documents.push(Hit {
                        path: card.path.clone(),
                        described: false,
                        rank: Some((name != needle, document.group)),
                        name: document.name.clone(),
                        location: within(&document.folder),
                        document: Some(document.id),
                        part: None,
                        open: HomeMessage::OpenDocument(card.path.clone(), document.id),
                    });
                }
                for part in &document.parts {
                    let name = words::projects_in_assembly(&part.name, &document.name);
                    if name.to_lowercase().contains(&needle) {
                        documents.push(Hit {
                            path: card.path.clone(),
                            described: false,
                            rank: Some((part.name.to_lowercase() != needle, Group::Part)),
                            name,
                            location: within(&document.folder),
                            document: Some(document.id),
                            part: Some(part.data),
                            open: HomeMessage::OpenData(card.path.clone(), document.id, part.data),
                        });
                    }
                }
            }
        }
        for hits in [&mut projects, &mut folders, &mut documents] {
            hits.sort_by(|a, b| {
                (a.described.cmp(&b.described))
                    .then(a.rank.cmp(&b.rank))
                    .then_with(|| workspace_kit::ui::library::name_order(&a.name, &b.name))
            });
            hits.truncate(PER_GROUP);
        }
        [
            (words::projects_search_projects(), projects),
            (words::projects_search_folders(), folders),
            (words::projects_search_documents(), documents),
        ]
    }

    fn load_hit_thumbnails(&mut self) {
        let rows = self
            .search_hits()
            .into_iter()
            .flat_map(|(_, hits)| hits)
            .filter_map(|hit| Some((hit.path, hit.document?, hit.part)))
            .collect();
        self.load_dropdown_thumbnails(rows);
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
                // The press on the chip took the keyboard from the field.
                return icara::system_keyboard::focus(SEARCH_ID);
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
        icara::search_field(words::projects_search(), &self.home.search.text)
            .id(SEARCH_ID)
            .on_input(move |t| search(SearchMessage::Input(t)))
            .on_submit(search(SearchMessage::Submit))
            .scope(self.search_scope().map(|name| {
                (
                    words::projects_search_in(name),
                    search(SearchMessage::RemoveScope),
                )
            }))
    }

    /// Width of the search field in the header, narrower where the names of the path beside it
    /// need the room. It counts the names, not their letters, so the header stays as it is
    /// between pages as deep as each other.
    pub(crate) fn search_width(&self) -> f32 {
        self.beside_path(self.header_pills(), self.header_names_app())
            .clamp(LEAST_SEARCH, SEARCH_WIDTH)
    }

    /// Whether the logo in the header says the app's name beside its mark, which it leaves out
    /// where the names of the path, Import and Join need the room even beside the narrowest
    /// search field.
    pub(crate) fn header_names_app(&self) -> bool {
        self.beside_path(self.header_pills(), true) >= LEAST_SEARCH
    }

    /// How many of Import and Join the header shows: those that leave the logo and the path beside
    /// the narrowest search their room. The first page shows the others under its heading.
    pub(crate) fn header_pills(&self) -> usize {
        let fits = |pills: &usize| self.beside_path(*pills, false) >= LEAST_SEARCH;
        (1..=2).rev().find(fits).unwrap_or(0)
    }

    /// Room for the search in the header beside the first `pills` of Import and Join, about 12
    /// letters of each name of the path and the app's name in the logo when `named`.
    fn beside_path(&self, pills: usize, named: bool) -> f32 {
        let deep = self.breadcrumb().len() - 1;
        let beside =
            crate::home::header_controls(self.page(), pills, named) + icara::breadcrumb_room(deep);
        self.page().window.width - beside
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
                            preview: match (hit.part, hit.document) {
                                (Some(part), _) => icara::thumbnail(
                                    self.thumbnails.handle(&hit.path, part).as_ref(),
                                    icara::Icon::Part,
                                    40.0,
                                    26.0,
                                ),
                                (None, Some(d)) => self.document_preview(&hit.path, d, 40.0, 26.0),
                                (None, None) => {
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
        let dropdown = icara::results_dropdown(groups, words::projects_no_results());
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
