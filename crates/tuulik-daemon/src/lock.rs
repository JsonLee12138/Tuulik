//! OS-level single-instance file lock (`daemon.lock`) for `tuulik-daemon`.
//!
//! Uses `std::fs::File::try_lock` (cross-platform exclusive advisory/mandatory
//! file locking with zero `unsafe`) so starting a second daemon against the
//! same data directory fails immediately with a structured conflict error.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::ipc::IpcError;

/// Lock filename placed inside the daemon data directory.
pub const DAEMON_LOCK_FILE_NAME: &str = "daemon.lock";

/// Active exclusive single-instance lock held for the lifetime of the daemon.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    /// Acquire an exclusive OS-level lock on `<data_dir>/daemon.lock`.
    ///
    /// Returns [`IpcError::AlreadyRunning`] immediately if another live daemon
    /// process already holds the lock for `data_dir`.
    pub fn acquire(data_dir: &Path) -> Result<Self, IpcError> {
        ensure_private_dir(data_dir)?;
        let path = data_dir.join(DAEMON_LOCK_FILE_NAME);

        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        let mut file = options.open(&path)?;
        match file.try_lock() {
            Ok(()) => {
                // Record current PID for diagnostics only after holding lock.
                let _ = file.set_len(0);
                let _ = file.seek(SeekFrom::Start(0));
                let _ = writeln!(file, "{}", std::process::id());
                let _ = file.sync_all();
                Ok(Self { _file: file, path })
            }
            Err(TryLockError::WouldBlock) => {
                Err(IpcError::AlreadyRunning { lock_path: path })
            }
            Err(TryLockError::Error(err)) => Err(IpcError::Io(err)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
