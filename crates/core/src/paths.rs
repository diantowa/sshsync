//! `.ssh` directory location and platform detection.

use std::path::PathBuf;

use crate::{Error, Result};

/// Default `.ssh` directory. Override with the `SSHSYNC_SSH_DIR` env var.
pub fn ssh_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("SSHSYNC_SSH_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(home_dir()?.join(".ssh"))
}

/// Topology file (networks + hosts), synced along: `<ssh_dir>/sshsync/topology.toml`.
pub fn topology_file(ssh_dir: &std::path::Path) -> PathBuf {
    ssh_dir.join("sshsync").join("topology.toml")
}

fn home_dir() -> Result<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(Error::NoHome)
}

/// `true` if this process runs inside WSL.
pub fn is_wsl() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WSL_DISTRO_NAME").is_some()
            || std::path::Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists())
}

/// Default comment for new keys: `user@hostname`.
pub fn default_comment() -> String {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into());
    let host = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "host".into());
    format!("{user}@{host}")
}
