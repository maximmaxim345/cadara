//! Local byte pipes restricted to the current Windows logon. No inherited or
//! default DACL, remote clients or fallback to another logon.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Duration;

use tokio::net::windows::named_pipe::ClientOptions;
pub(super) use tokio::net::windows::named_pipe::NamedPipeClient as Connection;
use uuid::Uuid;
use windows_sys::Win32::Foundation::{
    LocalFree, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsWellKnownSid,
    TokenLogonSid, WinLogonIdsSid, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_GROUPS,
    TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PeekNamedPipe, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

pub(super) fn directory() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("CADARA_MCP_DIR") {
        return PathBuf::from(path);
    }
    PathBuf::new()
}

// TokenLogonSid returns one group, followed in the same buffer by its SID.
#[repr(C)]
#[derive(Default)]
struct Logon {
    groups: TOKEN_GROUPS,
    sid: [u32; SECURITY_MAX_SID_SIZE as usize / 4],
}

fn logon(process: HANDLE) -> io::Result<String> {
    let mut token = null_mut();
    // SAFETY: process is the current process or an open process handle. On success
    // OpenProcessToken transfers one owned handle to us.
    let token = unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &raw mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(token)
    };
    let mut data = Logon::default();
    let mut size = 0;
    let capacity = u32::try_from(size_of::<Logon>()).map_err(io::Error::other)?;
    // SAFETY: data is aligned for TOKEN_GROUPS and has capacity bytes. The OS
    // supplies the SID inside data. WinLogonIdsSid is S-1-5-5-X-Y, so entries
    // one and two exist and are valid while data is in scope.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenLogonSid,
            (&raw mut data).cast(),
            capacity,
            &raw mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sid = data.groups.Groups[0].Sid;
        if data.groups.GroupCount != 1
            || sid.is_null()
            || IsWellKnownSid(sid, WinLogonIdsSid) == 0
            || *GetSidSubAuthorityCount(sid) != 3
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(format!(
            "S-1-5-5-{}-{}",
            *GetSidSubAuthority(sid, 1),
            *GetSidSubAuthority(sid, 2)
        ))
    }
}

fn identity(dir: &Path) -> io::Result<(String, String)> {
    // SAFETY: GetCurrentProcess returns a borrowed pseudo-handle.
    let sid = logon(unsafe { GetCurrentProcess() })?;
    // The test namespace never becomes part of a path or a remote machine name.
    let namespace = Uuid::new_v5(&Uuid::NAMESPACE_OID, dir.as_os_str().as_encoded_bytes());
    let name = format!(r"\\.\pipe\cadara-mcp-{sid}-{namespace}");
    Ok((name, sid))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn pipe(name: &str, sid: &str, first: bool) -> io::Result<File> {
    // The logon can open further instances. Restrict the owner's implicit
    // rights too, since the same user may be signed in to a different session.
    let acl = wide(&format!("D:P(A;;GRGW;;;{sid})(A;;RC;;;OW)"));
    let name = wide(name);
    let mut security = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
        ..SECURITY_ATTRIBUTES::default()
    };
    let flags = PIPE_ACCESS_DUPLEX
        | if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    // SAFETY: both UTF-16 strings are NUL terminated. The descriptor returned
    // by Windows lives through CreateNamedPipeW and must be released with LocalFree.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut security.lpSecurityDescriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            flags,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            18,
            65536,
            65536,
            0,
            &raw const security,
        );
        let result = if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(File::from_raw_handle(handle))
        };
        LocalFree(security.lpSecurityDescriptor);
        result
    }
}

pub(super) struct Endpoint {
    name: String,
    sid: String,
    pending: File,
}

impl Endpoint {
    pub(super) fn bind(dir: &Path) -> io::Result<Self> {
        let (name, sid) = identity(dir)?;
        let pending = pipe(&name, &sid, true)?;
        Ok(Self { name, sid, pending })
    }

    pub(super) fn accept(&mut self) -> io::Result<Stream> {
        // SAFETY: this is a synchronous PIPE_NOWAIT instance. A null OVERLAPPED
        // is required. Only ERROR_PIPE_CONNECTED means a client is attached.
        let listening = unsafe { ConnectNamedPipe(self.pending.as_raw_handle(), null_mut()) };
        let code = io::Error::last_os_error()
            .raw_os_error()
            .and_then(|v| u32::try_from(v).ok());
        if listening != 0 || code != Some(ERROR_PIPE_CONNECTED) {
            if listening == 0 && code == Some(ERROR_NO_DATA) {
                // SAFETY: the previous client went away before accept.
                unsafe { DisconnectNamedPipe(self.pending.as_raw_handle()) };
            }
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // Keep ownership of the name across every accept.
        let next = pipe(&self.name, &self.sid, false)?;
        Ok(Stream(std::mem::replace(&mut self.pending, next)))
    }
}

pub(super) struct Stream(File);

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the file is a live server handle. Discard unread output on Stop.
        unsafe { DisconnectNamedPipe(self.0.as_raw_handle()) };
    }
}

impl Stream {
    fn available(&self) -> io::Result<u32> {
        let mut count = 0;
        // SAFETY: only the byte count is requested, and its pointer is writable.
        let result = unsafe {
            PeekNamedPipe(
                self.0.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &raw mut count,
                null_mut(),
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(count)
    }
}

pub(super) fn live(stream: &Stream, idle: bool) -> bool {
    stream.available().is_ok_and(|bytes| idle || bytes == 0)
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.available()? == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.0.read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.0.write(buf) {
            Ok(0) if !buf.is_empty() => Err(io::ErrorKind::WouldBlock.into()),
            result => result,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) async fn connect(dir: &Path) -> io::Result<Connection> {
    let (name, sid) = identity(dir)?;
    // ClientOptions uses SECURITY_IDENTIFICATION, preventing impersonation.
    let stream = loop {
        match ClientOptions::new().open(&name) {
            Ok(stream) => break stream,
            Err(e) if e.raw_os_error() == i32::try_from(ERROR_PIPE_BUSY).ok() => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => return Err(e),
        }
    };
    let mut pid = 0;
    // SAFETY: the named pipe is open, pid is writable, and a successful
    // OpenProcess transfers one handle. Never send a request before this check.
    let process = unsafe {
        if GetNamedPipeServerProcessId(stream.as_raw_handle(), &raw mut pid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    if logon(process.as_raw_handle())? != sid {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}
