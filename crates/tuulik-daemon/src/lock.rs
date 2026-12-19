//! OS-level single-instance file lock (`daemon.lock`) and hardened private
//! directory verification for `tuulik-daemon`.
//!
//! Uses `std::fs::File::try_lock` (cross-platform exclusive advisory/mandatory
//! file locking with zero `unsafe`) and strict Unix symlink / UID / `0700`
//! directory validation.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::ipc::IpcError;

/// Lock filename placed inside the daemon data directory.
pub const DAEMON_LOCK_FILE_NAME: &str = "daemon.lock";

/// Unlocked diagnostic PID sidecar file placed beside `daemon.lock` so
/// Windows processes can still read the active holder PID under mandatory
/// byte-range locking (`LockFileEx`).
pub const DAEMON_PID_FILE_NAME: &str = "daemon.pid";

/// Active exclusive single-instance lock held for the lifetime of the daemon.
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
    path: PathBuf,
    pid_path: PathBuf,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.pid_path);
        // Explicitly release the OS flock before closing the descriptor so
        // concurrent subprocess spawns in sibling threads cannot transiently
        // keep the lock alive between `fork()` and `O_CLOEXEC` `exec()`.
        let _ = self.file.unlock();
    }
}

impl InstanceLock {
    /// Acquire an exclusive OS-level lock on `<data_dir>/daemon.lock`.
    ///
    /// Returns [`IpcError::AlreadyRunning`] immediately if another live daemon
    /// process already holds the lock for `data_dir`.
    pub fn acquire(data_dir: &Path) -> Result<Self, IpcError> {
        ensure_private_dir(data_dir, None)?;
        let path = data_dir.join(DAEMON_LOCK_FILE_NAME);
        let pid_path = data_dir.join(DAEMON_PID_FILE_NAME);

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
                let pid = std::process::id();
                let _ = file.set_len(0);
                let _ = file.seek(SeekFrom::Start(0));
                let _ = writeln!(file, "{pid}");
                let _ = file.sync_all();
                let _ = std::fs::write(&pid_path, format!("{pid}\n"));
                Ok(Self {
                    file,
                    path,
                    pid_path,
                })
            }
            Err(TryLockError::WouldBlock) => {
                let holder_pid = read_holder_pid(&mut file, &path, &pid_path);
                Err(IpcError::AlreadyRunning {
                    lock_path: path,
                    holder_pid,
                })
            }
            Err(TryLockError::Error(err)) => Err(IpcError::Io(err)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Non-destructively probe whether `<data_dir>/daemon.lock` exists and is
    /// currently held by another live daemon process.
    ///
    /// Never creates `data_dir` or an empty `daemon.lock` file (safe under
    /// `--read-only`).
    pub fn is_active_lock_held(data_dir: &Path) -> Result<bool, IpcError> {
        let path = data_dir.join(DAEMON_LOCK_FILE_NAME);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return Ok(false);
        };
        if !meta.is_file() {
            return Ok(false);
        }
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) => f,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(false);
            }
            Err(err) => return Err(IpcError::Io(err)),
        };
        match file.try_lock() {
            Ok(()) => {
                let _ = file.unlock();
                drop(file);
                Ok(false)
            }
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(err)) => Err(IpcError::Io(err)),
        }
    }
}

fn read_holder_pid(
    file: &mut File,
    path: &Path,
    pid_path: &Path,
) -> Option<u32> {
    let mut buf = [0_u8; 64];
    if file.seek(SeekFrom::Start(0)).is_ok()
        && let Ok(n) = file.read(&mut buf)
        && n > 0
        && let Some(slice) = buf.get(..n)
        && let Some(pid) = parse_pid_line(&String::from_utf8_lossy(slice))
    {
        return Some(pid);
    }
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Some(pid) = parse_pid_line(&raw)
    {
        return Some(pid);
    }
    let sidecar = std::fs::read_to_string(pid_path).ok()?;
    parse_pid_line(&sidecar)
}

fn parse_pid_line(raw: &str) -> Option<u32> {
    raw.lines()
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok())
}

/// Read the Unix owner UID of `dir` without following symlinks (zero `unsafe`).
#[cfg(unix)]
pub(crate) fn dir_owner_uid(dir: &Path) -> Result<u32, IpcError> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(IpcError::Protocol(format!(
            "refusing non-directory or symlink path `{}`",
            dir.display()
        )));
    }
    Ok(meta.uid())
}

/// Create (with `0700` mode at creation time on Unix) and strictly validate a
/// private directory: rejects symlinks, non-directories, mismatched owner UIDs,
/// and group/other permission bits (`mode & 0o077 != 0`).
pub(crate) fn ensure_private_dir(
    dir: &Path,
    expected_uid: Option<u32>,
) -> Result<(), IpcError> {
    #[cfg(unix)]
    {
        use std::fs::{self, DirBuilder};
        use std::io::ErrorKind;
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

        match fs::symlink_metadata(dir) {
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {
                let mut builder = DirBuilder::new();
                builder.recursive(true).mode(0o700);
                match builder.create(dir) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(IpcError::Io(e)),
                }
            }
            Err(err) => return Err(IpcError::Io(err)),
        }

        let meta = fs::symlink_metadata(dir)?;
        if meta.file_type().is_symlink() {
            return Err(IpcError::Protocol(format!(
                "refusing symlink private directory `{}`",
                dir.display()
            )));
        }
        if !meta.is_dir() {
            return Err(IpcError::Protocol(format!(
                "expected directory at `{}`",
                dir.display()
            )));
        }
        if let Some(uid) = expected_uid
            && meta.uid() != uid
        {
            return Err(IpcError::Protocol(format!(
                "private directory `{}` owner UID {} does not match expected UID {uid}",
                dir.display(),
                meta.uid()
            )));
        }

        let mode = meta.permissions().mode() & 0o777;
        if mode != 0o700 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }

        // Re-verify post-chmod so a symlink swap or failed chmod fails closed.
        let verified = fs::symlink_metadata(dir)?;
        if verified.file_type().is_symlink() || !verified.is_dir() {
            return Err(IpcError::Protocol(format!(
                "private directory `{}` changed type during validation",
                dir.display()
            )));
        }
        if let Some(uid) = expected_uid
            && verified.uid() != uid
        {
            return Err(IpcError::Protocol(format!(
                "private directory `{}` owner UID mismatch after chmod",
                dir.display()
            )));
        }
        if (verified.permissions().mode() & 0o077) != 0 {
            return Err(IpcError::Protocol(format!(
                "private directory `{}` retains group/other permissions ({:o})",
                dir.display(),
                verified.permissions().mode() & 0o777
            )));
        }
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = expected_uid;
        std::fs::create_dir_all(dir)?;
        Ok(())
    }
}
