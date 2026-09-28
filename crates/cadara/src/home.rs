//! The Projects tab: recent projects, collections, and the overview of
//! the opened project, per `docs/mockups/projects.png` and friends.

use std::path::PathBuf;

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
    /// Documents of the opened project.
    ProjectOverview,
}

/// One project file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCard {
    pub name: String,
    pub path: PathBuf,
    pub collection: String,
    /// Seconds since the epoch, for recency sorting.
    pub modified: u64,
}

/// Cached directory scan backing the Projects tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    pub projects: Vec<ProjectCard>,
    pub collections: Vec<String>,
}

/// Root folder holding all projects, `$CADARA_PROJECTS_DIR` or
/// `~/CADara`.
#[must_use]
pub fn projects_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CADARA_PROJECTS_DIR") {
        return dir.into();
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("CADara")
}

/// Scans the projects root: `.cadara` files in the root count as the
/// Personal collection, each subfolder is its own collection.
#[must_use]
pub fn scan(root: &std::path::Path) -> Listing {
    let mut projects: Vec<ProjectCard> = Vec::new();
    let mut collections = vec!["Personal".to_string()];
    let mut visit = |dir: &std::path::Path, collection: &str| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "cadara") {
                let name = path
                    .file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                projects.push(ProjectCard {
                    name,
                    path,
                    collection: collection.to_string(),
                    modified,
                });
            }
        }
    };
    visit(root, "Personal");
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                if !collections.contains(&name) {
                    collections.push(name.clone());
                }
                visit(&path, &name);
            }
        }
    }
    projects.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    // Personal leads, the rest alphabetical.
    collections.sort_by(|a, b| (a != "Personal").cmp(&(b != "Personal")).then(a.cmp(b)));
    Listing {
        projects,
        collections,
    }
}

use crate::Message;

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
        HomeView::ProjectOverview => project_page(project_name, documents),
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
        HomeView::ProjectOverview => format!("/  {project_name}"),
    };
    row![
        icara::icon_button("\u{2039}", back_enabled.then_some(Message::HomeBack)),
        icara::icon_button("\u{203a}", Option::<Message>::None),
        icara::heading("CADara"),
        text(crumb).size(15),
        iced::widget::space().width(iced::Length::Fill),
        icara::pill_button(
            "Import",
            cfg!(not(target_arch = "wasm32")).then_some(Message::ImportProject)
        ),
        iced::widget::text_input("Search", search)
            .on_input(Message::HomeSearch)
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
        .map(|name| {
            let body = if name == "Personal" {
                "Your private project space.".to_string()
            } else {
                format!("Projects in {name}.")
            };
            icara::card(
                name.clone(),
                body,
                String::new(),
                Some(Message::OpenCollection(name.clone())),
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
                Some(Message::NewProject(name.to_string())),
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
            icara::tool_button(name.to_string(), false, Some(Message::OpenDocument(id))).width(320),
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
    list = list.push(action("New Part", Message::NewPartDocument));
    list = list.push(folder("Assemblies"));
    for (id, name, _) in documents.iter().filter(|(_, _, assembly)| *assembly) {
        list = list.push(entry(*id, name));
    }
    list = list.push(action("New Assembly", Message::NewAssemblyDocument));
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
        Some(Message::OpenProjectFile(p.path.clone())),
    )
    .into()
}

/// A fresh file path for a new project in the given collection,
/// `New Project.cadara` with a numeric suffix when taken.
#[must_use]
pub fn new_project_path(root: &std::path::Path, collection: &str) -> PathBuf {
    let dir = if collection == "Personal" {
        root.to_path_buf()
    } else {
        root.join(collection)
    };
    free_project_path(&dir, "New Project")
}

/// `<dir>/<stem>.cadara`, with a numeric suffix when taken.
#[must_use]
pub fn free_project_path(dir: &std::path::Path, stem: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}.cadara"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}).cadara"));
        n += 1;
    }
    candidate
}
