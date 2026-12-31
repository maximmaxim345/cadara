//! The shell in a browser without a window, for the tests of `web-check`.

use crate::explorer::ExplorerMessage;
use crate::history_mode::HistoryMessage;
use crate::home::HomeMessage;
use crate::{App, Message};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

pub struct WebShell {
    app: App,
}

impl WebShell {
    /// Starts the shell on what the browser stores, as the page does.
    pub async fn start() -> Self {
        wasm_libc::init();
        crate::web::install();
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

    /// Whether a canvas of the page gets the press of a key that `press` describes, or the browser
    /// keeps it.
    #[must_use]
    pub fn canvas_gets(&self, press: impl FnOnce(&web_sys::KeyboardEventInit)) -> bool {
        let document = web_sys::window()
            .and_then(|window| window.document())
            .expect("a test runs in a page");
        let canvas = document
            .create_element("canvas")
            .expect("a page has canvases");
        let body = document.body().expect("a page has a body");
        body.append_child(&canvas).expect("a body takes a canvas");
        let got = Rc::new(Cell::new(false));
        let gets = got.clone();
        let listener = Closure::<dyn FnMut()>::new(move || gets.set(true));
        canvas
            .add_event_listener_with_callback("keydown", listener.as_ref().unchecked_ref())
            .expect("a canvas takes a listener");
        let init = web_sys::KeyboardEventInit::new();
        press(&init);
        init.set_bubbles(true);
        let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
            .expect("a page makes key events");
        canvas.dispatch_event(&event).expect("a canvas takes a key");
        canvas.remove();
        got.get()
    }

    /// Runs `message` and builds the window it leaves, dropping the tasks it returns.
    fn run(&mut self, message: Message) {
        let _ = self.app.update(message);
        let _ = self.app.view();
    }
}
