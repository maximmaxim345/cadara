//! The Projects tab: recent projects, collections, and the overview of
//! the opened project, per `docs/mockups/projects.png` and friends.

/// Which top-level tab is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTab {
    /// The modeling workspace of the opened document.
    #[default]
    Document,
    /// The projects browser.
    Projects,
}

/// Page shown inside the Projects tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HomeView {
    /// Recent projects, collections, learning center.
    #[default]
    Overview,
    /// Projects of one collection.
    Collection(String),
    /// Documents of a project, optionally inside one of its folders.
    Project {
        path: PathBuf,
        folder: Option<project::Path>,
    },
}

impl HomeView {
    /// Project file this page shows.
    pub fn project_path(&self) -> Option<&Path> {
        match self {
            Self::Project { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// Interactions of the Projects tab.
#[derive(Debug, Clone)]
pub enum HomeMessage {
    Show,
    Back,
    Search(String),
    OpenCollection(String),
    OpenProject(PathBuf),
    NewProject(String),
    OpenDocument(PathBuf, project::DocumentId),
    NewPart,
    NewAssembly,
}

use crate::ui::library::{Listing, ProjectCard};
use crate::{ui, App, Message};
use assembly_module::AssemblyModule;
use modeling_module::ModelingModule;
use std::path::{Path, PathBuf};

impl App {
    /// Shows `view` on the Projects tab.
    pub(crate) fn navigate(&mut self, view: HomeView) {
        self.home_view = view;
        self.active_tab = ActiveTab::Projects;
        self.release_unused_projects();
    }

    pub(crate) fn update_home(&mut self, message: HomeMessage) {
        match message {
            HomeMessage::Show => {
                self.active_tab = ActiveTab::Projects;
                self.rescan();
            }
            HomeMessage::Back => {
                let view = match &self.home_view {
                    HomeView::Project { path, .. } => self
                        .home_listing
                        .project(path)
                        .map_or(HomeView::Overview, |c| {
                            HomeView::Collection(c.collection.clone())
                        }),
                    _ => HomeView::Overview,
                };
                self.navigate(view);
            }
            HomeMessage::Search(text) => self.home_search = text,
            HomeMessage::OpenCollection(name) => self.navigate(HomeView::Collection(name)),
            HomeMessage::OpenProject(path) => self.open_project_file(&path),
            HomeMessage::NewProject(collection) => self.new_project(&collection),
            HomeMessage::OpenDocument(path, document_id) => self.open_tab(&path, document_id),
            HomeMessage::NewPart | HomeMessage::NewAssembly => {
                let Some(path) = self.home_view.project_path().map(Path::to_path_buf) else {
                    return;
                };
                let assembly = matches!(message, HomeMessage::NewAssembly);
                let mut created = None;
                let result = self.edit_project(&path, |view, cb| {
                    let count = view.documents().count();
                    let name = format!(
                        "{} {}",
                        if assembly { "Assembly" } else { "Part" },
                        count + 1
                    );
                    let path = project::Path::in_folder(&project::FolderPath::Root, &name)?;
                    let mut doc = view.create_document(cb, path);
                    created = Some(doc.id);
                    if assembly {
                        let _ = doc.create_data::<AssemblyModule>();
                    } else {
                        let _ = doc.create_data::<ModelingModule>();
                    }
                    Ok::<(), project::PathCreationError>(())
                });
                if let Err(e) = result {
                    self.report_file_error(format!("Creating the document failed. {e}"));
                }
                if let Some(document_id) = created {
                    self.open_tab(&path, document_id);
                }
            }
        }
    }

    /// Creates an empty project in the collection and shows its page.
    fn new_project(&mut self, collection: &str) {
        let root = ui::library::projects_root();
        let dir = ui::library::collection_dir(&root, collection);
        let path = ui::library::free_project_path(&dir, "New Project");
        let written = std::fs::create_dir_all(&dir)
            .map_err(ui::files::SaveError::from)
            .and_then(|()| ui::files::write_project(&path, &project::Project::new()));
        if let Err(e) = written {
            log::error!("saving new project failed: {e}");
            self.report_file_error(format!("Creating the project failed. {e}"));
            return;
        }
        self.open_project_file(&path);
    }

    /// The Projects tab: tab strip over the projects browser.
    pub(crate) fn home_page(&self) -> iced::Element<'_, Message> {
        let path = self.home_view.project_path();
        let documents: Vec<(project::DocumentId, String, bool)> = path
            .and_then(|p| self.project_view_of(p))
            .map(|view| {
                let mut docs: Vec<_> = view
                    .documents()
                    .map(|d| {
                        let assembly = d.open_data_by_type::<AssemblyModule>().next().is_some();
                        (d.id, d.name().into_owned(), assembly)
                    })
                    .collect();
                docs.sort_by(|a, b| a.1.cmp(&b.1));
                docs
            })
            .unwrap_or_default();
        let project_name = path
            .and_then(Path::file_stem)
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let page = iced::widget::column![
            icara::tab_strip(self.tab_bar()),
            page(
                &self.home_view,
                &self.home_listing,
                &self.home_search,
                &project_name,
                &documents,
            ),
        ];
        let mut layers = iced::widget::stack![page];
        if let Some(banner) = self.file_error_banner() {
            layers = layers.push(banner);
        }
        if let Some(dialog) = self.close_tab_dialog() {
            layers = layers.push(dialog);
        }
        layers.into()
    }
}

/// The page body of the Projects tab (below the tab strip).
pub fn page<'a>(
    view: &HomeView,
    listing: &Listing,
    search: &str,
    project_name: &str,
    documents: &[(project::DocumentId, String, bool)],
) -> iced::Element<'a, Message> {
    use iced::widget::{column, scrollable};

    let body = match view {
        HomeView::Overview => overview(listing, search),
        HomeView::Collection(name) => collection_page(name, listing, search),
        HomeView::Project { path, .. } => project_page(path, project_name, documents),
    };
    iced::widget::container(column![
        chrome_row(view, search, project_name),
        scrollable(
            iced::widget::container(body)
                .padding(iced::Padding {
                    top: 18.0,
                    left: 48.0,
                    right: 48.0,
                    bottom: 24.0,
                })
                .width(iced::Length::Fill),
        )
        .height(iced::Length::Fill),
    ])
    .style(|_theme| iced::widget::container::Style {
        background: Some(iced::Background::Color(icara::theme::PANEL)),
        text_color: Some(icara::theme::INK),
        ..iced::widget::container::Style::default()
    })
    .width(iced::Length::Fill)
    .height(iced::Length::Fill)
    .into()
}

/// Navigation arrows, wordmark, breadcrumb, the Import button, and the
/// search field.
fn chrome_row<'a>(view: &HomeView, search: &str, project_name: &str) -> iced::Element<'a, Message> {
    use iced::widget::{row, text};

    let back_enabled = *view != HomeView::Overview;
    let crumb = match view {
        HomeView::Overview => String::new(),
        HomeView::Collection(name) => format!("/  {name}"),
        HomeView::Project { .. } => format!("/  {project_name}"),
    };
    row![
        icara::icon_button(
            "\u{2039}",
            back_enabled.then_some(Message::Home(HomeMessage::Back))
        ),
        icara::icon_button("\u{203a}", Option::<Message>::None),
        icara::heading("CADara"),
        text(crumb).size(15),
        iced::widget::space().width(iced::Length::Fill),
        icara::pill_button(
            "Import",
            cfg!(not(target_arch = "wasm32")).then_some(Message::ImportProject)
        ),
        iced::widget::text_input("Search", search)
            .on_input(|t| Message::Home(HomeMessage::Search(t)))
            .size(14)
            .width(220),
    ]
    .spacing(12)
    .padding(iced::Padding {
        top: 10.0,
        left: 16.0,
        right: 16.0,
        bottom: 10.0,
    })
    .align_y(iced::Alignment::Center)
    .into()
}

fn matches(search: &str, name: &str) -> bool {
    search.is_empty() || name.to_lowercase().contains(&search.to_lowercase())
}

/// Lays cards out three per row.
fn card_grid<'a>(
    mut sections: iced::widget::Column<'a, Message>,
    mut cards: Vec<iced::Element<'a, Message>>,
) -> iced::widget::Column<'a, Message> {
    while !cards.is_empty() {
        let take = cards.len().min(3);
        let chunk: Vec<_> = cards.drain(..take).collect();
        sections = sections.push(icara::card_row(chunk, 3));
    }
    sections
}

/// Recent projects, collections, and the learning center.
fn overview<'a>(listing: &Listing, search: &str) -> iced::Element<'a, Message> {
    use iced::widget::column;

    let recent: Vec<iced::Element<'a, Message>> = listing
        .projects
        .iter()
        .filter(|p| matches(search, &p.name))
        .take(6)
        .map(project_card)
        .collect();
    let mut sections = column![].spacing(16);
    sections = sections.push(icara::display_heading("Recent Projects"));
    if recent.is_empty() {
        sections = sections.push(
            iced::widget::text("No projects yet. Create one in a collection below.").size(14),
        );
    } else {
        sections = card_grid(sections, recent);
    }
    sections = sections.push(icara::display_heading("Collections"));
    let collections: Vec<iced::Element<'a, Message>> = listing
        .collections
        .iter()
        .map(|c| {
            icara::card(
                c.name.clone(),
                c.description.clone(),
                String::new(),
                Some(Message::Home(HomeMessage::OpenCollection(c.name.clone()))),
            )
            .into()
        })
        .collect();
    sections = card_grid(sections, collections);
    sections = sections.push(icara::display_heading("Learning Center"));
    let lessons: Vec<iced::Element<'a, Message>> = [
        (
            "Getting Started with CAD",
            "Learn the basics of CAD and start creating your first project",
        ),
        (
            "Assembly Design Workflow",
            "Learn how to create and manage complex assemblies efficiently",
        ),
        (
            "Sketch Like a Pro",
            "Improve your sketching skills and create precise 2D drawings",
        ),
    ]
    .into_iter()
    .map(|(title, body)| icara::card(title, body, "coming soon", Option::<Message>::None).into())
    .collect();
    card_grid(sections, lessons).into()
}

/// The projects of one collection plus a new-project card.
fn collection_page<'a>(name: &str, listing: &Listing, search: &str) -> iced::Element<'a, Message> {
    use iced::widget::{column, row, text};

    let cards: Vec<iced::Element<'a, Message>> = listing
        .projects
        .iter()
        .filter(|p| p.collection == name && matches(search, &p.name))
        .map(project_card)
        .chain(std::iter::once(
            icara::card(
                "New Project",
                "Start a blank project in this collection.",
                "+",
                Some(Message::Home(HomeMessage::NewProject(name.to_string()))),
            )
            .into(),
        ))
        .collect();
    let count = cards.len() - 1;
    let mut sections = column![row![
        icara::display_heading(name.to_string()),
        text(if count == 1 {
            "\u{b7}  1 project".to_string()
        } else {
            format!("\u{b7}  {count} projects")
        })
        .size(15),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center)]
    .spacing(16);
    sections = card_grid(sections, cards);
    sections.into()
}

/// Documents of the opened project: parts and assemblies.
fn project_page<'a>(
    path: &Path,
    project_name: &str,
    documents: &[(project::DocumentId, String, bool)],
) -> iced::Element<'a, Message> {
    use iced::widget::{column, row, text};

    let folder = |label: &'static str| {
        row![text("\u{1f5c0}").size(16), text(label).size(16)]
            .spacing(10)
            .align_y(iced::Alignment::Center)
    };
    let entry = |id: project::DocumentId, name: &str| {
        row![
            iced::widget::space().width(24),
            icara::tool_button(
                name.to_string(),
                false,
                Some(Message::Home(HomeMessage::OpenDocument(
                    path.to_path_buf(),
                    id
                ))),
            )
            .width(320),
        ]
        .align_y(iced::Alignment::Center)
    };
    let action = |label: &'static str, message: Message| {
        row![
            iced::widget::space().width(24),
            icara::pill_button(label, Some(message)),
        ]
        .align_y(iced::Alignment::Center)
    };
    let mut list = column![].spacing(8);
    list = list.push(folder("Parts"));
    for (id, name, _) in documents.iter().filter(|(_, _, assembly)| !assembly) {
        list = list.push(entry(*id, name));
    }
    list = list.push(action("New Part", Message::Home(HomeMessage::NewPart)));
    list = list.push(folder("Assemblies"));
    for (id, name, _) in documents.iter().filter(|(_, _, assembly)| *assembly) {
        list = list.push(entry(*id, name));
    }
    list = list.push(action(
        "New Assembly",
        Message::Home(HomeMessage::NewAssembly),
    ));
    column![icara::display_heading(project_name.to_string()), list]
        .spacing(20)
        .into()
}

/// One recent/collection project card.
fn project_card<'a>(p: &ProjectCard) -> iced::Element<'a, Message> {
    icara::card(
        p.name.clone(),
        "CADara project".to_string(),
        format!("in {}", p.collection),
        Some(Message::Home(HomeMessage::OpenProject(p.path.clone()))),
    )
    .into()
}
