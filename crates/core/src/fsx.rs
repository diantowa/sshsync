//! Filesystem helpers: `.ssh`-style permissions and atomic file writes.

use std::fs;
use std::path::Path;

use crate::{IoContext, Result};

/// Create a directory (mode 0700) if it does not exist.
pub(crate) fn ensure_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir).at(dir)?;
        set_mode(dir, 0o700)?;
    }
    Ok(())
}

/// Write a file via a temp file + rename, so it is never half-written.
/// If `path` is a symlink (e.g. config from a dotfiles repo), its target is written.
pub(crate) fn write_atomic(path: &Path, data: &[u8], mode: u32) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return fs::write(path, data).at(path);
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".sshsync-tmp");
    let tmp = Path::new(&tmp);
    fs::write(tmp, data).at(tmp)?;
    set_mode(tmp, mode)?;
    fs::rename(tmp, path).at(path)
}

#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).at(path)
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    // TODO: set a Windows ACL so only the current user has access.
    Ok(())
}
