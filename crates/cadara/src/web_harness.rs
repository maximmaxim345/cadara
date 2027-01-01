//! The shell in a browser without a window, for the tests of `web-check`.

use crate::explorer::ExplorerMessage;
use crate::history_mode::HistoryMessage;
use crate::home::HomeMessage;
use crate::session_boxes::{BoxMessage, Field, Typed};
use crate::{App, Message};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

pub struct WebShell {
    app: App,
}

#[allow(
    clippy::future_not_send,
    reason = "the browser runs the shell on its own thread"
)]
impl WebShell {
    /// Starts the shell on what the browser stores, as the page does.
    pub async fn start() -> Self {
        wasm_libc::init();
        let store = storage::fs::platform();
        store.load().await;
        crate::install_store(store);
        crate::worker::take_jobs();
        let mut shell = Self {
            app: App::new(false),
        };
        shell.run(Message::WindowResized(iced::Size::new(1280.0, 800.0)));
        shell
    }

    /// Like [`Self::start`], and listens to the page as the app does. From then on the page has the
    /// phone keyboard of the app, which takes the focus from any other one.
    pub async fn start_listening() -> Self {
        wasm_libc::init();
        crate::web::install();
        Self::start().await
    }

    /// The connection settings active in this tab.
    #[must_use]
    pub fn connection_settings(&self) -> session::Settings {
        self.app.sessions.settings()
    }

    /// Enters the given fields in Connection settings and waits for Save.
    pub async fn save_relay(&mut self, address: Option<&str>, password: &str) {
        self.enter_relay(address, password);
        self.save_settings().await;
    }

    /// Explicitly chooses a relay without a password before pressing Save.
    pub async fn save_passwordless_relay(&mut self, address: &str) {
        self.enter_relay(Some(address), "");
        self.run(Message::SessionBox(BoxMessage::PasswordlessRelay(true)));
        self.save_settings().await;
    }

    fn enter_relay(&mut self, address: Option<&str>, password: &str) {
        self.run(Message::SessionBox(BoxMessage::Settings));
        for (field, value) in [
            (Field::Relay, address),
            (Field::RelayPassword, Some(password)),
        ] {
            if let Some(value) = value {
                self.run(Message::SessionBox(BoxMessage::Type(
                    field,
                    Typed(value.into()),
                )));
            }
        }
    }

    async fn save_settings(&mut self) {
        use iced::futures::StreamExt;
        let task = self.app.update(Message::SessionBox(BoxMessage::Submit));
        if let Some(mut actions) = iced_runtime::task::into_stream(task) {
            while let Some(action) = actions.next().await {
                if let iced_runtime::Action::Output(
                    message @ Message::SessionBox(BoxMessage::Stored(_)),
                ) = action
                {
                    self.run(message);
                    break;
                }
            }
        }
    }

    /// Opens the browser keyboard as a password field would and returns its dismissal.
    pub fn password_keyboard(value: &str) -> impl FnOnce() {
        crate::web::password_keyboard(value)
    }

    /// Opens a new Part of a new project.
    pub fn new_part(&mut self) {
        let project = HomeMessage::CreateProject("Web check".into());
        self.run(Message::Home(project));
        self.add_part();
    }

    /// Creates another Part in the same project.
    pub fn add_part(&mut self) {
        let part = ExplorerMessage::NewDocument(project::FolderPath::Root, crate::workspaces::PART);
        self.run(Message::Home(HomeMessage::Explorer(part)));
    }

    /// Runs the save the page requests on either change of visibility.
    pub fn visibility_changed(&mut self) {
        self.run(Message::PageHidden);
    }

    /// Polls writes and returns whether the failed save banner shows.
    pub fn poll_save_banner(&mut self) -> bool {
        self.app.poll_autosave();
        matches!(
            self.app.file_error,
            Some((_, false, crate::project_io::ErrorOn::Saving))
        )
    }

    /// Gives the open project its saved join state and resumes it as on open.
    ///
    /// # Panics
    /// If there is no open project.
    pub fn resume_guest(&mut self, write: impl FnOnce(&std::path::Path, &project::Project)) {
        let path = self
            .app
            .project_path()
            .expect("a project is open")
            .to_owned();
        write(&path, &self.app.project);
        self.app.join_again(&path);
        self.app.pump_sessions();
    }

    /// Opens History and draws frames until its changes are read.
    pub fn open_history(&mut self) {
        self.run(Message::History(HistoryMessage::Open));
        while self.app.reads_history() {
            self.run(Message::Poll);
        }
    }

    /// Lets the page go on until the banner shows, for up to `seconds`, and returns what it says.
    pub async fn banner(&mut self, seconds: u32) -> Option<String> {
        for _ in 0..seconds * 10 {
            if let Some((text, false, _)) = &self.app.file_error {
                return Some(text.clone());
            }
            let wait = js_sys::Promise::new(&mut |resolve, _| {
                web_sys::window()
                    .expect("a test runs in a page")
                    .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 100)
                    .expect("a page has timers");
            });
            let _ = wasm_bindgen_futures::JsFuture::from(wait).await;
            self.run(Message::Poll);
        }
        None
    }

    /// Closes the banner as its close button does.
    pub fn close_banner(&mut self) {
        self.run(Message::File(
            crate::project_io::FileMessage::DismissFileError,
        ));
    }

    /// What the selected change did, `None` in the present.
    #[must_use]
    pub fn selected_change(&self) -> Option<String> {
        self.app.selected_change()
    }

    /// Clicks a field, selects its text, runs the page's clipboard event and
    /// returns the edits the field sent.
    ///
    /// # Panics
    /// If the test renderer is unavailable.
    pub async fn clipboard_field(value: &str, password: bool, event: impl FnOnce()) -> Vec<String> {
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::{operation, Tree};
        use iced::advanced::{clipboard, layout, mouse, Layout, Shell};
        use iced::{Event, Pixels, Rectangle, Size};

        icara::pointer::note_kind(icara::pointer::Kind::Mouse);
        let renderer = iced::Renderer::new(icara::fonts::SANS, Pixels(16.0), Some("tiny-skia"))
            .await
            .expect("tiny-skia renders headless");
        let id = iced::widget::Id::new("clipboard");
        let input = iced::widget::text_input("", value)
            .id(id.clone())
            .on_input(std::convert::identity);
        let mut field = if password {
            icara::system_keyboard::password(input.secure(true), value)
        } else {
            icara::system_keyboard(input, value)
        };
        let mut tree = Tree::new(&field);
        let size = Size::new(240.0, 60.0);
        let widget = field.as_widget_mut();
        let node = widget.layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let layout = Layout::new(&node);
        let mut messages = Vec::new();
        let mut send = |tree: &mut Tree, event| {
            widget.update(
                tree,
                &event,
                layout,
                mouse::Cursor::Available(layout.bounds().center()),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(size),
            );
        };
        send(
            &mut tree,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        );
        send(
            &mut tree,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        );
        widget.operate(
            &mut tree,
            layout,
            &renderer,
            &mut operation::text_input::select_all(id),
        );
        let mut redraw = || {
            widget.update(
                &mut tree,
                &Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now(),
                )),
                layout,
                mouse::Cursor::Unavailable,
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &Rectangle::with_size(size),
            );
        };
        redraw();
        event();
        redraw();
        messages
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
