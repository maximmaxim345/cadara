//! The starter designs of the Projects page: finished Parts a user copies, resizes and prints.

use crate::home::HomeMessage;
use crate::layout::{Page, SizeClass};
use crate::{App, Message};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use storage::files;
use workspace_kit::kinds::WorkspaceState;

/// Size of the shipped pictures in pixels, twice the height a tile shows them at.
pub const PICTURE: (u32, u32) = (368, 230);
/// Height of the picture on a tile, and on Phone.
const PICTURE_HEIGHT: (f32, f32) = (115.0, 84.0);
/// Windows narrower than this show two tiles beside each other, wider ones four.
const FOUR_TILES: f32 = 760.0;

/// A finished design, one Part in a project log modeled in the app.
#[derive(Debug)]
pub struct Starter {
    pub name: &'static str,
    /// What its parameters change, as its tile says it.
    pub sizes: &'static str,
    /// Other words the header search finds it by.
    pub words: &'static [&'static str],
    pub log: &'static [u8],
    /// A PNG of [`PICTURE`] pixels.
    pub picture: &'static [u8],
}

macro_rules! starter {
    ($file:literal, $name:literal, $sizes:literal, $words:expr) => {
        Starter {
            name: $name,
            sizes: $sizes,
            words: $words,
            log: include_bytes!(concat!("../assets/starters/", $file, ".log")),
            picture: include_bytes!(concat!("../assets/starters/", $file, ".png")),
        }
    };
}

/// The designs in the order the Projects page shows them.
pub const STARTERS: [Starter; 4] = [
    starter!(
        "wall-bracket",
        "Wall bracket",
        "Arms, width, thickness, screw holes",
        &["shelf", "angle", "corner", "mount", "holder"]
    ),
    starter!(
        "d-shaft-knob",
        "Knob for a D shaft",
        "Diameter, height, shaft, play",
        &["dial", "handle", "potentiometer", "button"]
    ),
    starter!(
        "hinge",
        "Print-in-place hinge",
        "Length, leaves, pin, play, screw holes",
        &["door", "joint", "flap"]
    ),
    starter!(
        "box-with-lid",
        "Box with loose lid",
        "Inside size, wall, play of the lid",
        &["case", "enclosure", "container", "housing", "cover"]
    ),
];

#[derive(Debug, thiserror::Error)]
pub enum AddStarterError {
    #[error("The bundled design could not be read. {0}")]
    Load(#[from] files::LoadError),
    #[error("The project's folder could not be made: {0}.")]
    Folder(#[from] std::io::Error),
    #[error("The project could not be saved. {0}")]
    Save(#[from] files::SaveError),
}

impl Starter {
    /// Whether the header search finds the design by `needle`, which is lowercase.
    #[must_use]
    pub fn matches(&self, needle: &str) -> bool {
        self.name.to_lowercase().contains(needle)
            || self.words.iter().any(|word| word.contains(needle))
    }

    /// Copies the design into a new project of Personal named like it, returning its folder.
    ///
    /// # Errors
    /// Returns [`AddStarterError`] when the project can not be written.
    pub fn add(
        &self,
        root: &Path,
        reg: &project::ModuleRegistry,
    ) -> Result<PathBuf, AddStarterError> {
        let project = files::deserialize_project(self.log, reg)?.as_new_project();
        let collection = storage::layout::collection_dir(root, storage::layout::PERSONAL);
        let store = storage::fs::store();
        store.create_dir_all(&collection)?;
        let mut path = collection.join(self.name);
        let mut n = 2;
        // Creating the folder claims the name, also from another window.
        while let Err(e) = store.create_dir(&path) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.into());
            }
            path = collection.join(format!("{} ({n})", self.name));
            n += 1;
        }
        files::create_project_folder(&path, &project, reg)?;
        Ok(path)
    }
}

/// The pictures of [`STARTERS`], decoded once so every frame draws the same images.
static PICTURES: LazyLock<Vec<iced::widget::image::Handle>> = LazyLock::new(|| {
    STARTERS
        .iter()
        .map(|starter| {
            let pixels =
                image::load_from_memory_with_format(starter.picture, image::ImageFormat::Png)
                    .expect("the bundled pictures are PNG files")
                    .into_rgba8();
            iced::widget::image::Handle::from_rgba(
                pixels.width(),
                pixels.height(),
                pixels.into_raw(),
            )
        })
        .collect()
});

/// The picture of the design at `index` of [`STARTERS`].
pub(crate) fn picture<'a>(index: usize, width: f32, height: f32) -> iced::Element<'a, Message> {
    icara::thumbnail(PICTURES.get(index), icara::Icon::Part, width, height)
}

impl App {
    /// The section of the Projects page with a tile per design.
    pub(crate) fn starter_section(page: Page) -> iced::Element<'static, Message> {
        let phone = page.class == SizeClass::Phone;
        let columns = if page.window.width < FOUR_TILES { 2 } else { 4 };
        let height = if phone {
            PICTURE_HEIGHT.1
        } else {
            PICTURE_HEIGHT.0
        };
        #[allow(clippy::cast_precision_loss)]
        let width = height * PICTURE.0 as f32 / PICTURE.1 as f32;
        let tiles = STARTERS
            .iter()
            .enumerate()
            .map(|(index, starter)| {
                icara::tile(
                    picture(index, width, height),
                    starter.name,
                    (!phone).then_some(starter.sizes),
                    "Use",
                    Message::Home(HomeMessage::UseStarter(index)),
                )
                .into()
            })
            .collect();
        let line = if phone {
            "Use makes your own copy, then change its sizes."
        } else {
            "Finished designs that print as they lie. Use makes your own copy, then change its sizes."
        };
        iced::widget::column![
            iced::widget::column![
                icara::display_heading("Starter designs"),
                iced::widget::text(line).size(icara::theme::TEXT_BODY),
            ]
            .spacing(4),
            crate::home::card_grid(tiles, columns),
        ]
        .spacing(12)
        .into()
    }

    /// Copies the design at `index` of [`STARTERS`] into a new project and opens it with its
    /// parameters showing.
    pub(crate) fn use_starter(&mut self, index: usize) {
        let Some(starter) = STARTERS.get(index) else {
            return;
        };
        let path = match starter.add(&storage::layout::projects_root(), &self.reg) {
            Ok(path) => path,
            Err(e) => {
                log::error!("adding a starter design failed: {e}");
                self.report_file_error(format!("Adding {} failed. {e}", starter.name));
                return;
            }
        };
        self.rescan();
        self.open_project_file(&path);
        let Some(document) = self
            .project_view_of(&path)
            .and_then(|view| Some(view.documents().next()?.id))
        else {
            return;
        };
        self.open_tab(&path, document);
        self.with_workspace(WorkspaceState::show_parameters);
        self.show_panels(true);
    }
}
