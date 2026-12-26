//! A pipe in place of a file, which holds a read until the test writes the bytes.

use cadara_lib::harness::ShellHarness;
use std::ffi::CString;
use std::io::Write;
use std::path::PathBuf;

/// A pipe named like a file the user picks, whose reader waits for [`Self::feed`].
pub struct Pipe(pub PathBuf);

impl Pipe {
    pub fn new(shell: &ShellHarness, name: &str) -> Self {
        let folder = shell.projects_dir().with_extension("files");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let c_path = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: the path is a string that ends in a zero byte.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        Self(path)
    }

    pub fn feed(&self, bytes: &[u8]) {
        let mut pipe = std::fs::OpenOptions::new()
            .write(true)
            .open(&self.0)
            .unwrap();
        pipe.write_all(bytes).unwrap();
    }
}

impl Drop for Pipe {
    /// Ends a read nothing fed, which the shell of a failed test would wait for.
    fn drop(&mut self) {
        use std::os::unix::fs::OpenOptionsExt;
        let mut both = std::fs::OpenOptions::new();
        let both = both.read(true).write(true).custom_flags(libc::O_NONBLOCK);
        let both = both.open(&self.0);
        // A read that opens the pipe only now finds none, instead of waiting for a writer.
        let _ = std::fs::remove_file(&self.0);
        drop(both);
    }
}
