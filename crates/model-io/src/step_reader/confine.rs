//! What the process that reads a STEP file may still do, and how it ends.

/// Ends the process at once, without the teardown of the kernel, which may still run.
#[cfg(unix)]
pub fn end() -> ! {
    // SAFETY: what it had to say is written.
    unsafe { libc::_exit(0) }
}

/// Ends the process at once, without the teardown of the kernel, which may still run.
#[cfg(windows)]
pub fn end() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: what it had to say is written.
    unsafe {
        TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::abort()
}

/// Closes what the app had open beside the pipes and let its children have, as a library may do
/// with a connection.
#[cfg(unix)]
pub fn close_inherited() {
    const MOST: libc::rlim_t = 1 << 16;
    let mut limit = libc::rlimit {
        rlim_cur: MOST,
        rlim_max: MOST,
    };
    // SAFETY: nothing here has opened a file yet, so nobody uses what closes.
    unsafe {
        libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit);
        for file in 3..limit.rlim_cur.min(MOST) {
            libc::close(libc::c_int::try_from(file).unwrap_or(-1));
        }
    }
}

/// Rust gives a child on Windows only its pipes.
#[cfg(windows)]
pub const fn close_inherited() {}

/// Has a crash end the process without a report of the system or a dialog that the app closed.
#[cfg(unix)]
pub fn end_quietly() {
    extern "C" fn crashed(signal: libc::c_int) {
        // SAFETY: a signal handler may call it.
        unsafe { libc::_exit(128 + signal) }
    }
    let crashed: extern "C" fn(libc::c_int) = crashed;
    for signal in [
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGILL,
        libc::SIGFPE,
        libc::SIGABRT,
        libc::SIGTRAP,
        libc::SIGSYS,
    ] {
        // SAFETY: the handler only ends the process, on the stack Rust gives each thread for a
        // stack overflow.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = crashed as libc::sighandler_t;
            action.sa_flags = libc::SA_ONSTACK;
            libc::sigaction(signal, &raw const action, std::ptr::null_mut());
        }
    }
}

/// Has a crash end the process without a report of the system or a dialog that the app closed.
#[cfg(windows)]
pub fn end_quietly() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, SetErrorMode, EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS,
        SEM_NOGPFAULTERRORBOX,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

    /// `EXCEPTION_CONTINUE_SEARCH`
    const GO_ON: i32 = 0;

    /// Runs before every handler of the program. The kernel's C++ is built so that `catch (...)`
    /// takes an access violation as well, which would then pass for a file it can't read.
    unsafe extern "system" fn crashed(exception: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system hands over the exception it raised.
        let code = unsafe { (*(*exception).ExceptionRecord).ExceptionCode };
        // The errors of the system itself start so, C++ exceptions and panics don't.
        if code.cast_unsigned() >> 29 == 0b110 {
            // SAFETY: it only ends the process.
            unsafe {
                TerminateProcess(GetCurrentProcess(), code.cast_unsigned());
            }
        }
        GO_ON
    }

    // SAFETY: the first sets a flag of the process, the second a handler that stays.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        AddVectoredExceptionHandler(1, Some(crashed));
    }
}

/// Takes from the process what reading a file from memory never needs: opening files and
/// connections, and starting threads and processes. What the system refuses is left as it was.
#[cfg(unix)]
pub fn confine() {
    // Where memory runs out, the system ends this process and not the app.
    #[cfg(target_os = "linux")]
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    confine_files();
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    for limit in [libc::RLIMIT_NOFILE, libc::RLIMIT_NPROC, libc::RLIMIT_CORE] {
        // SAFETY: it only reads `none`.
        unsafe {
            libc::setrlimit(limit, &raw const none);
        }
    }
}

/// Windows has no such limits for a process on itself.
#[cfg(windows)]
pub const fn confine() {}

/// Refuses every use of a path, also those that open no file.
#[cfg(target_os = "macos")]
fn confine_files() {
    unsafe extern "C" {
        // From `sandbox.h`.
        fn sandbox_init(
            profile: *const libc::c_char,
            flags: u64,
            error: *mut *mut libc::c_char,
        ) -> libc::c_int;
    }
    // The profiles the system has a name for end the process instead of refusing.
    const PROFILE: &std::ffi::CStr = c"(version 1)(deny default)(allow signal (target self))";
    let mut error = std::ptr::null_mut();
    // SAFETY: the profile is a C string, and the message is left to the end of the process.
    unsafe {
        sandbox_init(PROFILE.as_ptr(), 0, &raw mut error);
    }
}

/// Refuses every use of a path, also those that open no file, on a kernel with Landlock.
#[cfg(target_os = "linux")]
fn confine_files() {
    /// Every right of the first version of `linux/landlock.h`.
    const ALL_RIGHTS: u64 = (1 << 13) - 1;
    // SAFETY: the ruleset without rules is read from `ALL_RIGHTS`, eight bytes long.
    unsafe {
        let rights = ALL_RIGHTS;
        let ruleset = libc::syscall(libc::SYS_landlock_create_ruleset, &raw const rights, 8, 0);
        if ruleset >= 0 {
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0);
        }
    }
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
const fn confine_files() {}
