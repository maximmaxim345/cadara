//! Reads the projects the first listing found no current card of, as after an update, while the
//! Projects page shows their names.

use crate::App;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use workspace_kit::ui::library::{self, ProjectCard};

#[derive(Default)]
pub struct CardReads {
    /// Cards that were read, by path, which wait for the others of the page.
    read: BTreeMap<PathBuf, ProjectCard>,
    /// Whether each frame reads one instead of a thread, as the browser always does.
    by_frame: bool,
    /// What the thread reads.
    #[cfg(not(target_arch = "wasm32"))]
    landing: Option<Receiver<ProjectCard>>,
    /// Whether the thread ended without reading them all, so no other one starts.
    #[cfg(not(target_arch = "wasm32"))]
    broken: bool,
}

impl CardReads {
    const fn reads_by_frame(&self) -> bool {
        cfg!(target_arch = "wasm32") || self.by_frame
    }

    /// Has each frame read one, as in the browser.
    #[cfg(debug_driver)]
    pub(crate) const fn read_by_frame(&mut self) {
        self.by_frame = true;
    }
}

impl App {
    /// Whether a project still waits for its card.
    pub(crate) fn reads_cards(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.card_reads.broken {
            return false;
        }
        self.home_listing.projects.iter().any(ProjectCard::waits)
    }

    /// Whether the next frame is to read a card ([`Self::read_card_of_frame`]).
    pub(crate) fn reads_cards_by_frame(&self) -> bool {
        self.card_reads.reads_by_frame() && self.reads_cards()
    }

    /// Reads one card, of the page on screen first.
    pub(crate) fn read_card_of_frame(&mut self) {
        if !self.reads_cards_by_frame() {
            return;
        }
        let of_page = self.shown_cards().into_iter();
        let next = of_page
            .chain(&self.home_listing.projects)
            .find(|card| card.waits() && !self.card_reads.read.contains_key(&card.path))
            .cloned();
        if let Some(next) = next {
            let read = self.read_card(&next);
            self.card_reads.read.insert(next.path, read);
        }
    }

    /// Shows the cards read since the last call. Those of the page on screen show together once
    /// all of them are read, so the page moves once at most.
    pub(crate) fn poll_card_reads(&mut self) {
        if !self.reads_cards() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.card_reads.reads_by_frame() {
            self.poll_card_thread();
        }
        if self.card_reads.read.is_empty() {
            return;
        }
        let mut on_page = BTreeSet::new();
        if self.active_tab == crate::home::ActiveTab::Projects {
            let shown = self.shown_cards().into_iter().filter(|card| card.waits());
            on_page.extend(shown.map(|card| card.path.clone()));
        }
        let mut read = std::mem::take(&mut self.card_reads.read);
        if !on_page.iter().all(|path| read.contains_key(path)) {
            let (keep, show) = read
                .into_iter()
                .partition(|(path, _)| on_page.contains(path));
            (self.card_reads.read, read) = (keep, show);
        }
        self.show_cards(read);
    }

    /// Reads every project that waits for its card now, holding up the window meanwhile.
    pub(crate) fn finish_card_reads(&mut self) {
        if !self.reads_cards() {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(landing) = self.card_reads.landing.take() {
            let landed = landing.iter().map(|card| (card.path.clone(), card));
            self.card_reads.read.extend(landed);
        }
        let mut read = std::mem::take(&mut self.card_reads.read);
        for card in self.waiting_cards() {
            read.entry(card.path.clone())
                .or_insert_with(|| self.read_card(&card));
        }
        self.show_cards(read);
    }

    /// The card of the project at `path`, read now when it still waits, for what is decided by it.
    pub(crate) fn read_listed(&mut self, path: &Path) -> Option<&ProjectCard> {
        let waiting = self.home_listing.project(path).filter(|card| card.waits());
        if let Some(card) = waiting.cloned() {
            let read = self.card_reads.read.remove(path);
            let read = read.unwrap_or_else(|| self.read_card(&card));
            self.show_cards(BTreeMap::from([(card.path, read)]));
        }
        self.home_listing.project(path)
    }

    fn show_cards(&mut self, read: BTreeMap<PathBuf, ProjectCard>) {
        if read.is_empty() {
            return;
        }
        self.home_listing.take_cards(read);
        self.drop_stale_tag_filter();
        self.load_card_thumbnails();
    }

    /// The projects that wait for their card, those of the page on screen first.
    fn waiting_cards(&self) -> Vec<ProjectCard> {
        let shown = self.shown_cards().into_iter();
        let shown: BTreeSet<&Path> = shown.map(|card| card.path.as_path()).collect();
        let mut waiting: Vec<_> = (self.home_listing.projects.iter())
            .filter(|card| card.waits())
            .cloned()
            .collect();
        waiting.sort_by_key(|card| !shown.contains(card.path.as_path()));
        waiting
    }

    fn read_card(&self, waiting: &ProjectCard) -> ProjectCard {
        let root = storage::layout::projects_root();
        library::read_waiting(&root, &self.reg, self.home_listing_user, waiting)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_card_thread(&mut self) {
        let Some(landing) = &self.card_reads.landing else {
            self.start_card_reads();
            return;
        };
        loop {
            match landing.try_recv() {
                Ok(card) => {
                    self.card_reads.read.insert(card.path.clone(), card);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        self.card_reads.landing = None;
        let mut waiting = self
            .home_listing
            .projects
            .iter()
            .filter(|card| card.waits());
        if waiting.any(|card| !self.card_reads.read.contains_key(&card.path)) {
            log::error!("the thread reading the project cards ended early");
            let read = std::mem::take(&mut self.card_reads.read);
            self.show_cards(read);
            self.card_reads.broken = true;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_card_reads(&mut self) {
        let waiting = self.waiting_cards();
        let (reg, user) = (self.reg.clone(), self.home_listing_user);
        let (land, landing) = channel();
        let read = move || {
            let root = storage::layout::projects_root();
            for card in waiting {
                let read = library::read_waiting(&root, &reg, user, &card);
                // The shell lists as another user now.
                if land.send(read).is_err() {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("cards".into());
        if let Err(e) = thread.spawn(read) {
            log::error!("starting to read the project cards failed: {e}");
        }
        self.card_reads.landing = Some(landing);
    }
}
