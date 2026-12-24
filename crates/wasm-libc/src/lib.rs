//! Remaining libc and libc++ implementation of `wasm32-unknown-unknown-libcxx`
//!
//! This library provides implementations of functions required for `libc` and `libc++`
//! to work.
//!
//! Calling `wasm_libc::init()` before using calling a C++ library is required (in most cases).
#![allow(clippy::nursery)]
#![allow(clippy::pedantic)]
#![allow(unused_imports)]
#![allow(dead_code)]
#![allow(clippy::module_inception)]
#![allow(clippy::needless_lifetimes)]
#![allow(unused_variables)]

static INIT: std::sync::Once = std::sync::Once::new();

/// Call C++ constructors
///
/// This function must be called on `wasm32-unknown-unknown` before using any C++ code containing global objects.
///
/// On any platform other than `wasm32-unknown-unknown` this function does nothing.
/// It is safe to call multiple times.
pub fn init() {
    // Compare-and-swap operation ensures thread-safety and single initialization
    #[cfg(target_arch = "wasm32")]
    INIT.call_once(|| unsafe {
        extern "C" {
            fn __wasm_call_ctors();
        }
        __wasm_call_ctors();
    });
}

static ENDS_WITHOUT_MEMORY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Makes a C or C++ allocation that finds no memory end this instance, like a Rust one does.
///
/// Until this is called such an allocation returns null, which `operator new` throws as `std::bad_alloc`.
/// OpenCASCADE uses some of its allocations without checking them, and address 0 is ordinary memory in WebAssembly, so it goes on with overwritten data and may never return.
///
/// On any platform other than `wasm32-unknown-unknown` this function does nothing.
pub fn end_without_memory() {
    ENDS_WITHOUT_MEMORY.store(true, std::sync::atomic::Ordering::Relaxed);
}

// TODO(wasm32): implement unimplemented functions
// TODO(wasm32): test if some functions can be removed/implemented in C/C++
// TODO(wasm32): move this crate out of this repo into a separate library
// TODO(wasm32): verify that these functions are safe
#[cfg(target_arch = "wasm32")]
mod api {
    use log::{debug, error, info, trace, warn};
    use std::ffi::CStr;
    use std::process;

    const ALIGN: usize = 8;

    /// The answer to a request for `size` bytes that found no memory.
    fn no_memory(size: usize) -> *mut u8 {
        error!("no memory for {size} bytes");
        if super::ENDS_WITHOUT_MEMORY.load(std::sync::atomic::Ordering::Relaxed) {
            process::abort();
        }
        std::ptr::null_mut()
    }

    #[no_mangle]
    pub unsafe extern "C" fn malloc(size: usize) -> *mut u8 {
        // Check for overflow when adding ALIGN
        let total_size = match size.checked_add(ALIGN) {
            Some(size) => size,
            None => {
                error!("malloc: size overflow when adding ALIGN, size={}", size);
                return std::ptr::null_mut();
            }
        };

        let layout = match std::alloc::Layout::from_size_align(total_size, ALIGN) {
            Ok(layout) => layout,
            Err(e) => {
                error!(
                    "malloc: failed to create layout, size={}, error={:?}",
                    total_size, e
                );
                return std::ptr::null_mut();
            }
        };

        let ptr = std::alloc::alloc(layout);
        if ptr.is_null() {
            return no_memory(total_size);
        }

        *(ptr as *mut usize) = size;
        // Safe offset calculation
        if (ptr as usize).checked_add(ALIGN).is_none() {
            error!("malloc: offset calculation overflow");
            std::alloc::dealloc(ptr, layout);
            return std::ptr::null_mut();
        }
        let result = ptr.add(ALIGN);
        trace!("malloc: allocated {} bytes at {:p}", size, result);
        result
    }

    #[no_mangle]
    pub unsafe extern "C" fn calloc(nmemb: i32, size: i32) -> i32 {
        if nmemb < 0 || size < 0 {
            return 0;
        }

        // Check for overflow in multiplication
        let total_size = match (nmemb as usize).checked_mul(size as usize) {
            Some(size) => size,
            None => return 0,
        };

        // Allocate memory using malloc
        let ptr = malloc(total_size);
        if ptr.is_null() {
            return 0;
        }

        // Zero out the allocated memory
        std::ptr::write_bytes(ptr, 0, total_size);

        // Return the pointer as i32
        ptr as i32
    }

    #[no_mangle]
    pub unsafe extern "C" fn free(ptr: *mut u8) {
        if ptr.is_null() {
            return;
        }

        // Calculate base pointer
        let base_ptr = ptr.sub(ALIGN);
        let size = *(base_ptr as *mut usize);

        // Check for overflow when adding ALIGN to size
        let total_size = match size.checked_add(ALIGN) {
            Some(s) => s,
            None => return,
        };

        let layout = match std::alloc::Layout::from_size_align(total_size, ALIGN) {
            Ok(layout) => layout,
            Err(_) => return,
        };

        std::alloc::dealloc(base_ptr, layout);
    }

    #[no_mangle]
    pub unsafe extern "C" fn realloc(ptr: *mut u8, new_size: usize) -> *mut u8 {
        if ptr.is_null() {
            return malloc(new_size);
        }

        let base_ptr = ptr.sub(ALIGN);
        let old_size = *(base_ptr as *mut usize);

        // Check for overflow when adding ALIGN
        let old_total_size = match old_size.checked_add(ALIGN) {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };

        let new_total_size = match new_size.checked_add(ALIGN) {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        };

        let layout = match std::alloc::Layout::from_size_align(old_total_size, ALIGN) {
            Ok(layout) => layout,
            Err(_) => return std::ptr::null_mut(),
        };

        let new_ptr = std::alloc::realloc(base_ptr, layout, new_total_size);
        if new_ptr.is_null() {
            return no_memory(new_total_size);
        }

        *(new_ptr as *mut usize) = new_size;

        // Safe offset calculation
        if (new_ptr as usize).checked_add(ALIGN).is_none() {
            let layout = std::alloc::Layout::from_size_align_unchecked(new_total_size, ALIGN);
            std::alloc::dealloc(new_ptr, layout);
            return std::ptr::null_mut();
        }
        new_ptr.add(ALIGN)
    }

    #[no_mangle]
    pub unsafe extern "C" fn __cxa_atexit(a: i32, b: i32, c: i32) -> i32 {
        10
    }

    // The single wasm thread never exits, so its thread local destructors never need to run.
    #[no_mangle]
    pub unsafe extern "C" fn __cxa_thread_atexit(_dtor: i32, _obj: i32, _dso: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn tolower(c: i32) -> i32 {
        if c >= 'A' as i32 && c <= 'Z' as i32 {
            c + 32
        } else {
            c
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn longjmp(_buf: i32, _value: i32) {
        error!("longjmp not implemented");
        panic!("longjmp not implemented");
    }

    #[no_mangle]
    pub unsafe extern "C" fn pthread_mutexattr_init(attr: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn pthread_mutexattr_settype(attr: i32, type_: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn pthread_mutexattr_destroy(attr: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn __flt_rounds() -> i32 {
        1 // FE_TONEAREST
    }

    #[no_mangle]
    pub unsafe extern "C" fn isspace(c: i32) -> i32 {
        if (c as u8).is_ascii_whitespace() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn lround(x: f64) -> i32 {
        x.round() as i32
    }

    #[no_mangle]
    pub unsafe extern "C" fn gettimeofday(tv: i32, _tz: i32) -> i32 {
        if tv != 0 {
            let micros = (js_sys::Date::now() * 1000.0) as i64;
            *(tv as *mut i64) = micros.div_euclid(1_000_000);
            *((tv + 8) as *mut i32) = micros.rem_euclid(1_000_000) as i32;
        }
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn times(buf: i32) -> i64 {
        // Ticks of `CLK_TCK` (100 per second) on the clock `gettimeofday` reads, all counted as user time.
        let ticks = (js_sys::Date::now() / 10.0) as i64;
        if buf != 0 {
            std::ptr::write_bytes(buf as *mut i64, 0, 4);
            *(buf as *mut i64) = ticks;
        }
        ticks
    }

    #[no_mangle]
    pub unsafe extern "C" fn wmemmove(dest: i32, src: i32, n: i32) -> i32 {
        // Basic implementation - would need proper wide char handling
        std::ptr::copy(src as *const u8, dest as *mut u8, (n * 4) as usize);
        dest
    }

    #[no_mangle]
    pub unsafe extern "C" fn wcslen(s: i32) -> i32 {
        let mut len = 0;
        let mut ptr = s as *const i32;
        while *ptr != 0 {
            len += 1;
            ptr = ptr.add(1);
        }
        len
    }

    // For the remaining complex functions, we'll log errors and panic
    macro_rules! unimplemented_function {
            ($name:ident, $($arg:ident: $type:ty),*) => {
                #[no_mangle]
                pub unsafe extern "C" fn $name($($arg: $type),*) -> i32 {
                    error!(concat!(stringify!($name), " not implemented"));
                    panic!(concat!(stringify!($name), " not implemented"));
                }
            }
        }

    unimplemented_function!(vsscanf, s: i32, format: i32, ap: i32);
    unimplemented_function!(sscanf, s: i32, format: i32, args: i32);
    unimplemented_function!(vasprintf, strp: i32, fmt: i32, ap: i32);

    #[no_mangle]
    pub unsafe extern "C" fn wmemcpy(dest: i32, src: i32, n: i32) -> i32 {
        std::ptr::copy_nonoverlapping(src as *const u8, dest as *mut u8, (n * 4) as usize);
        dest
    }

    #[no_mangle]
    pub unsafe extern "C" fn wmemchr(s: i32, c: i32, n: i32) -> i32 {
        let ptr = s as *const i32;
        for i in 0..n {
            if *ptr.add(i as usize) == c {
                return s + i * 4;
            }
        }
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn strerror_r(_errnum: i32, _buf: i32, _buflen: i32) -> i32 {
        error!("strerror_r not implemented");
        0
    }

    unimplemented_function!(fgetwc, stream: i32);
    unimplemented_function!(fputwc, wc: i32, stream: i32);
    unimplemented_function!(ungetwc, wc: i32, stream: i32);

    #[no_mangle]
    pub unsafe extern "C" fn setbuf(_stream: i32, _buf: i32) {
        error!("setbuf not implemented");
    }

    #[no_mangle]
    pub unsafe extern "C" fn wmemset(dest: i32, c: i32, n: i32) -> i32 {
        let ptr = dest as *mut i32;
        for i in 0..n {
            *ptr.add(i as usize) = c;
        }
        dest
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtold(_nptr: i32, _endptr: i32, _unused: i32) {
        error!("strtold not implemented");
        panic!("strtold not implemented");
    }

    #[no_mangle]
    pub unsafe extern "C" fn isascii(c: i32) -> i32 {
        if (0..=127).contains(&c) {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn ungetc(_c: i32, _stream: i32) -> i32 {
        error!("ungetc not implemented");
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn getc(_stream: i32) -> i32 {
        error!("getc not implemented");
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn isxdigit_l(c: i32, _locale: i32) -> i32 {
        if (c as u8).is_ascii_hexdigit() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn isdigit_l(c: i32, _locale: i32) -> i32 {
        if (c as u8).is_ascii_digit() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn strftime_l(
        _s: i32,
        _maxsize: i32,
        _format: i32,
        _timeptr: i32,
        _locale: i32,
    ) -> i32 {
        error!("strftime_l not implemented");
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn iswlower_l(c: i32, _locale: i32) -> i32 {
        if (c as u8).is_ascii_lowercase() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn islower_l(c: i32, _locale: i32) -> i32 {
        if (c as u8).is_ascii_lowercase() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn isupper_l(c: i32, _locale: i32) -> i32 {
        if (c as u8).is_ascii_uppercase() {
            1
        } else {
            0
        }
    }

    // Complex multibyte/wide character conversion functions
    macro_rules! unimplemented_mb_function {
            ($name:ident, $($arg:ident: $type:ty),*) => {
                #[no_mangle]
                pub unsafe extern "C" fn $name($($arg: $type),*) -> i32 {
                    error!(concat!(stringify!($name), " not implemented"));
                    -1
                }
            }
        }

    unimplemented_mb_function!(wcsnrtombs, dest: i32, src: i32, nwc: i32, len: i32, ps: i32);
    unimplemented_mb_function!(wcrtomb, s: i32, wc: i32, ps: i32);
    unimplemented_mb_function!(mbsnrtowcs, dest: i32, src: i32, nms: i32, len: i32, ps: i32);
    unimplemented_mb_function!(mbrtowc, pwc: i32, s: i32, n: i32, ps: i32);
    unimplemented_mb_function!(mbrlen, s: i32, n: i32, ps: i32);
    unimplemented_mb_function!(mbsrtowcs, dest: i32, src: i32, len: i32, ps: i32);

    #[no_mangle]
    pub unsafe extern "C" fn __mb_cur_max() -> i32 {
        1 // Assuming single-byte encoding
    }
    static mut ERRNO: i32 = 0;

    // Bundled libc omits the `__sF` array that `stdin`/`stdout`/`stderr` resolve to.
    // The stdio stubs ignore the stream pointer, so room for three `FILE` entries suffices.
    #[no_mangle]
    pub static mut __sF: [u64; 48] = [0; 48];

    #[no_mangle]
    pub unsafe extern "C" fn abort() {
        error!("abort called");
        process::abort();
    }

    #[no_mangle]
    pub unsafe extern "C" fn posix_memalign(memptr: i32, alignment: i32, size: i32) -> i32 {
        // Check if alignment is a power of 2 and >= sizeof(void*)
        if alignment <= 0 || (alignment & (alignment - 1)) != 0 || alignment < 8 {
            return 22; // EINVAL
        }

        // Check for negative size
        if size < 0 {
            return 22; // EINVAL
        }

        // Just use malloc since it already provides aligned memory
        let ptr = malloc(size as usize);
        if ptr.is_null() {
            return 12; // ENOMEM
        }

        // Store the pointer at memptr
        *(memptr as *mut *mut u8) = ptr;

        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn pthread_mutex_unlock(_mutex: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn fopen(_filename: i32, _mode: i32) -> i32 {
        error!("fopen not implemented");
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn fclose(_stream: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn setjmp(_env: i32) -> i32 {
        0 // Initial call return
    }

    #[no_mangle]
    pub unsafe extern "C" fn __errno() -> i32 {
        &raw mut ERRNO as i32
    }

    #[no_mangle]
    pub unsafe extern "C" fn nextafter(x: f64, y: f64) -> f64 {
        libm::nextafter(x, y)
    }

    #[no_mangle]
    pub unsafe extern "C" fn scalbn(x: f64, n: i32) -> f64 {
        libm::scalbn(x, n)
    }

    #[no_mangle]
    pub unsafe extern "C" fn frexp(x: f64, exp: i32) -> f64 {
        let (mantissa, exponent) = libm::frexp(x);
        *(exp as *mut i32) = exponent;
        mantissa
    }

    #[no_mangle]
    pub unsafe extern "C" fn remainder(x: f64, y: f64) -> f64 {
        libm::remainder(x, y)
    }

    #[no_mangle]
    pub unsafe extern "C" fn modf(x: f64, iptr: i32) -> f64 {
        let int_part = x.trunc();
        *(iptr as *mut f64) = int_part;
        x - int_part
    }

    #[no_mangle]
    pub unsafe extern "C" fn fflush(_stream: i32) -> i32 {
        0 // Success
    }

    #[no_mangle]
    pub unsafe extern "C" fn __assert2(_file: i32, _line: i32, _func: i32, _expr: i32) {
        error!("assertion failed");
        panic!("assertion failed");
    }

    #[no_mangle]
    pub unsafe extern "C" fn getenv(_name: i32) -> i32 {
        0 // NULL
    }

    // File operations
    macro_rules! unimplemented_file_op {
            ($name:ident, $($arg:ident: $type:ty),*) => {
                #[no_mangle]
                pub unsafe extern "C" fn $name($($arg: $type),*) -> i32 {
                    error!(concat!(stringify!($name), " not implemented"));
                    -1
                }
            }
        }

    unimplemented_file_op!(fstat, fd: i32, buf: i32);
    unimplemented_file_op!(chmod, path: i32, mode: i32);
    unimplemented_file_op!(fcntl, fd: i32, cmd: i32, arg: i32);
    unimplemented_file_op!(close, fd: i32);
    unimplemented_file_op!(access, path: i32, mode: i32);
    unimplemented_file_op!(fseek, stream: i32, offset: i32, whence: i32);

    #[no_mangle]
    pub unsafe extern "C" fn fseeko(_stream: i32, _offset: i64, _whence: i32) -> i32 {
        error!("fseeko not implemented");
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn ftello(_stream: i32) -> i64 {
        error!("ftello not implemented");
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn fwrite(_ptr: i32, _size: i32, _nmemb: i32, _stream: i32) -> i32 {
        error!("fwrite not implemented");
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn fread(_ptr: i32, _size: i32, _nmemb: i32, _stream: i32) -> i32 {
        error!("fread not implemented");
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn sysconf(_name: i32) -> i32 {
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn isalpha(c: i32) -> i32 {
        if (c as u8).is_ascii_alphabetic() {
            1
        } else {
            0
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn isdigit(c: i32) -> i32 {
        i32::from((c as u8).is_ascii_digit())
    }

    #[no_mangle]
    pub unsafe extern "C" fn isxdigit(c: i32) -> i32 {
        i32::from((c as u8).is_ascii_hexdigit())
    }

    #[no_mangle]
    pub unsafe extern "C" fn aligned_alloc(_alignment: usize, size: usize) -> *mut u8 {
        malloc(size)
    }

    #[no_mangle]
    pub unsafe extern "C" fn toupper(c: i32) -> i32 {
        if c >= 'a' as i32 && c <= 'z' as i32 {
            c - 32
        } else {
            c
        }
    }

    // pthread functions
    macro_rules! pthread_stub {
            ($name:ident, $($arg:ident: $type:ty),*) => {
                #[no_mangle]
                pub unsafe extern "C" fn $name($($arg: $type),*) -> i32 {
                    0 // Success
                }
            }
        }

    pthread_stub!(pthread_detach, thread: i32);
    pthread_stub!(pthread_create, thread: i32, attr: i32, start_routine: i32, arg: i32);
    pthread_stub!(pthread_join, thread: i32, retval: i32);
    pthread_stub!(pthread_mutex_init, mutex: i32, attr: i32);
    pthread_stub!(pthread_cond_init, cond: i32, attr: i32);
    pthread_stub!(pthread_mutex_destroy, mutex: i32);
    pthread_stub!(pthread_cond_destroy, cond: i32);
    pthread_stub!(pthread_mutex_lock, mutex: i32);
    pthread_stub!(pthread_cond_broadcast, cond: i32);
    pthread_stub!(pthread_cond_wait, cond: i32, mutex: i32);

    #[no_mangle]
    pub unsafe extern "C" fn pthread_self() -> i32 {
        1 // Dummy thread ID
    }

    #[no_mangle]
    pub unsafe extern "C" fn exit(code: i32) {
        process::exit(code);
    }

    #[no_mangle]
    pub unsafe extern "C" fn clock_gettime(_clk_id: i32, _tp: i32) -> i32 {
        error!("clock_gettime not implemented");
        -1
    }

    // Locale functions
    #[no_mangle]
    pub unsafe extern "C" fn newlocale(_mask: i32, _locale: i32, _base: i32) -> i32 {
        1 // Dummy locale
    }

    #[no_mangle]
    pub unsafe extern "C" fn freelocale(_locale: i32) {
        // No-op
    }

    #[no_mangle]
    pub unsafe extern "C" fn uselocale(_locale: i32) -> i32 {
        1 // Dummy previous locale
    }

    #[no_mangle]
    pub unsafe extern "C" fn puts(s: i32) -> i32 {
        // In a real implementation, this would print the null-terminated string at address s
        // For now, just log that it was called and return success
        log::debug!("puts called with pointer: 0x{:x}", s);
        1 // Return positive number on success as per C standard
    }

    #[no_mangle]
    pub unsafe extern "C" fn wasm_js_console_log_trace(the_str: *const i8) {
        let c_str = CStr::from_ptr(the_str);
        if let Ok(rust_str) = c_str.to_str() {
            trace!("{}", rust_str);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn wasm_js_console_log_info(the_str: *const i8) {
        let c_str = CStr::from_ptr(the_str);
        if let Ok(rust_str) = c_str.to_str() {
            info!("{}", rust_str);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn wasm_js_console_log_warn(the_str: *const i8) {
        let c_str = CStr::from_ptr(the_str);
        if let Ok(rust_str) = c_str.to_str() {
            warn!("{}", rust_str);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn wasm_js_console_log_debug(the_str: *const i8) {
        let c_str = CStr::from_ptr(the_str);
        if let Ok(rust_str) = c_str.to_str() {
            debug!("{}", rust_str);
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn wasm_js_console_log_error(the_str: *const i8) {
        let c_str = CStr::from_ptr(the_str);
        if let Ok(rust_str) = c_str.to_str() {
            error!("{}", rust_str);
        }
    }

    // stdlib.h

    const ERANGE: i32 = 34;

    /// Integer text as `strtoull` reads it: sign, magnitude, end of the digits and overflow.
    unsafe fn parse_integer(nptr: i32, base: i32) -> (bool, u64, i32, bool) {
        let at = |offset: i32| *((nptr + offset) as *const u8);
        let mut i = 0;
        while matches!(at(i), b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
            i += 1;
        }
        let negative = at(i) == b'-';
        if matches!(at(i), b'+' | b'-') {
            i += 1;
        }
        let hex_prefix =
            at(i) == b'0' && matches!(at(i + 1), b'x' | b'X') && at(i + 2).is_ascii_hexdigit();
        let base = match base {
            0 if hex_prefix => 16,
            0 if at(i) == b'0' => 8,
            0 => 10,
            2..=36 => base as u32,
            _ => return (false, 0, nptr, false),
        };
        if base == 16 && hex_prefix {
            i += 2;
        }
        let (mut value, mut overflow, start) = (0u64, false, i);
        while let Some(digit) = (at(i) as char).to_digit(36).filter(|d| *d < base) {
            match value
                .checked_mul(u64::from(base))
                .and_then(|v| v.checked_add(u64::from(digit)))
            {
                Some(next) => value = next,
                None => overflow = true,
            }
            i += 1;
        }
        if i == start {
            return (false, 0, nptr, false);
        }
        (negative, value, nptr + i, overflow)
    }

    unsafe fn store_end(endptr: i32, end: i32) {
        if endptr != 0 {
            *(endptr as *mut i32) = end;
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtoll(nptr: i32, endptr: i32, base: i32) -> i64 {
        let (negative, magnitude, end, overflow) = parse_integer(nptr, base);
        store_end(endptr, end);
        let limit = if negative {
            i64::MIN.unsigned_abs()
        } else {
            i64::MAX as u64
        };
        if overflow || magnitude > limit {
            ERRNO = ERANGE;
            return if negative { i64::MIN } else { i64::MAX };
        }
        if negative {
            0i64.wrapping_sub_unsigned(magnitude)
        } else {
            magnitude as i64
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtoull(nptr: i32, endptr: i32, base: i32) -> u64 {
        let (negative, magnitude, end, overflow) = parse_integer(nptr, base);
        store_end(endptr, end);
        if overflow {
            ERRNO = ERANGE;
            return u64::MAX;
        }
        if negative {
            magnitude.wrapping_neg()
        } else {
            magnitude
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtol(nptr: i32, endptr: i32, base: i32) -> i32 {
        let value = strtoll(nptr, endptr, base);
        i32::try_from(value).unwrap_or_else(|_| {
            ERRNO = ERANGE;
            if value < 0 {
                i32::MIN
            } else {
                i32::MAX
            }
        })
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtoul(nptr: i32, endptr: i32, base: i32) -> u32 {
        let (negative, magnitude, end, overflow) = parse_integer(nptr, base);
        store_end(endptr, end);
        match u32::try_from(magnitude) {
            Ok(value) if !overflow && negative => value.wrapping_neg(),
            Ok(value) if !overflow => value,
            _ => {
                ERRNO = ERANGE;
                u32::MAX
            }
        }
    }

    #[no_mangle]
    pub unsafe extern "C" fn atoi(nptr: i32) -> i32 {
        strtoll(nptr, 0, 10) as i32
    }

    #[no_mangle]
    pub unsafe extern "C" fn mblen(s: i32, _n: usize) -> i32 {
        i32::from(s != 0 && *(s as *const u8) != 0)
    }

    #[no_mangle]
    pub unsafe extern "C" fn mbtowc(pwc: i32, s: i32, n: usize) -> i32 {
        if s == 0 {
            return 0;
        }
        if n == 0 {
            return -1;
        }
        let byte = *(s as *const u8);
        if pwc != 0 {
            *(pwc as *mut i32) = i32::from(byte);
        }
        i32::from(byte != 0)
    }

    #[no_mangle]
    pub unsafe extern "C" fn mbstowcs(dest: i32, src: i32, n: usize) -> usize {
        let mut count = 0;
        while dest == 0 || count < n {
            let byte = *((src as usize + count) as *const u8);
            if dest != 0 {
                *((dest as usize + count * 4) as *mut i32) = i32::from(byte);
            }
            if byte == 0 {
                break;
            }
            count += 1;
        }
        count
    }

    #[no_mangle]
    pub unsafe extern "C" fn wcstombs(dest: i32, src: i32, n: usize) -> usize {
        let mut count = 0;
        while dest == 0 || count < n {
            let Ok(byte) = u8::try_from(*((src as usize + count * 4) as *const i32)) else {
                return usize::MAX;
            };
            if dest != 0 {
                *((dest as usize + count) as *mut u8) = byte;
            }
            if byte == 0 {
                break;
            }
            count += 1;
        }
        count
    }

    // ctype.h

    #[no_mangle]
    pub unsafe extern "C" fn isgraph(c: i32) -> i32 {
        i32::from((0x21..=0x7e).contains(&c))
    }

    // stdio.h

    const EOF: i32 = -1;

    #[no_mangle]
    pub unsafe extern "C" fn ftell(stream: i32) -> i32 {
        i32::try_from(ftello(stream)).unwrap_or(-1)
    }

    #[no_mangle]
    pub unsafe extern "C" fn feof(_stream: i32) -> i32 {
        1
    }

    #[no_mangle]
    pub unsafe extern "C" fn fgets(_s: i32, _n: i32, _stream: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn fdopen(_fd: i32, _mode: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn vprintf(format: i32, args: i32) -> i32 {
        vfprintf(0, format, args)
    }

    #[no_mangle]
    pub unsafe extern "C" fn putchar(_c: i32) -> i32 {
        EOF
    }

    // fcntl.h, sys/stat.h, dirent.h

    #[no_mangle]
    pub unsafe extern "C" fn open(_path: i32, _flags: i32, _mode: i32) -> i32 {
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn stat(_path: i32, _buf: i32) -> i32 {
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn opendir(_name: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn readdir(_dir: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn closedir(_dir: i32) -> i32 {
        -1
    }

    // time.h

    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i32,
        zone: *const u8,
    }

    #[no_mangle]
    #[allow(non_upper_case_globals)]
    pub static mut timezone: i32 = 0;

    static mut LOCALTIME: Tm = Tm {
        sec: 0,
        min: 0,
        hour: 0,
        mday: 1,
        mon: 0,
        year: 70,
        wday: 4,
        yday: 0,
        isdst: 0,
        gmtoff: 0,
        zone: c"UTC".as_ptr().cast(),
    };

    /// Converts in UTC, the only time zone this libc knows.
    #[no_mangle]
    pub unsafe extern "C" fn localtime(timep: i32) -> i32 {
        let time = *(timep as *const i64);
        let (days, seconds) = (time.div_euclid(86_400), time.rem_euclid(86_400));
        // Civil date from days since 1970-01-01, after Howard Hinnant's `civil_from_days`.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let mday = doy - (153 * mp + 2) / 5 + 1;
        let mon = if mp < 10 { mp + 2 } else { mp - 10 };
        let year = yoe + era * 400 + i64::from(mon < 2);
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let yday = if mon >= 2 {
            doy + 59 + i64::from(leap)
        } else {
            doy - 306
        };
        LOCALTIME.sec = (seconds % 60) as i32;
        LOCALTIME.min = (seconds / 60 % 60) as i32;
        LOCALTIME.hour = (seconds / 3600) as i32;
        LOCALTIME.mday = mday as i32;
        LOCALTIME.mon = mon as i32;
        LOCALTIME.year = (year - 1900) as i32;
        LOCALTIME.wday = (days + 4).rem_euclid(7) as i32;
        LOCALTIME.yday = yday as i32;
        &raw mut LOCALTIME as i32
    }

    // unistd.h, pwd.h, netdb.h

    #[no_mangle]
    pub unsafe extern "C" fn getuid() -> u32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn getpwuid(_uid: u32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn getpwnam(_name: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn gethostname(_name: i32, _len: usize) -> i32 {
        -1
    }

    #[no_mangle]
    pub unsafe extern "C" fn gethostbyname(_name: i32) -> i32 {
        0
    }

    // dlfcn.h

    #[no_mangle]
    pub unsafe extern "C" fn dlopen(_file: i32, _mode: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn dlsym(_handle: i32, _name: i32) -> i32 {
        0
    }

    #[no_mangle]
    pub unsafe extern "C" fn dlerror() -> i32 {
        c"Dynamic loading is not supported.".as_ptr() as i32
    }

    // stdlib.h floating point

    /// Parses the C float syntax at `nptr` with Rust's correctly rounding parser.
    unsafe fn parse_float(nptr: i32, endptr: i32) -> f64 {
        let at = |offset: usize| *((nptr as usize + offset) as *const u8);
        let mut i = 0;
        while matches!(at(i), b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
            i += 1;
        }
        let start = i;
        if matches!(at(i), b'+' | b'-') {
            i += 1;
        }
        let word = |i: usize, word: &[u8]| {
            word.iter()
                .enumerate()
                .all(|(k, c)| at(i + k).eq_ignore_ascii_case(c))
        };
        let special = word(i, b"inf") || word(i, b"nan");
        let end = if word(i, b"infinity") {
            i + 8
        } else if special {
            i + 3
        } else {
            let digits_from = i;
            while at(i).is_ascii_digit() {
                i += 1;
            }
            let mut digits = i - digits_from;
            if at(i) == b'.' {
                i += 1;
                let fraction_from = i;
                while at(i).is_ascii_digit() {
                    i += 1;
                }
                digits += i - fraction_from;
            }
            if digits == 0 {
                store_end(endptr, nptr);
                return 0.0;
            }
            if matches!(at(i), b'e' | b'E') {
                let mut j = i + 1;
                if matches!(at(j), b'+' | b'-') {
                    j += 1;
                }
                if at(j).is_ascii_digit() {
                    while at(j).is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
            i
        };
        let text = std::slice::from_raw_parts((nptr as usize + start) as *const u8, end - start);
        let value = std::str::from_utf8(text)
            .ok()
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or(0.0);
        store_end(endptr, nptr + end as i32);
        if value.is_infinite() && !special {
            ERRNO = ERANGE;
        }
        value
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtod(nptr: i32, endptr: i32) -> f64 {
        parse_float(nptr, endptr)
    }

    #[no_mangle]
    pub unsafe extern "C" fn strtof(nptr: i32, endptr: i32) -> f32 {
        parse_float(nptr, endptr) as f32
    }

    #[no_mangle]
    pub unsafe extern "C" fn atof(nptr: i32) -> f64 {
        parse_float(nptr, 0)
    }

    // stdio.h formatting

    /// The variadic arguments of a call, laid out in memory as wasm32 passes them.
    struct VaList(usize);

    impl VaList {
        unsafe fn next<T: Copy>(&mut self) -> T {
            let align = std::mem::align_of::<T>().max(4);
            self.0 = (self.0 + align - 1) & !(align - 1);
            let value = (self.0 as *const T).read_unaligned();
            self.0 += std::mem::size_of::<T>();
            value
        }

        /// A `long double`, which wasm32 passes as an IEEE binary128.
        unsafe fn next_long_double(&mut self) -> f64 {
            self.0 = (self.0 + 15) & !15;
            let bits = (self.0 as *const u128).read_unaligned();
            self.0 += 16;
            let sign = if bits >> 127 == 1 { -1.0 } else { 1.0 };
            let exponent = ((bits >> 112) & 0x7fff) as i32;
            let mantissa = (bits & ((1 << 112) - 1)) as f64 / (1u128 << 112) as f64;
            match exponent {
                0 => sign * mantissa * 2f64.powi(-16382),
                0x7fff if mantissa == 0.0 => sign * f64::INFINITY,
                0x7fff => f64::NAN,
                _ => sign * (1.0 + mantissa) * 2f64.powi(exponent - 16383),
            }
        }
    }

    #[derive(Default)]
    struct Spec {
        left: bool,
        plus: bool,
        space: bool,
        alternate: bool,
        zero: bool,
        width: usize,
        precision: Option<usize>,
    }

    impl Spec {
        /// Pads `body` behind its `sign` and `prefix` to the field width.
        fn pad(&self, out: &mut Vec<u8>, sign: &str, prefix: &str, body: &[u8], zeros: bool) {
            let len = sign.len() + prefix.len() + body.len();
            let fill = self.width.saturating_sub(len);
            if !self.left && !zeros {
                out.resize(out.len() + fill, b' ');
            }
            out.extend_from_slice(sign.as_bytes());
            out.extend_from_slice(prefix.as_bytes());
            if !self.left && zeros {
                out.resize(out.len() + fill, b'0');
            }
            out.extend_from_slice(body);
            if self.left {
                out.resize(out.len() + fill, b' ');
            }
        }

        fn sign(&self, negative: bool) -> &'static str {
            match (negative, self.plus, self.space) {
                (true, _, _) => "-",
                (false, true, _) => "+",
                (false, false, true) => " ",
                _ => "",
            }
        }

        fn integer(
            &self,
            out: &mut Vec<u8>,
            negative: bool,
            magnitude: u64,
            radix: u32,
            upper: bool,
        ) {
            let mut digits = match radix {
                8 => format!("{magnitude:o}"),
                16 if upper => format!("{magnitude:X}"),
                16 => format!("{magnitude:x}"),
                _ => magnitude.to_string(),
            };
            if self.precision == Some(0) && magnitude == 0 {
                digits.clear();
            }
            if let Some(precision) = self.precision {
                if digits.len() < precision {
                    digits.insert_str(0, &"0".repeat(precision - digits.len()));
                }
            }
            let prefix = match radix {
                8 if self.alternate && !digits.starts_with('0') => "0",
                16 if self.alternate && magnitude != 0 && upper => "0X",
                16 if self.alternate && magnitude != 0 => "0x",
                _ => "",
            };
            let zeros = self.zero && self.precision.is_none();
            self.pad(out, self.sign(negative), prefix, digits.as_bytes(), zeros);
        }

        fn float(&self, out: &mut Vec<u8>, value: f64, conversion: u8) {
            let upper = conversion.is_ascii_uppercase();
            let negative = value.is_sign_negative() && !value.is_nan();
            let magnitude = value.abs();
            let mut body = if !value.is_finite() {
                if value.is_nan() { "nan" } else { "inf" }.to_string()
            } else {
                let precision = self.precision.unwrap_or(6);
                match conversion.to_ascii_lowercase() {
                    b'e' | b'a' => exponential(magnitude, precision, self.alternate),
                    b'g' => general(magnitude, precision, self.alternate),
                    _ => fixed(magnitude, precision, self.alternate),
                }
            };
            if upper {
                body.make_ascii_uppercase();
            }
            let zeros = self.zero && value.is_finite();
            self.pad(out, self.sign(negative), "", body.as_bytes(), zeros);
        }
    }

    fn fixed(magnitude: f64, precision: usize, alternate: bool) -> String {
        let mut text = format!("{magnitude:.precision$}");
        if alternate && precision == 0 {
            text.push('.');
        }
        text
    }

    fn exponential(magnitude: f64, precision: usize, alternate: bool) -> String {
        let text = format!("{magnitude:.precision$e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let point = if alternate && precision == 0 { "." } else { "" };
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{mantissa}{point}e{sign}{:02}", exponent.unsigned_abs())
    }

    /// `%g`: `precision` significant digits in `%e` or `%f` style, by C's rule.
    fn general(magnitude: f64, precision: usize, alternate: bool) -> String {
        let precision = precision.max(1);
        let rounded = format!("{magnitude:.*e}", precision - 1);
        let exponent: i64 = rounded
            .split_once('e')
            .and_then(|(_, e)| e.parse().ok())
            .unwrap_or(0);
        let mut text = if (-4..precision as i64).contains(&exponent) {
            fixed(
                magnitude,
                (precision as i64 - 1 - exponent) as usize,
                alternate,
            )
        } else {
            exponential(magnitude, precision - 1, alternate)
        };
        if !alternate {
            let (number, exponent) = match text.find('e') {
                Some(at) => text.split_at(at),
                None => (text.as_str(), ""),
            };
            let number = if number.contains('.') {
                number.trim_end_matches('0').trim_end_matches('.')
            } else {
                number
            };
            text = format!("{number}{exponent}");
        }
        text
    }

    /// Formats the C format string `format` with `args`, the one formatter of every printf.
    unsafe fn format(format: i32, args: i32) -> Vec<u8> {
        let mut args = VaList(args as usize);
        let mut out = Vec::new();
        let mut p = format as usize;
        let byte = |p: usize| *(p as *const u8);
        while byte(p) != 0 {
            if byte(p) != b'%' {
                out.push(byte(p));
                p += 1;
                continue;
            }
            p += 1;
            let mut spec = Spec::default();
            loop {
                match byte(p) {
                    b'-' => spec.left = true,
                    b'+' => spec.plus = true,
                    b' ' => spec.space = true,
                    b'#' => spec.alternate = true,
                    b'0' => spec.zero = true,
                    _ => break,
                }
                p += 1;
            }
            if byte(p) == b'*' {
                let width: i32 = args.next();
                spec.left |= width < 0;
                spec.width = width.unsigned_abs() as usize;
                p += 1;
            } else {
                while byte(p).is_ascii_digit() {
                    spec.width = spec.width * 10 + usize::from(byte(p) - b'0');
                    p += 1;
                }
            }
            if byte(p) == b'.' {
                p += 1;
                if byte(p) == b'*' {
                    let precision: i32 = args.next();
                    spec.precision = usize::try_from(precision).ok();
                    p += 1;
                } else {
                    let mut precision = 0;
                    while byte(p).is_ascii_digit() {
                        precision = precision * 10 + usize::from(byte(p) - b'0');
                        p += 1;
                    }
                    spec.precision = Some(precision);
                }
            }
            let mut wide = false;
            let mut long_double = false;
            let mut narrow = 0;
            loop {
                match byte(p) {
                    b'l' if byte(p + 1) == b'l' => {
                        wide = true;
                        p += 1;
                    }
                    b'j' | b'q' => wide = true,
                    b'L' => long_double = true,
                    b'h' => narrow += 1,
                    b'l' | b'z' | b't' => {}
                    _ => break,
                }
                p += 1;
            }
            let conversion = byte(p);
            if conversion != 0 {
                p += 1;
            }
            match conversion {
                b'd' | b'i' => {
                    let value: i64 = if wide {
                        args.next()
                    } else {
                        i64::from(args.next::<i32>())
                    };
                    let value = match narrow {
                        1 => i64::from(value as i16),
                        2.. => i64::from(value as i8),
                        _ => value,
                    };
                    spec.integer(&mut out, value < 0, value.unsigned_abs(), 10, false);
                }
                b'u' | b'x' | b'X' | b'o' => {
                    let value: u64 = if wide {
                        args.next()
                    } else {
                        u64::from(args.next::<u32>())
                    };
                    let value = match narrow {
                        1 => u64::from(value as u16),
                        2.. => u64::from(value as u8),
                        _ => value,
                    };
                    let radix = match conversion {
                        b'o' => 8,
                        b'u' => 10,
                        _ => 16,
                    };
                    spec.integer(&mut out, false, value, radix, conversion == b'X');
                }
                b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                    let value = if long_double {
                        args.next_long_double()
                    } else {
                        args.next()
                    };
                    spec.float(&mut out, value, conversion);
                }
                b'c' => {
                    let c: i32 = args.next();
                    spec.pad(&mut out, "", "", &[c as u8], false);
                }
                b's' => {
                    let ptr: i32 = args.next();
                    let text: &[u8] = if ptr == 0 {
                        b"(null)"
                    } else {
                        CStr::from_ptr(ptr as *const std::ffi::c_char).to_bytes()
                    };
                    let text = &text[..spec.precision.map_or(text.len(), |p| p.min(text.len()))];
                    spec.pad(&mut out, "", "", text, false);
                }
                b'p' => {
                    let ptr: u32 = args.next();
                    spec.alternate = true;
                    spec.integer(&mut out, false, u64::from(ptr), 16, false);
                }
                b'n' => {
                    let ptr: i32 = args.next();
                    *(ptr as *mut i32) = out.len() as i32;
                }
                b'%' => out.push(b'%'),
                0 => {}
                other => out.extend_from_slice(&[b'%', other]),
            }
        }
        out
    }

    /// Copies `text` into `s` with its NUL, cut to `n` bytes, and returns the full length.
    unsafe fn emit(s: i32, n: usize, text: &[u8]) -> i32 {
        if n > 0 && s != 0 {
            let len = text.len().min(n - 1);
            std::ptr::copy_nonoverlapping(text.as_ptr(), s as *mut u8, len);
            *((s as usize + len) as *mut u8) = 0;
        }
        i32::try_from(text.len()).unwrap_or(i32::MAX)
    }

    /// Logs printed `text`, since there is no console to write it to.
    fn print(text: &[u8]) -> i32 {
        info!("{}", String::from_utf8_lossy(text).trim_end());
        i32::try_from(text.len()).unwrap_or(i32::MAX)
    }

    #[no_mangle]
    pub unsafe extern "C" fn vsnprintf(s: i32, n: usize, format_: i32, ap: i32) -> i32 {
        emit(s, n, &format(format_, ap))
    }

    #[no_mangle]
    pub unsafe extern "C" fn snprintf(s: i32, n: usize, format_: i32, args: i32) -> i32 {
        emit(s, n, &format(format_, args))
    }

    #[no_mangle]
    pub unsafe extern "C" fn vsprintf(s: i32, format_: i32, ap: i32) -> i32 {
        emit(s, usize::MAX, &format(format_, ap))
    }

    #[no_mangle]
    pub unsafe extern "C" fn sprintf(s: i32, format_: i32, args: i32) -> i32 {
        emit(s, usize::MAX, &format(format_, args))
    }

    #[no_mangle]
    pub unsafe extern "C" fn vfprintf(_stream: i32, format_: i32, ap: i32) -> i32 {
        print(&format(format_, ap))
    }

    #[no_mangle]
    pub unsafe extern "C" fn fprintf(_stream: i32, format_: i32, args: i32) -> i32 {
        print(&format(format_, args))
    }

    #[no_mangle]
    pub unsafe extern "C" fn printf(format_: i32, args: i32) -> i32 {
        print(&format(format_, args))
    }
}
