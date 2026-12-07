//! List, generate and remove SSH keys in a `.ssh` directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ssh_key::getrandom::SysRng;
use ssh_key::rand_core::UnwrapErr;
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey};

use crate::fsx::{ensure_dir as ensure_ssh_dir, set_mode};
use crate::{Error, IoContext, Result};

/// File names in `.ssh` that are not keys and cannot be used as key names.
const RESERVED: &[&str] = &[
    "config",
    "known_hosts",
    "known_hosts.old",
    "authorized_keys",
    "environment",
    "rc",
];

/// Directory that removed keys are moved to (not deleted permanently).
pub const TRASH_DIR: &str = ".sshsync-trash";

#[derive(Debug, Clone)]
pub struct KeyInfo {
    pub name: String,
    pub algorithm: String,
    /// SHA256 fingerprint, same format as `ssh-keygen -l`.
    pub fingerprint: String,
    pub comment: String,
    pub has_private: bool,
    pub has_public: bool,
    /// `None` if there is no private key or its format cannot be read.
    pub encrypted: Option<bool>,
    /// Problems found while reading the key (legacy format, corrupt file, etc.).
    pub warning: Option<String>,
}

impl KeyInfo {
    fn from_public(name: String, pk: &PublicKey) -> Self {
        KeyInfo {
            name,
            algorithm: pk.algorithm().to_string(),
            fingerprint: pk.fingerprint(HashAlg::Sha256).to_string(),
            comment: pk.comment().to_string(),
            has_private: false,
            has_public: true,
            encrypted: None,
            warning: None,
        }
    }
}

fn looks_like_private_key(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 64];
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let n = f.read(&mut head).unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..n]);
    head.starts_with("-----BEGIN") && head.contains("PRIVATE KEY")
}

/// All keys in `dir`, sorted by name.
pub fn list(dir: &Path) -> Result<Vec<KeyInfo>> {
    let mut keys: Vec<KeyInfo> = Vec::new();
    if !dir.exists() {
        return Ok(keys);
    }

    for entry in fs::read_dir(dir).at(dir)? {
        let path = entry.at(dir)?.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if let Some(name) = file_name.strip_suffix(".pub") {
            // A public key with a private counterpart is read via the private key.
            if dir.join(name).is_file() && looks_like_private_key(&dir.join(name)) {
                continue;
            }
            match PublicKey::read_openssh_file(&path) {
                Ok(pk) => keys.push(KeyInfo::from_public(name.to_string(), &pk)),
                Err(e) => keys.push(broken(
                    name,
                    false,
                    true,
                    format!("unreadable public key: {e}"),
                )),
            }
            continue;
        }

        if !looks_like_private_key(&path) {
            continue;
        }
        let pub_path = dir.join(format!("{file_name}.pub"));
        let has_public = pub_path.is_file();

        let info = match PrivateKey::read_openssh_file(&path) {
            Ok(sk) => {
                let mut info = KeyInfo::from_public(file_name.to_string(), sk.public_key());
                info.has_private = true;
                info.has_public = has_public;
                info.encrypted = Some(sk.is_encrypted());
                // The real comment lives in the .pub file when the private key is encrypted.
                if let Ok(pk) = PublicKey::read_openssh_file(&pub_path) {
                    if info.comment.is_empty() {
                        info.comment = pk.comment().to_string();
                    }
                    if pk.key_data() != sk.public_key().key_data() {
                        info.warning = Some(".pub file does not match the private key".into());
                    }
                }
                info
            }
            // Legacy PEM format (e.g. `BEGIN RSA PRIVATE KEY`): take info from .pub if present.
            Err(_) => match PublicKey::read_openssh_file(&pub_path) {
                Ok(pk) => {
                    let mut info = KeyInfo::from_public(file_name.to_string(), &pk);
                    info.has_private = true;
                    info.warning = Some("legacy private key format (not OpenSSH)".into());
                    info
                }
                Err(_) => broken(file_name, true, has_public, "unreadable private key".into()),
            },
        };
        keys.push(info);
    }

    keys.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(keys)
}

fn broken(name: &str, has_private: bool, has_public: bool, warning: String) -> KeyInfo {
    KeyInfo {
        name: name.to_string(),
        algorithm: "?".into(),
        fingerprint: "?".into(),
        comment: String::new(),
        has_private,
        has_public,
        encrypted: None,
        warning: Some(warning),
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(".pub")
        && !RESERVED.contains(&name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'));
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidName(name.to_string()))
    }
}

pub struct NewKey<'a> {
    pub name: &'a str,
    pub comment: &'a str,
    /// `None` or an empty string = no passphrase.
    pub passphrase: Option<&'a str>,
}

/// Generate a new ed25519 key in `dir`. Fails if the name is taken.
pub fn generate(dir: &Path, req: &NewKey) -> Result<KeyInfo> {
    validate_name(req.name)?;
    let priv_path = dir.join(req.name);
    let pub_path = dir.join(format!("{}.pub", req.name));
    if priv_path.exists() || pub_path.exists() {
        return Err(Error::AlreadyExists(req.name.to_string()));
    }
    ensure_ssh_dir(dir)?;

    let mut rng = UnwrapErr(SysRng);
    let mut sk = PrivateKey::random(&mut rng, Algorithm::Ed25519)?;
    sk.set_comment(req.comment);
    let public = sk.public_key().clone();

    let sk = match req.passphrase.filter(|p| !p.is_empty()) {
        Some(pass) => sk.encrypt(&mut SysRng, pass)?,
        None => sk,
    };

    // ssh-key writes the private key with mode 0600 on unix.
    sk.write_openssh_file(&priv_path, LineEnding::LF)?;
    public.write_openssh_file(&pub_path)?;
    set_mode(&pub_path, 0o644)?;

    let mut info = KeyInfo::from_public(req.name.to_string(), &public);
    info.has_private = true;
    info.encrypted = Some(sk.is_encrypted());
    Ok(info)
}

/// Move a key (private + .pub) to `dir/.sshsync-trash/<timestamp>/`.
/// Returns the destination path.
pub fn remove(dir: &Path, name: &str) -> Result<PathBuf> {
    validate_name(name)?;
    let files: Vec<PathBuf> = [dir.join(name), dir.join(format!("{name}.pub"))]
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    if files.is_empty() {
        return Err(Error::NotFound(name.to_string()));
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dest = dir.join(TRASH_DIR).join(format!("{stamp}-{name}"));
    fs::create_dir_all(&dest).at(&dest)?;
    set_mode(&dir.join(TRASH_DIR), 0o700)?;
    for f in files {
        let target = dest.join(f.file_name().expect("file has name"));
        fs::rename(&f, &target).at(&f)?;
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new<'a>(name: &'a str, pass: Option<&'a str>) -> NewKey<'a> {
        NewKey {
            name,
            comment: "test@host",
            passphrase: pass,
        }
    }

    #[test]
    fn generate_then_list() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".ssh");
        let made = generate(&dir, &new("work", None)).unwrap();
        generate(&dir, &new("personal", Some("rahasia"))).unwrap();

        let keys = list(&dir).unwrap();
        assert_eq!(
            keys.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(),
            ["personal", "work"]
        );
        assert_eq!(keys[0].encrypted, Some(true));
        assert_eq!(keys[0].comment, "test@host");
        assert_eq!(keys[1].encrypted, Some(false));
        assert_eq!(keys[1].fingerprint, made.fingerprint);
        assert!(
            keys.iter()
                .all(|k| k.algorithm == "ssh-ed25519" && k.warning.is_none())
        );
    }

    #[cfg(unix)]
    #[test]
    fn permissions() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".ssh");
        generate(&dir, &new("k", None)).unwrap();
        let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.clone()), 0o700);
        assert_eq!(mode(dir.join("k")), 0o600);
        assert_eq!(mode(dir.join("k.pub")), 0o644);
    }

    #[test]
    fn refuses_overwrite_and_bad_names() {
        let tmp = tempfile::tempdir().unwrap();
        generate(tmp.path(), &new("k", None)).unwrap();
        assert!(matches!(
            generate(tmp.path(), &new("k", None)),
            Err(Error::AlreadyExists(_))
        ));
        for bad in ["", "config", "../x", "a/b", ".hidden", "x.pub"] {
            assert!(
                matches!(validate_name(bad), Err(Error::InvalidName(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn ignores_non_key_files() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("config"), "Host x\n").unwrap();
        fs::write(
            tmp.path().join("known_hosts"),
            "github.com ssh-ed25519 AAAA\n",
        )
        .unwrap();
        assert!(list(tmp.path()).unwrap().is_empty());
    }

    #[test]
    fn remove_moves_to_trash() {
        let tmp = tempfile::tempdir().unwrap();
        generate(tmp.path(), &new("k", None)).unwrap();
        let dest = remove(tmp.path(), "k").unwrap();
        assert!(dest.join("k").exists() && dest.join("k.pub").exists());
        assert!(list(tmp.path()).unwrap().is_empty());
        assert!(matches!(remove(tmp.path(), "k"), Err(Error::NotFound(_))));
    }
}
