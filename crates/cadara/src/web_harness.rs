//! The shell in a browser without a window, for the tests of `web-check`.

use crate::explorer::ExplorerMessage;
use crate::history_mode::HistoryMessage;
use crate::home::HomeMessage;
use crate::{App, Message};

pub struct WebShell {
    app: App,
}

impl WebShell {
    /// Starts the shell on what the browser stores, as the page does.
    pub async fn start() -> Self {
        wasm_libc::init();
        let store = storage::fs::platform();
        store.load().await;
        crate::install_store(store);
        let mut shell = Self {
            app: App::new(false),
        };
        shell.run(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
        shell
    }

    /// Opens a new Part of a new project.
    pub fn new_part(&mut self) {
        let project = HomeMessage::CreateProject("Web check".into());
        self.run(Message::Home(project));
        let part = ExplorerMessage::NewDocument(project::FolderPath::Root, crate::workspaces::PART);
        self.run(Message::Home(HomeMessage::Explorer(part)));
    }

    /// Opens History and draws frames until its changes are read.
    pub fn open_history(&mut self) {
        self.run(Message::History(HistoryMessage::Open));
        while self.app.reads_history() {
            self.run(Message::Poll);
        }
    }

    /// What the selected change did, `None` in the present.
    #[must_use]
    pub fn selected_change(&self) -> Option<String> {
        self.app.selected_change()
    }

    /// Runs `message` and builds the window it leaves, dropping the tasks it returns.
    fn run(&mut self, message: Message) {
        let _ = self.app.update(message);
        let _ = self.app.view();
    }
}
