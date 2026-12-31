//! A single window owns the endpoint for as long as it holds the directory lock.
//! Both sides check credentials. In particular, guessing the path does not suffice.

use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub(super) use tokio::net::UnixStream as Connection;
pub(super) type Stream = UnixStream;

fn uid() -> libc::uid_t {
    // SAFETY: geteuid has no arguments or failure mode.
    unsafe { libc::geteuid() }
}

pub(super) fn directory() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("CADARA_MCP_DIR") {
        return PathBuf::from(path);
    }
    // A fixed sticky parent keeps discovery independent of client environment variables.
    // Flatpak gives all instances of an app one `/tmp` of their own, so a helper that
    // `flatpak run` starts finds the window there and no other app does.
    PathBuf::from(format!("/tmp/cadara-mcp-{}", uid()))
}

fn check_directory(dir: &Path) -> io::Result<PathBuf> {
    let info = dir.symlink_metadata()?;
    if !info.is_dir() || info.uid() != uid() || info.mode() & 0o777 != 0o700 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir.join("window.sock"))
}

fn owned_socket(path: &Path) -> io::Result<fs::Metadata> {
    let info = path.symlink_metadata()?;
    if !info.file_type().is_socket() || info.uid() != uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(info)
}

pub(super) struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
    inode: u64,
    _lock: File,
}

impl Endpoint {
    pub(super) fn bind(dir: &Path) -> io::Result<Self> {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(dir) {
            if e.kind() != io::ErrorKind::AlreadyExists {
                return Err(e);
            }
        }
        let path = check_directory(dir)?;
        let lock = File::open(dir)?;
        lock.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => io::ErrorKind::AddrInUse.into(),
            fs::TryLockError::Error(e) => e,
        })?;
        // A crash leaves a socket but releases the lock. Never unlink another file.
        match owned_socket(&path) {
            Ok(_) => fs::remove_file(&path)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(&path)?;
        let endpoint = Self {
            listener,
            inode: owned_socket(&path)?.ino(),
            path,
            _lock: lock,
        };
        fs::set_permissions(&endpoint.path, fs::Permissions::from_mode(0o600))?;
        endpoint.listener.set_nonblocking(true)?;
        Ok(endpoint)
    }

    pub(super) fn accept(&self) -> io::Result<UnixStream> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nonblocking(true)?;
        if peer_uid(&stream)? != uid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        #[cfg(target_os = "macos")]
        {
            // The window writes once per 100 ms tick. With the default 8 KiB
            // send buffer even a reading helper times out before 1 MiB.
            // At 64 KiB the largest reply takes 32 ticks of the 100 available.
            let bytes: libc::c_int = 64 * 1024;
            let len = libc::socklen_t::try_from(size_of_val(&bytes)).map_err(io::Error::other)?;
            // SAFETY: the live socket is borrowed and the size matches the option value.
            if unsafe {
                libc::setsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_SNDBUF,
                    (&raw const bytes).cast(),
                    len,
                )
            } != 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(stream)
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if owned_socket(&self.path).is_ok_and(|info| info.ino() == self.inode) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the live descriptor is borrowed and both output pointers are writable.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &raw mut user, &raw mut group) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(user)
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> io::Result<libc::uid_t> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let size = libc::socklen_t::try_from(size_of::<libc::ucred>()).map_err(io::Error::other)?;
    let mut len = size;
    // SAFETY: cred is writable for exactly len bytes. The socket outlives the call.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if len != size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(cred.uid)
}

/// A hangup can coexist with readable input. In particular a queued call from
/// a client that has already gone must not keep it eligible for approval.
pub(super) fn live(stream: &UnixStream, idle: bool) -> bool {
    #[cfg(target_os = "linux")]
    let events = libc::POLLIN | libc::POLLRDHUP;
    #[cfg(target_os = "macos")]
    let events = libc::POLLIN;
    let mut status = libc::pollfd {
        fd: stream.as_raw_fd(),
        events,
        revents: 0,
    };
    // SAFETY: status describes one borrowed descriptor. A zero timeout never waits.
    let ready = unsafe { libc::poll(&raw mut status, 1, 0) };
    // Only the idle helper may start sending a new frame. While busy any
    // extra input is a protocol violation, even if it is only a single byte.
    ready == 0 || (ready == 1 && idle && status.revents == libc::POLLIN)
}

pub(super) async fn connect(dir: &Path) -> io::Result<Connection> {
    let path = check_directory(dir)?;
    owned_socket(&path)?;
    let stream = Connection::connect(path).await?;
    if stream.peer_cred()?.uid() != uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(stream)
}
