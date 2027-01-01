//! Threads for builds and background outputs, and how a landing wakes the app.

use iced::futures::channel::mpsc;
use iced::futures::Stream;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::Mutex;

/// Where landed builds wake the app, once its subscription runs.
static WAKE: Mutex<Option<mpsc::UnboundedSender<()>>> = Mutex::new(None);

/// What waits for the next landing.
static WAITING: Mutex<Vec<iced::futures::channel::oneshot::Sender<()>>> = Mutex::new(Vec::new());

/// Runs the background outputs of a viewport.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn spawner() -> Arc<dyn computegraph::Spawn> {
    Arc::new(Threads)
}

/// Gives the memory dropped values left behind back to the system, on a thread of its own.
///
/// Only glibc keeps it for the threads that allocated it. A browser never takes memory back.
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    allow(clippy::missing_const_for_fn)
)]
pub fn return_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    std::thread::spawn(|| {
        // SAFETY: it takes the locks of the allocator like any allocation, and touches only free memory.
        unsafe { libc::malloc_trim(0) }
    });
}

/// Wakes the app, as a landing build does.
///
/// # Panics
/// Panics when a thread panicked while it woke the app.
pub fn wake() {
    if let Some(wake) = &*WAKE.lock().expect("no wake panics while holding the lock") {
        let _ = wake.unbounded_send(());
    }
    for waiting in WAITING
        .lock()
        .expect("no wake panics while holding the lock")
        .drain(..)
    {
        let _ = waiting.send(());
    }
}

/// Resolves at the first landing after this call.
///
/// # Panics
/// Panics when a thread panicked while it woke the app.
pub fn landed() -> impl std::future::Future<Output = ()> {
    let (waiting, landed) = iced::futures::channel::oneshot::channel();
    WAITING
        .lock()
        .expect("no wake panics while holding the lock")
        .push(waiting);
    async move {
        let _ = landed.await;
    }
}

/// Yields once for every landing from now on, in place of the stream an earlier call returned.
///
/// # Panics
/// Panics when a thread panicked while it woke the app.
pub fn landings() -> impl Stream<Item = ()> {
    let (wake, woken) = mpsc::unbounded();
    *WAKE.lock().expect("no wake panics while holding the lock") = Some(wake);
    woken
}

/// Runs `work` the user waits for on a thread of its own that [`exit`] counts like a build thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_kernel_work(work: impl FnOnce() + Send + 'static) {
    native::spawn(Box::new(work));
}

/// Lets the page draw during work that has no thread to run on there.
#[derive(Debug)]
pub struct Slices {
    #[cfg(target_arch = "wasm32")]
    since: std::cell::Cell<iced::time::Instant>,
}

impl Slices {
    /// The first one starts now.
    #[must_use]
    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(clippy::missing_const_for_fn, reason = "the page reads the clock")
    )]
    pub fn new() -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            since: std::cell::Cell::new(iced::time::Instant::now()),
        }
    }

    /// Ends the slice once it took long enough. Natively the work has a thread and goes on.
    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(clippy::unused_async, reason = "only the page waits")
    )]
    pub async fn pause(&self) {
        #[cfg(target_arch = "wasm32")]
        if self.since.get().elapsed() > web::SLICE {
            web::next_task().await;
            self.since.set(iced::time::Instant::now());
        }
    }
}

impl Default for Slices {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use web::drawn;

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::JsValue;

    /// How long the page works before it draws again.
    pub const SLICE: std::time::Duration = std::time::Duration::from_millis(12);

    /// How long a page that draws no frames, such as one in a hidden tab, waits for one, in
    /// milliseconds.
    const NO_FRAME: i32 = 100;

    /// Resolves once the page did what waited, such as drawing a frame. A timer, since a hidden
    /// page draws none.
    pub async fn next_task() {
        called(|window, then| after(window, then, 0)).await;
    }

    /// Resolves once the page drew what it shows now.
    pub async fn drawn() {
        called(|window, then| {
            window.request_animation_frame(then)?;
            after(window, then, NO_FRAME)
        })
        .await;
        // The frame is drawn after what waits for it ran.
        next_task().await;
    }

    fn after(window: &web_sys::Window, then: &js_sys::Function, time: i32) -> Result<i32, JsValue> {
        window.set_timeout_with_callback_and_timeout_and_arguments_0(then, time)
    }

    /// Resolves once the page calls what `ask` hands it.
    async fn called(ask: impl Fn(&web_sys::Window, &js_sys::Function) -> Result<i32, JsValue>) {
        let waited = js_sys::Promise::new(&mut |resolve, _| {
            let asked = web_sys::window().map(|window| ask(&window, &resolve));
            if !matches!(asked, Some(Ok(_))) {
                log::error!("the page gives no timer, so its work goes on at once");
                let _ = resolve.call0(&JsValue::NULL);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(waited).await;
    }
}

/// Ends the process, without the teardown of the kernel's statics while a
/// build thread, such as a stopped one, still runs in the kernel.
///
/// An export that stopped with its dialog first removes its unfinished files.
#[cfg(not(target_arch = "wasm32"))]
pub fn exit() {
    crate::export::finish_files();
    if native::LIVE.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        native::end_process(0);
    }
}

/// Ends the process with exit code 1 when its window can't go on, like [`exit`] without the
/// teardown of the kernel's statics.
#[cfg(not(target_arch = "wasm32"))]
pub fn fail() -> ! {
    crate::export::finish_files();
    native::end_process(1)
}

/// Ends the process with [`fail`] when the X server goes away. libX11 would call the C `exit`, which
/// destroys the kernel's statics while builds still run in it.
#[cfg(target_os = "linux")]
pub fn fail_without_display() {
    use x11_dl::xlib::{Display, Xlib};

    unsafe extern "C" fn lost(_: *mut Display) -> std::ffi::c_int {
        log::error!("the connection to the X server is lost");
        fail()
    }

    static XLIB: std::sync::OnceLock<Option<Xlib>> = std::sync::OnceLock::new();
    // Kept loaded, since libX11 would forget the handler. Without the library there is no X server to lose.
    if let Some(xlib) = XLIB.get_or_init(|| Xlib::open().ok()) {
        // SAFETY: the handler has the type libX11 asks for and never returns, as it expects.
        unsafe { (xlib.XSetIOErrorHandler)(Some(lost)) };
    }
}

/// Waits until no thread that [`exit`] counts runs, for a process that ends without [`exit`],
/// like a test.
///
/// # Panics
/// Panics when one still runs after 5 minutes, which waits for something that never comes.
#[cfg(not(target_arch = "wasm32"))]
pub fn finish() {
    let start = std::time::Instant::now();
    while native::LIVE.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(300),
            "a thread still runs after 5 minutes"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::Threads;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::wake;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The threads running kernel work.
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug)]
    pub struct Threads;

    struct Live;

    impl Drop for Live {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub fn spawn(work: Box<dyn FnOnce() + Send>) {
        spawn_counted(Box::new(move || {
            user_initiated();
            work();
        }));
    }

    /// Ends the process with exit code `code` after writing out what it printed, without running anything more of it.
    pub fn end_process(code: u8) -> ! {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        // SAFETY: the app wrote everything it keeps before its event loop returned, or can't any more.
        #[cfg(unix)]
        unsafe {
            libc::_exit(code.into())
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
            // `_exit` would still run the detach code of DLLs, which waits forever for a lock that a thread it ended held.
            // SAFETY: as above.
            unsafe {
                TerminateProcess(GetCurrentProcess(), code.into());
            }
            std::process::abort()
        }
    }

    pub fn spawn_counted(work: Box<dyn FnOnce() + Send>) {
        LIVE.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let _live = Live;
            work();
        });
    }

    /// Lets the threads of [`spawn`] go before the calling thread. On macOS a new thread is behind them already.
    #[cfg_attr(target_os = "macos", allow(clippy::missing_const_for_fn))]
    fn behind() {
        #[cfg(target_os = "linux")]
        // SAFETY: Linux changes only the calling thread, and may refuse.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        }
        #[cfg(windows)]
        // SAFETY: the call only changes the priority of the calling thread.
        unsafe {
            use windows_sys::Win32::System::Threading as threads;
            let priority = threads::THREAD_PRIORITY_BELOW_NORMAL;
            threads::SetThreadPriority(threads::GetCurrentThread(), priority);
        }
    }

    /// Gives the calling thread the priority of work the user waits for, which new threads lack on macOS.
    #[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
    fn user_initiated() {
        #[cfg(target_os = "macos")]
        // SAFETY: the call only changes the class of the calling thread.
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
        }
    }

    impl model_cache::Background for Threads {
        fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
            spawn(build);
        }

        fn spawn_behind(&self, walk: Box<dyn FnOnce() + Send>) {
            spawn_counted(Box::new(move || {
                behind();
                walk();
            }));
        }

        fn landed(&self) {
            wake();
        }

        fn discard(&self, dropped: Box<dyn Send>) {
            spawn_counted(Box::new(move || drop(dropped)));
        }

        fn started(&self) {
            user_initiated();
        }

        fn first_away(&self) -> bool {
            true
        }
    }

    impl computegraph::Spawn for Threads {
        fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
            spawn(Box::new(move || {
                work();
                wake();
            }));
        }
    }
}
