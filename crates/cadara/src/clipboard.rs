//! The result shown on a Copy button belongs to one press on one text.

use crate::Message;

#[derive(Default)]
pub(crate) struct CopyStatus {
    request: u64,
    pub result: Option<bool>,
}

impl CopyStatus {
    /// A later press or a different text invalidates any reply still on its way.
    pub const fn clear(&mut self) {
        self.request = self.request.wrapping_add(1);
        self.result = None;
    }

    pub fn write(&mut self, text: String, reply: fn(u64, bool) -> Message) -> iced::Task<Message> {
        self.clear();
        #[cfg(target_arch = "wasm32")]
        {
            let request = self.request;
            iced::Task::perform(crate::web::copy(text), move |done| reply(request, done))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = reply;
            self.result = Some(true);
            iced::clipboard::write(text)
        }
    }

    pub const fn finish(&mut self, request: u64, done: bool) {
        if self.request == request {
            self.result = Some(done);
        }
    }

    /// Turns the native result back into a pending browser request.
    #[cfg(debug_driver)]
    pub const fn delay(&mut self) -> u64 {
        self.result = None;
        self.request
    }
}
