//! Update check against the project's GitHub releases.
//!
//! Reads `releases/latest` from the public GitHub API (no token needed),
//! compares it with the running version and picks the asset that fits this
//! platform. Downloads are checked against the SHA-256 digest GitHub publishes
//! for every release asset.

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{Error, IoContext, Result};

/// `owner/repo` on GitHub, taken from the workspace `repository` field.
pub fn repo() -> &'static str {
    env!("CARGO_PKG_REPOSITORY")
        .trim_end_matches('/')
        .trim_start_matches("https://github.com/")
}

/// Set this environment variable to skip the automatic check in the app.
pub const DISABLE_ENV: &str = "SSHSYNC_NO_UPDATE_CHECK";

pub fn auto_check_disabled() -> bool {
    std::env::var_os(DISABLE_ENV).is_some_and(|v| !v.is_empty() && v != "0")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// Parses `1.2.3` or `v1.2.3`; anything after `-` or `+` is ignored.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('v');
        let core = s.split(['-', '+']).next()?;
        let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
        let v = Version(it.next()??, it.next()??, it.next().unwrap_or(Some(0))?);
        it.next().is_none().then_some(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The version this binary was built as.
pub fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version is semver")
}

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// Release page in the browser.
    pub page: String,
    pub notes: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex SHA-256, when GitHub provides it.
    pub sha256: Option<String>,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(concat!("sshsync/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn net_err(e: ureq::Error) -> Error {
    match e {
        ureq::Error::StatusCode(404) => Error::Update("no release has been published yet".into()),
        ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => {
            Error::Update("GitHub rate limit reached, try again in an hour".into())
        }
        e => Error::Update(format!("cannot reach GitHub: {e}")),
    }
}

/// Fetches the latest published release.
pub fn latest() -> Result<Release> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", repo());
    let r: ApiRelease = agent(Duration::from_secs(15))
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(net_err)?
        .body_mut()
        .read_json()
        .map_err(|e| Error::Update(format!("unexpected answer from GitHub: {e}")))?;
    if r.draft || r.prerelease {
        return Err(Error::Update("no stable release found".into()));
    }
    let version = Version::parse(&r.tag_name)
        .ok_or_else(|| Error::Update(format!("release tag {:?} is not a version", r.tag_name)))?;
    Ok(Release {
        version,
        tag: r.tag_name,
        page: r.html_url,
        notes: r.body.unwrap_or_default(),
        assets: r
            .assets
            .into_iter()
            .map(|a| Asset {
                sha256: a
                    .digest
                    .and_then(|d| d.strip_prefix("sha256:").map(str::to_ascii_lowercase)),
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
    })
}

/// The latest release if it is newer than this build.
pub fn check() -> Result<Option<Release>> {
    let r = latest()?;
    Ok((r.version > current()).then_some(r))
}

/// Target triple this binary was built for.
pub fn target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        _ => "unknown",
    }
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    /// Standalone CLI binary for this platform: `sshsync-<target>[.exe]`.
    pub fn cli_asset(&self) -> Option<&Asset> {
        let ext = if cfg!(windows) { ".exe" } else { "" };
        self.asset(&format!("sshsync-{}{ext}", target()))
    }

    /// Desktop installer for this platform (setup.exe on Windows, .dmg on macOS).
    pub fn installer_asset(&self) -> Option<&Asset> {
        let v = self.version;
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" if cfg!(windows) => "arm64",
            a => a,
        };
        match std::env::consts::OS {
            "windows" => self.asset(&format!("sshsync_{v}_{arch}-setup.exe")),
            "macos" => self.asset(&format!("sshsync_{v}_{arch}.dmg")),
            _ => None,
        }
    }
}

/// Downloads `asset` to `dest` and checks its SHA-256 when one is published.
/// `progress` receives (bytes done, total bytes).
pub fn download(asset: &Asset, dest: &Path, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    let mut resp = agent(Duration::from_secs(600))
        .get(&asset.url)
        .call()
        .map_err(net_err)?;
    let mut reader = resp.body_mut().with_config().limit(512 << 20).reader();
    let mut file = std::fs::File::create(dest).at(dest)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 << 10];
    let mut done = 0u64;
    loop {
        let n = std::io::Read::read(&mut reader, &mut buf)
            .map_err(|e| Error::Update(format!("download interrupted: {e}")))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).at(dest)?;
        done += n as u64;
        progress(done, asset.size.max(done));
    }
    file.flush().at(dest)?;
    drop(file);
    if let Some(want) = &asset.sha256 {
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if &got != want {
            let _ = std::fs::remove_file(dest);
            return Err(Error::Update(format!(
                "checksum mismatch for {} (download was discarded)",
                asset.name
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(Version::parse("v1.2.3"), Some(Version(1, 2, 3)));
        assert_eq!(Version::parse("0.4"), Some(Version(0, 4, 0)));
        assert_eq!(Version::parse("1.0.0-rc.1"), Some(Version(1, 0, 0)));
        assert_eq!(Version::parse("nightly"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
    }

    #[test]
    fn repo_is_owner_and_name() {
        assert_eq!(repo().split('/').count(), 2);
    }
}
